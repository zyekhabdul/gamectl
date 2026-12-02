# ==============================================================================
# DRM-Free GOG Store Adapter (gamectl-core native / gogdl / lgogdownloader)
# ==============================================================================

_gog_resolve_cli() {
    if [ "${GAMECTL_GOG_ENGINE:-auto}" = "core" ]; then
        declare -F resolve_gamectl_core_bin >/dev/null 2>&1 && resolve_gamectl_core_bin >/dev/null 2>&1 && { echo "gamectl-core"; return 0; }
        return 1
    fi
    command -v gogdl >/dev/null 2>&1 && { echo "gogdl"; return 0; }
    command -v lgogdownloader >/dev/null 2>&1 && { echo "lgogdownloader"; return 0; }
    declare -F resolve_gamectl_core_bin >/dev/null 2>&1 && resolve_gamectl_core_bin >/dev/null 2>&1 && { echo "gamectl-core"; return 0; }
    return 1
}

_gog_auth_session_present() {
    local xdg_cfg="${XDG_CONFIG_HOME:-$HOME/.config}"
    if [ -n "${GAMECTL_GOG_AUTH_FILE:-}" ]; then
        [ -s "$GAMECTL_GOG_AUTH_FILE" ] || [ -s "${GAMECTL_GOGDL_AUTH_FILE:-$xdg_cfg/gogdl/auth.json}" ] || [ -s "$xdg_cfg/lgogdownloader/cookies.txt" ]
        return $?
    fi
    [ -s "$xdg_cfg/gamectl/gog_auth.json" ] \
        || [ -s "${GAMECTL_GOGDL_AUTH_FILE:-$xdg_cfg/gogdl/auth.json}" ] \
        || [ -s "$xdg_cfg/lgogdownloader/cookies.txt" ] \
        || [ -s "$xdg_cfg/heroic/gog_store/auth.json" ] \
        || { [ -z "${XDG_CONFIG_HOME:-}" ] && [ -s "$HOME/.var/app/com.heroicgameslauncher.hgl/config/heroic/gog_store/auth.json" ]; }
}

store_gog_available() { _gog_resolve_cli >/dev/null 2>&1; }

store_gog_status() {
    local cli_name="" cli_path="" cli_status="missing (optional: build gamectl-core or install gogdl or lgogdownloader)"
    cli_name="$(_gog_resolve_cli 2>/dev/null || true)"
    if [ "$cli_name" = "gamectl-core" ]; then
        cli_path="$(resolve_gamectl_core_bin 2>/dev/null || echo "gamectl-core")"
        cli_status="ready (gamectl-core: $cli_path)"
    elif [ -n "$cli_name" ]; then
        cli_path="$(command -v "$cli_name" 2>/dev/null || echo "$cli_name")"
        cli_status="ready ($cli_name: $cli_path)"
    fi
    local ext_status="missing (optional: install innoextract for offline .exe installers)"
    if command -v innoextract >/dev/null 2>&1; then
        ext_status="ready (innoextract: $(command -v innoextract 2>/dev/null || echo innoextract))"
    fi
    local auth_status="unconfigured (run 'gamectl gog auth')"
    if [ "$cli_name" = "gamectl-core" ] && [ -x "$cli_path" ]; then
        auth_status="$("$cli_path" gog status 2>/dev/null || echo "$auth_status")"
    elif _gog_auth_session_present; then
        auth_status="session present (external tool-managed)"
    fi
    printf 'store=gog\n  cli      : %s\n  extractor: %s\n  auth     : %s\n' "$cli_status" "$ext_status" "$auth_status"
    return 0
}

_gog_parse_catalog_json() {
    jq -r '
        (if type == "array" then . elif (.products | type) == "array" then .products else error("invalid") end) as $items |
        if any($items[]?; ((.id // "") | tostring | test("[\\t\\r\\n]")) or ((.title // .name // "") | tostring | test("[\\t\\r\\n]"))) then
            error("TUI catalog contains TAB, CR or newline")
        else
            $items[] | [
                ((.id // "") | tostring), ((.title // .name // "") | tostring),
                (if (.platforms | type) == "string" and (.platforms | length) > 0 then .platforms
                 elif (.operatingSystems | type) == "array" and (.operatingSystems | length) > 0 then
                    ([.operatingSystems[] | tostring | ascii_downcase | if . == "osx" then "mac" else . end] | join(","))
                 else
                    ([ (if (.worksOn.Linux // .worksOn.linux // false) then "linux" else empty end),
                       (if (.worksOn.Windows // .worksOn.windows // false) then "windows" else empty end),
                       (if (.worksOn.Mac // .worksOn.mac // false) then "mac" else empty end)
                     ] | join(",") | if length == 0 then "unknown" else . end)
                end)
            ] | @tsv
        end' 2>/dev/null
}

_gog_emit_catalog_rows() {
    local parsed_rows="$1"
    declare -A installed_ids=()
    if declare -F scan_installed_games >/dev/null 2>&1; then
        local ins_id
        while IFS=$'\t' read -r ins_id _; do
            ins_id="${ins_id//[[:space:]]/}"
            [ -n "$ins_id" ] && installed_ids["$ins_id"]=1
        done < <(scan_installed_games --store GOG 2>/dev/null || true)
    fi

    local prod_id title platforms row_status
    while IFS=$'\t' read -r prod_id title platforms; do
        [ -n "$prod_id" ] || continue
        declare -F validate_tui_fields >/dev/null 2>&1 && { validate_tui_fields "$prod_id" "$title" "$platforms" || return 1; }
        row_status="AVAILABLE"
        [ -n "${installed_ids["$prod_id"]:-}" ] && row_status="INSTALLED"
        printf 'GOG\t%s\t%s\t%s\t%s\n' "$prod_id" "$title" "${platforms:-unknown}" "$row_status"
    done <<< "$parsed_rows"
}

store_gog_search() {
    local query="${1:-}" cli_name="" raw_out="" parsed_rows=""
    [ -n "$query" ] || { echo "[ERROR] Usage: store_gog_search <query>" >&2; return 1; }
    cli_name="$(_gog_resolve_cli 2>/dev/null || true)"

    if [ "$cli_name" = "gogdl" ]; then
        raw_out=$(gogdl search "$query" 2>/dev/null || true)
    elif [ "$cli_name" = "lgogdownloader" ]; then
        raw_out=$(lgogdownloader --list-details --game "$query" 2>/dev/null || true)
    fi

    local trimmed_out="${raw_out#"${raw_out%%[![:space:]]*}"}"
    if [ -n "$trimmed_out" ] && { [[ "$trimmed_out" == "{"* ]] || [[ "$trimmed_out" == "["* ]]; }; then
        parsed_rows=$(printf '%s' "$raw_out" | _gog_parse_catalog_json) || { echo "[ERROR] Invalid GOG search catalog." >&2; return 1; }
    elif [ -n "$raw_out" ] && [[ "$raw_out" == *$'\t'* ]]; then
        parsed_rows="$raw_out"
    elif command -v curl >/dev/null 2>&1 && command -v jq >/dev/null 2>&1; then
        local enc_q api_url api_raw
        enc_q=$(python3 -c "import urllib.parse, sys; print(urllib.parse.quote(sys.argv[1]))" "$query")
        api_url="${GAMECTL_GOG_SEARCH_URL:-https://catalog.gog.com/v1/catalog?limit=30&query=like:${enc_q}&productType=in:game,pack}"
        api_raw=$(curl -fsS --connect-timeout 5 --max-time 15 "$api_url" 2>/dev/null || true)
        [ -n "$api_raw" ] && { parsed_rows=$(printf '%s' "$api_raw" | _gog_parse_catalog_json) || { echo "[ERROR] Invalid GOG search catalog." >&2; return 1; }; }
    fi
    [ -n "$parsed_rows" ] || { echo "[ERROR] GOG catalog search failed or returned no results." >&2; return 1; }
    _gog_emit_catalog_rows "$parsed_rows"
}

gog_list_owned() {
    local cli_name="" raw_out="" parsed_rows=""
    cli_name="$(_gog_resolve_cli 2>/dev/null || true)"
    [ -n "$cli_name" ] || { echo "[ERROR] GOG engine not available (build gamectl-core or install gogdl)." >&2; return 1; }

    if [ "$cli_name" = "gamectl-core" ]; then
        local core_bin
        core_bin="$(resolve_gamectl_core_bin)"
        raw_out=$("$core_bin" gog list --json 2>/dev/null) || { echo "[ERROR] GOG library query failed (gamectl-core gog list --json)." >&2; return 1; }
    elif [ "$cli_name" = "gogdl" ]; then
        raw_out=$(gogdl list 2>/dev/null || true)
    else
        raw_out=$(lgogdownloader --list 2>/dev/null || true)
    fi

    local trimmed="${raw_out#"${raw_out%%[![:space:]]*}"}"
    if [ -n "$trimmed" ] && { [[ "$trimmed" == "{"* ]] || [[ "$trimmed" == "["* ]]; }; then
        parsed_rows=$(printf '%s' "$raw_out" | _gog_parse_catalog_json) || { echo "[ERROR] Invalid GOG owned library JSON." >&2; return 1; }
    elif [ -n "$raw_out" ] && [[ "$raw_out" == *$'\t'* ]]; then
        parsed_rows="$raw_out"
    else
        echo "[ERROR] GOG owned library query returned unsupported format." >&2
        return 1
    fi
    [ -n "$parsed_rows" ] || { echo "[INFO] No owned GOG games returned." >&2; return 0; }
    _gog_emit_catalog_rows "$parsed_rows"
}

_gog_parse_free_games_json() {
    local state_tag="${1:-FREE}" include_demos="${2:-0}" include_mods="${3:-0}"
    jq -r --arg tag "$state_tag" --argjson demos "$include_demos" --argjson mods "$include_mods" '
        (if (.products | type) == "array" then .products elif type == "array" then . else error("invalid") end) as $items |
        if any($items[]?; ((.id // "") | tostring | test("[\\t\\r\\n]")) or ((.title // .name // "") | tostring | test("[\\t\\r\\n]")) or ((.storeLink // "") | tostring | test("[\\t\\r\\n]")) or ((.url // "") | tostring | test("[\\t\\r\\n]")) or ((.slug // "") | tostring | test("[\\t\\r\\n]"))) then
            error("TUI free catalog contains TAB, CR or newline")
        else
            $items[] |
            ((.id // "") | tostring) as $id |
            ((.title // .name // $id) | tostring) as $title |
            (([(.tags // [])[]? | .slug? // empty] | index("demo")) != null) as $has_demo_tag |
            ($title | test("(?i)\\b(tech )?demo\\b")) as $has_demo_title |
            select($demos == 1 or (($has_demo_tag or $has_demo_title) | not)) |
            (([(.tags // [])[]? | .slug? // empty] | (index("mod") != null or index("dlc") != null)) or ((.productType // "") | ascii_downcase == "dlc")) as $is_mod_or_dlc |
            select($mods == 1 or ($is_mod_or_dlc | not)) |
            (if (.operatingSystems | type) == "array" and (.operatingSystems | length) > 0 then
                ([.operatingSystems[] | tostring | ascii_downcase | if . == "osx" then "mac" else . end] | join(","))
             else
                ([ (if (.worksOn.Linux // .worksOn.linux // false) then "linux" else empty end),
                   (if (.worksOn.Windows // .worksOn.windows // false) then "windows" else empty end),
                   (if (.worksOn.Mac // .worksOn.mac // false) then "mac" else empty end)
                 ] | join(",") | if length == 0 then "unknown" else . end)
             end) as $plats |
            ((.storeLink // .url // "") | tostring) as $u |
            ((.slug // "") | tostring) as $slug |
            (if ($u | startswith("http")) then $u
             elif ($u | length) > 0 then ("https://www.gog.com" + $u)
             elif ($slug | length) > 0 then ("https://www.gog.com/en/game/" + $slug)
             else "https://www.gog.com/#giveaway" end) as $claim |
            select($id != "") |
            [$tag, $id, $title, $plats, $claim] | @tsv
        end' 2>/dev/null
}

gog_free_games() {
    local arg
    for arg in "$@"; do
        case "$arg" in
            --status|--no-auth|--unclaimed-only)
                gog_free_games_detailed "$@"
                return $? ;;
        esac
    done

    local as_json=0 refresh=0 include_demos=0 include_mods=0
    for arg in "$@"; do
        case "$arg" in
            --json) as_json=1 ;;
            --refresh|-r) refresh=1 ;;
            --include-demos) include_demos=1 ;;
            --include-mods) include_mods=1 ;;
            --help|-h) echo "Usage: gamectl gog free [--status] [--json] [--refresh] [--include-demos] [--include-mods] [--no-auth] [--unclaimed-only]"; return 0 ;;
            *) echo "[ERROR] Unknown option '$arg' for gog free" >&2; return 1 ;;
        esac
    done

    local cache_dir="${XDG_CACHE_HOME:-$HOME/.cache}/gamectl"
    [ "$refresh" -eq 1 ] && rm -f "$cache_dir/gog_giveaways.json" "$cache_dir/gog_free_games.json" 2>/dev/null || true

    local give_url="${GAMECTL_GOG_GIVEAWAY_URL:-https://catalog.gog.com/v1/catalog?limit=24&discounted=eq:true&price=between:0,0&productType=in:game,pack}"
    local free_url="${GAMECTL_GOG_FREE_URL:-https://catalog.gog.com/v1/catalog?limit=48&price=between:0,0&productType=in:game,pack&order=desc:bestselling}"
    local raw_give="" raw_free=""
    if declare -F fetch_cached_json >/dev/null 2>&1; then
        raw_give=$(fetch_cached_json "$give_url" "gog_giveaways" 1800 2>/dev/null || true)
        raw_free=$(fetch_cached_json "$free_url" "gog_free_games" 1800 2>/dev/null || true)
    elif command -v curl >/dev/null 2>&1; then
        raw_give=$(curl -fsS --connect-timeout 5 --max-time 15 "$give_url" 2>/dev/null || true)
        raw_free=$(curl -fsS --connect-timeout 5 --max-time 15 "$free_url" 2>/dev/null || true)
    fi
    [ -n "$raw_give" ] || [ -n "$raw_free" ] || { echo "[ERROR] Failed to fetch GOG free games catalog." >&2; return 1; }

    if [ "$as_json" -eq 1 ]; then
        jq -n --argjson g "${raw_give:-null}" --argjson f "${raw_free:-null}" '{giveaways: $g, free: $f}' 2>/dev/null || printf '%s\n' "${raw_free:-$raw_give}"
        return 0
    fi

    local parsed_give="" parsed_free=""
    if [ -n "$raw_give" ]; then
        parsed_give=$(printf '%s' "$raw_give" | _gog_parse_free_games_json "GIVEAWAY" "$include_demos" "$include_mods") || { echo "[ERROR] Invalid GOG giveaways JSON." >&2; return 1; }
    fi
    if [ -n "$raw_free" ]; then
        parsed_free=$(printf '%s' "$raw_free" | _gog_parse_free_games_json "FREE" "$include_demos" "$include_mods") || { echo "[ERROR] Invalid GOG free games JSON." >&2; return 1; }
    fi

    local combined="" gstate gid gtitle gplats gurl
    declare -A seen_ids=()
    for line_src in "$parsed_give" "$parsed_free"; do
        [ -n "$line_src" ] || continue
        while IFS=$'\t' read -r gstate gid gtitle gplats gurl; do
            [ -n "$gid" ] || continue
            [ -n "${seen_ids["$gid"]:-}" ] && continue
            declare -F validate_tui_fields >/dev/null 2>&1 && { validate_tui_fields "$gstate" "$gid" "$gtitle" "$gplats" "$gurl" || return 1; }
            seen_ids["$gid"]=1
            combined+="${gstate}"$'\t'"${gid}"$'\t'"${gtitle}"$'\t'"${gplats}"$'\t'"${gurl}"$'\n'
        done <<< "$line_src"
    done
    [ -n "$combined" ] || { echo "[INFO] No free GOG titles found." >&2; return 0; }
    printf '%s' "$combined"
}

store_gog_list_installed() {
    declare -F scan_installed_games >/dev/null 2>&1 || { echo "[ERROR] scan_installed_games is unavailable." >&2; return 1; }
    scan_installed_games --store GOG "$@"
}

store_gog_download() {
    local product_id="${1:-}" cli_name=""
    if [ -z "$product_id" ] || [[ ! "$product_id" =~ ^[0-9A-Za-z_-]+$ ]]; then
        echo "[ERROR] Usage: store_gog_download <product_id> [target_dir] [--platform windows|linux|osx] [options...]" >&2
        return 1
    fi
    cli_name="$(_gog_resolve_cli 2>/dev/null || true)"
    [ -n "$cli_name" ] || { echo "[ERROR] GOG engine not available (build gamectl-core or install gogdl/lgogdownloader)." >&2; return 1; }
    local target_dir="${GAMECTL_LIBRARY_DIR:-$HOME/GOG Games}/gog_${product_id}"
    if [ -n "${2:-}" ] && [[ "${2:-}" != -* ]]; then target_dir="$2"; shift 2; else shift; fi

    local req_platform="windows" is_dry_run=0 idx=0
    local -a opts=("$@")
    while [ "$idx" -lt "${#opts[@]}" ]; do
        case "${opts[$idx]}" in
            --platform)
                [ $((idx + 1)) -lt "${#opts[@]}" ] && req_platform="${opts[$((idx + 1))],,}"
                idx=$((idx + 2)) ;;
            --platform=*)
                req_platform="${opts[$idx]#--platform=}"
                req_platform="${req_platform,,}"
                idx=$((idx + 1)) ;;
            --dry-run|-n)
                is_dry_run=1
                idx=$((idx + 1)) ;;
            *)
                idx=$((idx + 1)) ;;
        esac
    done

    if [ "$cli_name" = "gamectl-core" ]; then
        local core_bin
        core_bin="$(resolve_gamectl_core_bin)"
        if [ "$req_platform" = "linux" ] && [ "$is_dry_run" -eq 0 ]; then
            local tmp_sh
            tmp_sh=$(mktemp "${TMPDIR:-/tmp}/gog_linux_${product_id}_XXXXXX.sh") || return 1
            if ! "$core_bin" gog download-installer "$product_id" --out "$tmp_sh" "$@"; then
                rm -f "$tmp_sh"
                return 1
            fi
            install_gog_offline "$tmp_sh" "$target_dir" || { rm -f "$tmp_sh"; return 1; }
            rm -f "$tmp_sh"
        else
            [ "$is_dry_run" -eq 0 ] && { mkdir -p "$target_dir" || return 1; }
            "$core_bin" gog install "$product_id" --dir "$target_dir" "$@" || return $?
            if [ "$is_dry_run" -eq 0 ]; then
                mkdir -p "$target_dir/saves" || true
                if [ "$req_platform" = "windows" ] && declare -F _gog_init_windows_prefix >/dev/null 2>&1; then
                    _gog_init_windows_prefix "$target_dir" "$product_id" || true
                fi
            fi
        fi
    elif [ "$cli_name" = "gogdl" ]; then
        mkdir -p "$target_dir" || return 1
        gogdl download "$product_id" --path "$target_dir" "$@" || return $?
    else
        mkdir -p "$target_dir" || return 1
        lgogdownloader --download --game "$product_id" --directory "$target_dir" "$@" || return $?
    fi
    declare -F invalidate_scan_cache >/dev/null 2>&1 && invalidate_scan_cache || true
}

store_gog_sync() {
    local product_id="${1:-}" game_dir="${2:-}"
    if [ -z "$product_id" ] || [ -z "$game_dir" ] || [ ! -d "$game_dir" ]; then
        echo "[ERROR] Usage: store_gog_sync <product_id> <existing_game_dir> [options...]" >&2
        return 1
    fi
    shift 2
    command -v gogdl >/dev/null 2>&1 || { echo "[ERROR] GOG cloud save sync requires gogdl." >&2; return 1; }
    declare -F backup_save >/dev/null 2>&1 && { backup_save "$game_dir" true || return $?; }
    gogdl save-sync "$game_dir" "$product_id" "$@"
}

gog_cli() {
    local action="${1:-status}" cli_name=""
    [ $# -gt 0 ] && shift
    cli_name="$(_gog_resolve_cli 2>/dev/null || true)"
    case "$action" in
        status) store_dispatch gog status ;;
        auth-url)
            if declare -F resolve_gamectl_core_bin >/dev/null 2>&1 && resolve_gamectl_core_bin >/dev/null 2>&1; then
                "$(resolve_gamectl_core_bin)" gog auth-url
            else
                echo "https://auth.gog.com/auth?client_id=46899977096215655&redirect_uri=https%3A%2F%2Fembed.gog.com%2Fon_login_success%3Forigin%3Dclient&response_type=code&layout=client2"
            fi ;;
        auth)
            if [ "$cli_name" = "gamectl-core" ]; then
                "$(resolve_gamectl_core_bin)" gog auth "$@"
            elif [ "$cli_name" = "gogdl" ]; then
                gogdl auth "$@"
            elif [ "$cli_name" = "lgogdownloader" ]; then
                lgogdownloader --login "$@"
            else
                echo "[ERROR] GOG auth requires gamectl-core, gogdl, or lgogdownloader." >&2; return 1
            fi ;;
        list) gog_list_owned "$@" ;;
        free) gog_free_games "$@" ;;
        claim) gog_claim_free_games "$@" ;;
        autoclaim) gog_claim_free_games --runner auto "$@" ;;
        watch) gog_watch_free_games "$@" ;;
        schedule) gog_schedule_manage "$@" ;;
        search) store_dispatch gog search "$@" ;;
        info)
            if [ "$cli_name" = "gamectl-core" ]; then
                "$(resolve_gamectl_core_bin)" gog info "$@"
            elif [ "$cli_name" = "gogdl" ]; then
                gogdl info "$@"
            else
                echo "[ERROR] GOG info requires gamectl-core or gogdl." >&2; return 1
            fi ;;
        download) store_dispatch gog download "$@" ;;
        sync) store_dispatch gog sync "$@" ;;
        install-offline|install) install_gog_offline "$@" ;;
        --help|-h|help) echo "Usage: gamectl gog <status|auth|auth-url|list|free|claim|autoclaim|watch|schedule|search|info|download|sync|install-offline> [args...]" ;;
        *) echo "[ERROR] Unknown gog subcommand '$action'. Usage: gamectl gog <status|auth|auth-url|list|free|claim|autoclaim|watch|schedule|search|info|download|sync|install-offline> [args...]" >&2; return 1 ;;
    esac
}

if [ -z "${GAMECTL_BUNDLED:-}" ] && [ -n "${BASH_SOURCE[0]:-}" ]; then
    _gog_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" 2>/dev/null && pwd)"
    if [ -f "$_gog_dir/21_gog_installer.sh" ]; then
        # shellcheck source=/dev/null
        source "$_gog_dir/21_gog_installer.sh"
    fi
    if [ -f "$_gog_dir/22_gog_claim.sh" ]; then
        # shellcheck source=/dev/null
        source "$_gog_dir/22_gog_claim.sh"
    fi
    unset _gog_dir
fi
