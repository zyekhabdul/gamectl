# ==============================================================================
# Multi-Store TUI Views & Cross-Store Search Switcher (Split from 70_dashboard.sh)
# ==============================================================================

# Interactive Cross-Store Search & Download Switcher
search_stores_interactive() {
    local query="${1:-}" target_store="${2:-all}"
    [ -t 0 ] && [ -t 1 ] && command -v fzf >/dev/null 2>&1 || return 1
    if [ -z "$query" ]; then
        query=$(tui_prompt_input "gamectl :: Cross-Store Search" "Search across Steam, GOG, Epic & Amazon" "" "Search All > ") || return 0
        query=$(echo "$query" | sed 's/^[[:space:]]*//;s/[[:space:]]*$//')
        [ -n "$query" ] || return 0
    fi
    local raw_rows="" rows="" r_store r_id r_title r_plats r_status r_type r_parent
    raw_rows=$(store_search_all "$query" --store "$target_store" 2>/dev/null || true)
    if [ -z "$raw_rows" ]; then
        tui_modal_notice "Cross-Store Search" "No matches found across available stores for '$query'." || return $?
        return 0
    fi
    while IFS=$'\t' read -r r_store r_id r_title r_plats r_status r_type r_parent; do
        [ -n "$r_store" ] && [ -n "$r_id" ] || continue
        local badge; badge="$(format_app_type_badge "${r_type:-APP}")"
        rows+="${r_store}"$'\t'"${r_id}"$'\t'"${badge}"$'\t'"${r_title}"$'\t'"${r_plats}"$'\t'"${r_status}"$'\t'"${r_type}"$'\t'"${r_parent}"$'\n'
    done <<< "$raw_rows"

    export GAMECTL_PREVIEW_BIN="$SELF_BIN"
    local pick p_rc=0
    pick=$(printf '%s' "$rows" | fzf --delimiter=$'\t' --with-nth=1,3,4,6 \
        --border-label="  ╢ gamectl :: Cross-Store Catalog ($target_store) ╟  " --border-label-pos=2 \
        --header="Enter: Download via Store Adapter │ Esc: Return" --prompt="Cross-Store > " \
        --preview='"$GAMECTL_PREVIEW_BIN" --preview-search {2} {4} {6} {1}' \
        --preview-window=right:52%:border-rounded:wrap) || p_rc=$?
    [ "$p_rc" -eq 130 ] && return 0
    [ "$p_rc" -ne 0 ] && [ "$p_rc" -ne 1 ] && return "$p_rc"
    [ -n "$pick" ] || return 0

    IFS=$'\t' read -r r_store r_id _ r_title _ _ r_type r_parent <<< "$pick"
    local dest_dir; dest_dir="$(resolve_target_library_dir "$r_title")"
    if [ "$r_store" = "STEAM" ]; then
        local target_os; target_os="$(detect_app_platform_os "$r_id")"
        tui_exec_action "Steam Download ($r_title)" download_game "$r_id" "$dest_dir" "$r_title" --all --os "$target_os"
    else
        tui_exec_action "$r_store Download ($r_title)" store_dispatch "${r_store,,}" download "$r_id" "$dest_dir"
    fi
}

# Single SSoT for Game Library border label & header chrome (initial draw & live fzf transform)
_format_library_chrome() {
    local store_filter="${1:-ALL}"
    local explicit_banner="${2:-}"
    case "$store_filter" in
        ALL|STEAM|GOG|EPIC|AMAZON|STANDALONE) ;;
        *) store_filter="ALL" ;;
    esac

    local active_summary active_cnt=0 active_names="" sep=$'\x1f'
    active_summary=$(get_active_games_summary)
    IFS="$sep" read -r active_cnt active_names <<< "$active_summary"
    [[ "${active_cnt:-0}" =~ ^[0-9]+$ ]] || active_cnt=0

    GAMECTL_LIB_ACTIVE_CNT="$active_cnt"
    GAMECTL_LIB_LABEL="  ╢ gamectl :: Game Library [Store: $store_filter] ╟  "
    [ "$active_cnt" -gt 0 ] && GAMECTL_LIB_LABEL="  ╢ gamectl :: Game Library [Store: $store_filter] [Running: $active_cnt] ╟  "

    GAMECTL_LIB_HEADER="Enter: Launch/Manage │ Ctrl-A: Actions │ Tab/Alt-S: Store │ Ctrl-I: Inject GBE │ Ctrl-F: Search │ Esc: Dashboard"
    if [ -n "$explicit_banner" ]; then
        GAMECTL_LIB_HEADER+=$'\n'"$explicit_banner"
    elif [ "$active_cnt" -gt 0 ]; then
        GAMECTL_LIB_HEADER+=$'\n'"[RUNNING ($active_cnt)] $active_names — Press Enter on a running game to Stop / View Logs"
    else
        local ex_row="" ex_pid="" ex_title="" ex_dir="" ex_log="" ex_hint="" ex_ts=""
        if ex_row=$(get_last_game_exit_event 15 2>/dev/null); then
            IFS="$sep" read -r ex_pid ex_title ex_dir ex_log ex_hint ex_ts <<< "$ex_row"
            if [ -n "$ex_hint" ]; then
                GAMECTL_LIB_HEADER+=$'\n'"[CRASHED] $ex_title exited — $ex_hint"
            elif [ -n "$ex_title" ]; then
                GAMECTL_LIB_HEADER+=$'\n'"[EXITED] $ex_title exited"
            fi
        fi
    fi
}

# Emit fzf transform() action string synchronizing library items, preview, label & header
tui_library_sync_actions() {
    local store_filter="${1:-ALL}"
    case "$store_filter" in
        ALL|STEAM|GOG|EPIC|AMAZON|STANDALONE) ;;
        *) store_filter="ALL" ;;
    esac
    _format_library_chrome "$store_filter" ""
    printf 'reload("$GAMECTL_PREVIEW_BIN" --list-formatted --store "%s")+refresh-preview+change-border-label(%s)+change-header:%s' \
        "$store_filter" "$GAMECTL_LIB_LABEL" "$GAMECTL_LIB_HEADER"
}

# Compute active store filter tokens using Installed-or-Authenticated pruning (Packet 43A)
get_visible_store_filters() {
    local -A store_counts=()
    local total_games=0
    local _id _title _st _dir _bin c_store
    if declare -F scan_installed_games >/dev/null 2>&1; then
        while IFS=$'\t' read -r _id _title _st _dir _bin c_store; do
            [[ "$_id" == \#* ]] && continue
            [ -n "$_dir" ] || continue
            c_store="${c_store:-STANDALONE}"
            c_store="${c_store^^}"
            store_counts["$c_store"]=$(( ${store_counts["$c_store"]:-0} + 1 ))
            total_games=$((total_games + 1))
        done < <(scan_installed_games 2>/dev/null || true)
    fi

    printf '%s\n' "ALL"

    local has_steam_lib=0
    if [ "${store_counts[STEAM]:-0}" -gt 0 ]; then
        has_steam_lib=1
    elif declare -F get_steam_libraries >/dev/null 2>&1; then
        local slib
        while IFS= read -r slib; do
            if [ -n "$slib" ] && [ -d "$slib" ]; then
                has_steam_lib=1
                break
            fi
        done < <(get_steam_libraries 2>/dev/null || true)
    fi
    [ "$has_steam_lib" -eq 1 ] && printf '%s\n' "STEAM"

    if [ "${store_counts[GOG]:-0}" -gt 0 ] || \
       { declare -F _gog_resolve_cli >/dev/null 2>&1 && _gog_resolve_cli >/dev/null 2>&1 && \
         declare -F _gog_auth_session_present >/dev/null 2>&1 && _gog_auth_session_present; }; then
        printf '%s\n' "GOG"
    fi

    # Keep EPIC hidden when only gamectl-core binary exists without games or active auth
    if [ "${store_counts[EPIC]:-0}" -gt 0 ] || \
       { declare -F store_epic_available >/dev/null 2>&1 && store_epic_available >/dev/null 2>&1 && \
         declare -F _epic_auth_session_present >/dev/null 2>&1 && _epic_auth_session_present; }; then
        printf '%s\n' "EPIC"
    fi

    if [ "${store_counts[AMAZON]:-0}" -gt 0 ] || \
       { declare -F store_amazon_available >/dev/null 2>&1 && store_amazon_available >/dev/null 2>&1 && \
         declare -F _amazon_auth_session_present >/dev/null 2>&1 && _amazon_auth_session_present; }; then
        printf '%s\n' "AMAZON"
    fi

    if [ "${store_counts[STANDALONE]:-0}" -gt 0 ] || [ "$total_games" -eq 0 ]; then
        printf '%s\n' "STANDALONE"
    fi
}

# Cycle to the next visible store filter token wrapping back to ALL
get_next_visible_store_filter() {
    local current="${1:-ALL}"
    local -a visible=()
    local item
    while IFS= read -r item; do
        [ -n "$item" ] && visible+=("$item")
    done < <(get_visible_store_filters)

    [ "${#visible[@]}" -gt 0 ] || { printf '%s\n' "ALL"; return 0; }

    local i idx=-1
    for i in "${!visible[@]}"; do
        if [ "${visible[$i]}" = "$current" ]; then
            idx="$i"
            break
        fi
    done

    if [ "$idx" -lt 0 ]; then
        printf '%s\n' "ALL"
    else
        local next_idx=$(( (idx + 1) % ${#visible[@]} ))
        printf '%s\n' "${visible[$next_idx]}"
    fi
}

# Build visible store picker TSV rows for Alt-S palette (Packet 43A)
build_visible_store_palette() {
    local s_tok=""
    while IFS= read -r s_tok; do
        [ -n "$s_tok" ] && _store_filter_label_row "$s_tok"
    done < <(get_visible_store_filters)
}

# Reset active store filter back to ALL if no longer visible (Packet 43A)
validate_visible_store_filter() {
    local current="${1:-ALL}" item=""
    [ "$current" = "ALL" ] && { printf '%s\n' "ALL"; return 0; }
    while IFS= read -r item; do
        [ "$item" = "$current" ] && { printf '%s\n' "$current"; return 0; }
    done < <(get_visible_store_filters)
    printf '%s\n' "ALL"
}

_tui_open_claim_url() {
    local modal_title="${1:-Free Game Claim}" claim_url="${2:-}"
    [[ "$claim_url" == https://* ]] || { tui_modal_notice "$modal_title" "Blocked invalid URL: $claim_url"; return 1; }
    if command -v xdg-open >/dev/null 2>&1 && [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; then
        xdg-open "$claim_url" >/dev/null 2>&1 &
        tui_modal_notice "$modal_title" "Opened official claim page in your browser:\n\n$claim_url"
    else
        tui_modal_notice "$modal_title" "Open this official URL in your browser to claim:\n\n$claim_url"
    fi
}

_tui_open_claim_urls() {
    local modal_title="${1:-Free Game Claim}"
    shift
    local -a valid_urls=()
    local u url_list=""
    for u in "$@"; do
        [[ "$u" == https://* ]] || continue
        valid_urls+=("$u")
        url_list+="${url_list:+$'\n'}$u"
    done
    [ "${#valid_urls[@]}" -gt 0 ] || { tui_modal_notice "$modal_title" "No valid HTTPS claim URLs selected."; return 1; }
    if [ "${#valid_urls[@]}" -eq 1 ]; then
        _tui_open_claim_url "$modal_title" "${valid_urls[0]}"
        return $?
    fi
    if command -v xdg-open >/dev/null 2>&1 && [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; then
        for u in "${valid_urls[@]}"; do
            xdg-open "$u" >/dev/null 2>&1 &
        done
        tui_modal_notice "$modal_title" "Opened ${#valid_urls[@]} official claim page(s) in your browser:\n\n$url_list"
    else
        tui_modal_notice "$modal_title" "Open these ${#valid_urls[@]} official URL(s) in your browser to claim:\n\n$url_list"
    fi
}

epic_free_games_interactive() {
    require_tui "Epic Free Games" || return $?
    local rows=""
    rows=$(epic_free_games --status 2>/dev/null || true)
    if [ -z "$rows" ]; then
        tui_modal_notice "Epic Weekly Free Games" "No active or upcoming Epic free promotions found (or offline with empty cache)."
        return 0
    fi
    local pick="" f_rc=0
    pick=$(printf '%s\n' "$rows" | fzf --delimiter=$'\t' --with-nth=1,2,3,4 \
        --expect=alt-c \
        --border-label="  ╢ gamectl :: Epic Weekly Free Games ╟  " --border-label-pos=2 \
        --header="Enter: Open Checkout/Store │ Alt-C: Claim All Unclaimed │ Esc: Return" --prompt="Epic Free > " \
        --reverse) || f_rc=$?
    check_fzf_status "$f_rc" || return $?
    [ "$f_rc" -eq 130 ] || [ -z "$pick" ] && return 0
    local key_pressed="" selected_row=""
    { IFS= read -r key_pressed; IFS= read -r selected_row; } <<< "$pick"
    if [ "$key_pressed" = "alt-c" ]; then
        tui_exec_action "Claim Epic Free Games" epic_claim_free_games
        return 0
    fi
    [ -n "$selected_row" ] || return 0
    local e_state e_title e_store_url e_checkout_url target_url
    IFS=$'\t' read -r e_state _ e_title _ _ e_store_url e_checkout_url <<< "$selected_row"
    if [ "$e_state" = "ACTIVE" ] && [ -n "$e_checkout_url" ]; then
        target_url="$e_checkout_url"
    else
        target_url="$e_store_url"
    fi
    _tui_open_claim_url "Epic Free Game :: $e_title" "$target_url"
}

gog_free_games_interactive() {
    require_tui "GOG Free Games" || return $?
    local rows=""
    rows=$(gog_free_games --status 2>/dev/null || true)
    if [ -z "$rows" ]; then
        tui_modal_notice "GOG Giveaways & Free Catalog" "No GOG free titles available (or offline with empty cache)."
        return 0
    fi
    local pick="" f_rc=0
    pick=$(printf '%s\n' "$rows" | fzf --multi --delimiter=$'\t' --with-nth=1,2,4,5 \
        --expect=alt-c \
        --border-label="  ╢ gamectl :: GOG Giveaways & Free Games (Standalone) ╟  " --border-label-pos=2 \
        --header="Tab: Select │ Enter: Claim Selected │ Alt-C: Claim All Unclaimed │ Esc: Back" \
        --prompt="GOG Free > " --reverse) || f_rc=$?
    check_fzf_status "$f_rc" || return $?
    [ "$f_rc" -eq 130 ] || [ -z "$pick" ] && return 0

    local key_pressed="" sel_line="" g_url=""
    local -a selected_urls=()
    local line_no=0
    while IFS= read -r sel_line; do
        if [ "$line_no" -eq 0 ]; then
            key_pressed="$sel_line"
            line_no=1
            continue
        fi
        [ -n "$sel_line" ] || continue
        IFS=$'\t' read -r _ _ _ _ _ g_url <<< "$sel_line"
        [ -n "$g_url" ] && selected_urls+=("$g_url")
    done <<< "$pick"

    if [ "$key_pressed" = "alt-c" ]; then
        tui_exec_action "Claim All GOG Free Games" gog_claim_free_games --all-free --open-all
        return 0
    fi
    [ "${#selected_urls[@]}" -gt 0 ] || return 0
    _tui_open_claim_urls "GOG Free Claim (${#selected_urls[@]} game)" "${selected_urls[@]}"
}

_browse_store_owned_interactive() {
    local store_lower="$1" store_label="$2" list_fn="$3"
    require_tui "$store_label" || return $?
    local rows="" err_msg=""
    if ! rows=$("$list_fn" 2>&1); then
        err_msg="$rows"
        tui_modal_notice "$store_label" "Could not load owned games.\n\nDetails:\n${err_msg:-Login first via Ctrl-A -> Login.}"
        return 0
    fi
    if [ -z "$rows" ] || [[ "$rows" == "[INFO]"* ]]; then
        tui_modal_notice "$store_label" "No owned $store_label games returned."
        return 0
    fi
    local pick="" f_rc=0
    pick=$(printf '%s\n' "$rows" | fzf --delimiter=$'\t' --with-nth=3,4,5 \
        --border-label="  ╢ gamectl :: $store_label ╟  " --border-label-pos=2 \
        --header="Enter: Download [AVAILABLE] game into Library │ Esc: Return" --prompt="${store_lower^^} > " \
        --reverse) || f_rc=$?
    check_fzf_status "$f_rc" || return $?
    [ "$f_rc" -eq 130 ] || [ -z "$pick" ] && return 0
    local r_id r_title r_status
    IFS=$'\t' read -r _ r_id r_title _ r_status <<< "$pick"
    if [ "$r_status" = "INSTALLED" ]; then
        tui_modal_notice "$store_label" "'$r_title' is already installed and ready to launch in Game Library."
        return 0
    fi
    local dest_dir=""
    dest_dir="$(resolve_target_library_dir "$r_title")"
    tui_exec_action "${store_lower^^} Download ($r_title)" store_dispatch "$store_lower" download "$r_id" "$dest_dir"
}

browse_epic_owned_interactive() { _browse_store_owned_interactive "epic" "Epic Owned Library" "epic_list_owned"; }
browse_gog_owned_interactive() { _browse_store_owned_interactive "gog" "GOG Owned Library" "gog_list_owned"; }

store_accounts_interactive() {
    require_tui "Store Accounts & Login" || return $?
    while true; do
        local acct_entries
        acct_entries=$(cat <<'EOF'
auth-status	[STATUS]  Check All Store Auth Status — Steam/LuaTools, GOG, Epic & Amazon
login-epic	[EPIC]    Login Epic Games            — Native OAuth (gamectl-core)
login-gog	[GOG]     Login GOG Galaxy            — Native OAuth (gamectl-core)
login-amazon	[AMAZON]  Login Amazon Games          — Delegate to nile CLI
login-luatools	[STEAM]   Login LuaTools              — 6-char code or refresh token
EOF
)
        local pick="" p_rc=0
        flush_tty_input
        pick=$(printf '%s\n' "$acct_entries" | fzf --delimiter=$'\t' --with-nth=2 \
            --border-label="  ╢ gamectl :: Store Accounts & Login ╟  " --border-label-pos=2 \
            --header="Enter: Run │ Esc: Back" --prompt="Account > " --reverse 2>/dev/null) || p_rc=$?
        check_fzf_status "$p_rc" || return $?
        [ "$p_rc" -eq 130 ] && return 0
        [ -z "$pick" ] && continue

        local act="${pick%%$'\t'*}"
        case "$act" in
            auth-status)
                local st_out=""
                st_out=$(auth_hub_cli status 2>&1 || true)
                tui_modal_notice "Store & Auth Status" "$st_out" || return $? ;;
            login-epic)   tui_exec_interactive "Epic OAuth Login" auth_hub_cli epic || true ;;
            login-gog)    tui_exec_interactive "GOG OAuth Login" auth_hub_cli gog || true ;;
            login-amazon) tui_exec_interactive "Amazon Login" auth_hub_cli amazon || true ;;
            login-luatools)
                local lt_tok="" lt_rc=0
                lt_tok=$(tui_prompt_input "LuaTools Login" "Enter 6-char code, refresh token, or JSON path (Esc: Cancel)" "" "Token > ") || lt_rc=$?
                [ "$lt_rc" -ne 0 ] || [ -z "$lt_tok" ] && continue
                tui_exec_interactive "LuaTools Auth" auth_hub_cli luatools "$lt_tok" || true ;;
        esac
    done
}

store_hub_interactive() {
    require_tui "Store Hub" || return $?
    while true; do
        local hub_entries
        hub_entries=$(cat <<'EOF'
epic-free	[FREEBIES]  Epic Free Games & Claim     — Weekly freebies + Alt-C 1-click claim
gog-free	[FREEBIES]  GOG Free Games & Claim      — Standalone freebies + Alt-C Claim All
epic-owned	[LIBRARY]   Epic Owned Games            — Browse & download owned Epic games
gog-owned	[LIBRARY]   GOG Owned Games             — Browse & download owned GOG games
search-all	[SEARCH]    Cross-Store Search          — Search Steam, GOG, Epic & Amazon
gog-import	[IMPORT]    Import GOG Offline Installer — Extract setup.exe / installer.sh
accounts	[ACCOUNTS]  Store Accounts & Login      — Check status & login Epic, GOG, Amazon, LuaTools
EOF
)
        local pick="" p_rc=0
        flush_tty_input
        pick=$(printf '%s\n' "$hub_entries" | fzf --delimiter=$'\t' --with-nth=2 \
            --border-label="  ╢ gamectl :: Store Hub ╟  " --border-label-pos=2 \
            --header="Enter: Open │ Esc: Dashboard" --prompt="Store > " --reverse 2>/dev/null) || p_rc=$?
        check_fzf_status "$p_rc" || return $?
        [ "$p_rc" -eq 130 ] && return 0
        [ -z "$pick" ] && continue

        local act="${pick%%$'\t'*}"
        case "$act" in
            epic-free)  epic_free_games_interactive || return $? ;;
            gog-free)   gog_free_games_interactive || return $? ;;
            epic-owned) browse_epic_owned_interactive || return $? ;;
            gog-owned)  browse_gog_owned_interactive || return $? ;;
            search-all) search_stores_interactive || return $? ;;
            gog-import)
                local inst_path="" ip_rc=0
                inst_path=$(tui_prompt_input "Import GOG Offline Installer" "Full path to setup_*.exe or *.sh installer (Esc: Cancel)" "" "Installer > ") || ip_rc=$?
                [ "$ip_rc" -ne 0 ] || [ -z "$inst_path" ] && continue
                tui_exec_action "Import GOG Offline Installer" install_gog_offline "$inst_path" || true ;;
            accounts)   store_accounts_interactive || return $? ;;
        esac
    done
}

build_store_action_palette() {
    local store="${1:-STANDALONE}" game_dir="${2:-}" game_bin="${3:-}" appid="${4:-}"
    store="${store^^}"
    [ -n "$store" ] || store="STANDALONE"
    local is_win=0
    case "${game_bin,,}" in *.exe) is_win=1 ;; esac
    [ -n "$game_dir" ] && [ -d "$game_dir/pfx" ] && is_win=1

    case "$store" in
        EPIC)
            printf '%s\t%s\t%s\n' \
                "epic-screamapi" "ScreamAPI DLC Unlock" "Opt-in Epic DLC entitlement shim" \
                "epic-screamapi-revert" "Revert ScreamAPI" "Restore original EOSSDK DLLs" \
                "epic-sync" "Sync Epic Metadata/Saves" "Sync cloud saves via Epic CLI" ;;
        GOG)
            printf '%s\t%s\t%s\n' \
                "gog-sync" "Sync GOG Store" "Backup saves & run gogdl cloud save sync" ;;
        AMAZON)
            printf '%s\t%s\t%s\n' \
                "amazon-sync" "Sync Amazon Store" "Backup saves & run nile cloud sync" ;;
        *)
            printf '%s\t%s\t%s\n' \
                "gbe-inject" "Inject Standalone GBE" "Apply Goldberg Steam Emulator & ./saves" \
                "steamstub-audit" "Detect SteamStub DRM" "Inspect binary for SteamStub DRM wrapper" \
                "steamstub-unpack" "Unpack SteamStub Binary" "Unpack PE/ELF SteamStub binary offline" \
                "mod-overrides" "Mod / OnlineFix Overrides" "Configure OnlineFix & BepInEx DLL overrides" \
                "fixes" "Community Fixes" "Check or apply verified community fixes" \
                "persona" "LAN Persona / SteamID" "Configure offline player name & SteamID64"
            if [[ "$appid" =~ ^[0-9]+$ ]]; then
                printf '%s\t%s\t%s\n' "protondb" "ProtonDB Report" "Query community Proton compatibility tier"
            fi ;;
    esac

    if [ "$is_win" -eq 1 ]; then
        printf '%s\t%s\t%s\n' \
            "pfx" "Wine Prefix Manager" "Launch winecfg, regedit, cmd, winetricks or clean" \
            "prefix-saves-collect" "Collect Prefix Saves" "Gather prefix saves into ./saves/_prefix_saves" \
            "prefix-saves-restore" "Restore Prefix Saves" "Restore staged saves back to Wine prefix"
    fi

    printf '%s\t%s\t%s\n' \
        "trainer" "Launch Trainer" "Select & run trainer from .trainers/ inside prefix" \
        "dev-profile" "Developer Profiler" "Inspect WINEDEBUG / Vulkan / GBE diagnostics" \
        "lan-share" "P2P LAN Share" "Push game assets or manifests to companion peer" \
        "wrappers" "Configure Wrappers" "GameMode, MangoHud, Gamescope FSR & GLThread" \
        "remote-sync" "Remote Save Sync" "Push or pull saves via SSH or rclone" \
        "fetch-art" "Fetch Steam Artwork" "Download cover, hero & logo artwork" \
        "add-to-steam" "Add Non-Steam Shortcut" "Register non-Steam shortcut in shortcuts.vdf" \
        "desktop" "Create Desktop Shortcut" "Install .desktop launcher entry"
}

open_store_action_palette() {
    local appid="${1:-}" title="${2:-}" _status="${3:-}" dir="${4:-}" bin="${5:-}" store="${6:-STANDALONE}"
    [ -n "$dir" ] || return 0
    local palette="" rows="" act_id act_lbl act_desc
    palette=$(build_store_action_palette "$store" "$dir" "$bin" "$appid")
    [ -n "$palette" ] || return 0
    while IFS=$'\t' read -r act_id act_lbl act_desc; do
        [ -n "$act_id" ] || continue
        declare -F validate_tui_fields >/dev/null 2>&1 && { validate_tui_fields "$act_id" "$act_lbl" "$act_desc" || return 1; }
        rows+="${act_id}"$'\t'"${act_lbl} — ${act_desc}"$'\n'
    done <<< "$palette"

    local pick="" p_rc=0
    pick=$(tui_action_palette "Actions :: ${title:-$dir} [$store]" "Select Action (Enter: Run │ Esc: Return)" "$rows" "" "Action > ") || p_rc=$?
    [ "$p_rc" -eq 130 ] && return 0
    [ "$p_rc" -ne 0 ] && return "$p_rc"
    [ -n "$pick" ] || return 0

    local action="${pick%%$'\t'*}" bin_abs="$bin"
    [ -n "$bin_abs" ] && [[ "$bin_abs" != /* ]] && bin_abs="$dir/$bin_abs"
    [ -z "$bin_abs" ] && declare -F find_game_binary >/dev/null 2>&1 && bin_abs="$(find_game_binary "$dir" 2>/dev/null || true)"

    case "$action" in
        epic-screamapi)        tui_run_engine --fail-title "ScreamAPI Error" "ScreamAPI Unlock ($title)" epic_cli screamapi "$dir" ;;
        epic-screamapi-revert) tui_run_engine --fail-title "ScreamAPI Revert Error" "Revert ScreamAPI ($title)" epic_cli screamapi "$dir" --revert ;;
        epic-sync)             tui_run_engine --fail-title "Epic Sync Error" "Sync Epic Saves ($title)" store_dispatch epic sync "$appid" "$dir" ;;
        gog-sync)              tui_run_engine --fail-title "GOG Sync Error" "Sync GOG Saves ($title)" store_dispatch gog sync "$appid" "$dir" ;;
        amazon-sync)           tui_run_engine --fail-title "Amazon Sync Error" "Sync Amazon ($title)" store_dispatch amazon sync "$appid" "$dir" ;;
        gbe-inject)            tui_run_engine --fail-title "GBE Injection Failed" "GBE Injection ($title)" inject_game "$dir" "$appid" --no-sync ;;
        steamstub-audit)       tui_run_engine --fail-title "SteamStub Audit Error" "SteamStub Audit ($title)" diagnose_steamstub "$bin_abs" ;;
        steamstub-unpack)      tui_run_engine --fail-title "SteamStub Unpack Error" "Unpack SteamStub ($title)" cli_unpack_stub "$bin_abs" ;;
        mod-overrides)         tui_run_engine --fail-title "Overrides Error" "Mod/OnlineFix Overrides ($title)" setup_onlinefix "$dir" --yes ;;
        fixes)                 manage_game_fixes_interactive "$appid" "$title" "$dir" ;;
        persona)               set_id_interactive "$dir" "$title" ;;
        protondb)              tui_exec_interactive "ProtonDB Report ($appid)" query_protondb "$appid" ;;
        pfx)                   tui_exec_interactive "Wine Prefix Manager ($title)" manage_prefix "$dir" ;;
        prefix-saves-collect)  tui_run_engine --fail-title "Collect Saves Error" "Collect Prefix Saves ($title)" collect_prefix_saves "$dir" ;;
        prefix-saves-restore)  tui_run_engine --fail-title "Restore Saves Error" "Restore Prefix Saves ($title)" restore_prefix_saves "$dir" ;;
        trainer)               tui_exec_interactive "In-Prefix Trainer ($title)" launch_game_trainer "$dir" ;;
        dev-profile)           tui_exec_interactive "Developer Profiler ($title)" configure_dev_profile "$dir" status ;;
        lan-share)             tui_exec_interactive "P2P LAN Share ($title)" lan_share "$dir" ;;
        wrappers)              configure_wrappers "$dir" "$title" ;;
        remote-sync)           remote_sync_interactive "$dir" "$title" ;;
        fetch-art)             tui_run_engine --fail-title "Artwork Error" "Fetch Artwork ($title)" fetch_steam_artwork "$dir" "$appid" ;;
        add-to-steam)          tui_run_engine --fail-title "Steam Shortcut Error" "Add Steam Shortcut ($title)" add_steam_shortcut "$dir" "$title" ;;
        desktop)               tui_run_engine --fail-title "Desktop Entry Error" "Create Desktop Entry ($title)" create_desktop_entry "$dir" "$title" ;;
    esac
}
