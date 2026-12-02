# ==============================================================================
# GOG Giveaways Ownership Diff, 1-Click Claim, Watchdog & External Bridge
# ==============================================================================

_gog_fetch_owned_ids() {
    declare -F _gog_auth_session_present >/dev/null 2>&1 || return 1
    _gog_auth_session_present || return 1

    local cli_name=""
    cli_name="$(_gog_resolve_cli 2>/dev/null || true)"
    [ -n "$cli_name" ] || return 1

    if [ "$cli_name" = "gamectl-core" ]; then
        local core_bin="" raw_json=""
        core_bin="$(resolve_gamectl_core_bin 2>/dev/null || true)"
        [ -n "$core_bin" ] && [ -x "$core_bin" ] || return 1
        raw_json=$("$core_bin" gog list --json 2>/dev/null) || return 1
        printf '%s' "$raw_json" | jq -r '.[]?.id // empty | tostring' 2>/dev/null
        return $?
    fi

    declare -F gog_list_owned >/dev/null 2>&1 || return 1
    local rows="" _st gid _rest
    rows=$(gog_list_owned 2>/dev/null) || return 1
    while IFS=$'\t' read -r _st gid _rest; do
        [ -n "$gid" ] && printf '%s\n' "$gid"
    done <<< "$rows"
    return 0
}

gog_free_games_detailed() {
    local as_json=0 refresh=0 include_demos=0 include_mods=0 no_auth=0 unclaimed_only=0 arg
    for arg in "$@"; do
        case "$arg" in
            --status) ;;
            --json) as_json=1 ;;
            --refresh|-r) refresh=1 ;;
            --include-demos) include_demos=1 ;;
            --include-mods) include_mods=1 ;;
            --no-auth) no_auth=1 ;;
            --unclaimed-only) unclaimed_only=1 ;;
            --help|-h)
                echo "Usage: gamectl gog free --status [--json] [--refresh] [--include-demos] [--include-mods] [--no-auth] [--unclaimed-only]"
                return 0 ;;
            *) echo "[ERROR] Unknown option '$arg' for gog free" >&2; return 1 ;;
        esac
    done

    local -a base_opts=()
    [ "$refresh" -eq 1 ] && base_opts+=("--refresh")
    [ "$include_demos" -eq 1 ] && base_opts+=("--include-demos")
    [ "$include_mods" -eq 1 ] && base_opts+=("--include-mods")

    local base_rows=""
    base_rows=$(gog_free_games "${base_opts[@]}") || return $?
    if [ -z "$base_rows" ]; then
        [ "$as_json" -eq 1 ] && printf '[]\n'
        return 0
    fi

    local auth_known=0
    declare -A owned_map=()
    if [ "$no_auth" -eq 0 ]; then
        local owned_ids="" oid=""
        if owned_ids=$(_gog_fetch_owned_ids 2>/dev/null); then
            auth_known=1
            while IFS= read -r oid; do
                [ -n "$oid" ] && owned_map["$oid"]=1
            done <<< "$owned_ids"
        fi
    fi

    local out_rows="" gstate gid gtitle gplats gurl owned_status
    while IFS=$'\t' read -r gstate gid gtitle gplats gurl; do
        [ -n "$gid" ] || continue
        if [ "$auth_known" -eq 0 ]; then
            owned_status="UNKNOWN"
        elif [ -n "${owned_map[$gid]:-}" ]; then
            owned_status="OWNED"
        else
            owned_status="UNCLAIMED"
        fi
        [ "$unclaimed_only" -eq 1 ] && [ "$owned_status" = "OWNED" ] && continue
        declare -F validate_tui_fields >/dev/null 2>&1 && { validate_tui_fields "$gstate" "$owned_status" "$gid" "$gtitle" "$gplats" "$gurl" || return 1; }
        out_rows+="${gstate}"$'\t'"${owned_status}"$'\t'"${gid}"$'\t'"${gtitle}"$'\t'"${gplats}"$'\t'"${gurl}"$'\n'
    done <<< "$base_rows"

    if [ "$as_json" -eq 1 ]; then
        if [ -z "$out_rows" ]; then
            printf '[]\n'
            return 0
        fi
        printf '%s' "$out_rows" | jq -Rsc '
            split("\n") | map(select(length > 0) | split("\t") | {
                state: .[0],
                owned_status: .[1],
                id: .[2],
                title: .[3],
                platforms: .[4],
                url: .[5]
            })'
        return 0
    fi

    [ -n "$out_rows" ] || { echo "[INFO] No matching unclaimed GOG free titles found." >&2; return 0; }
    printf '%s' "$out_rows"
}

_gog_resolve_claimer_cmd() {
    if [ -n "${GAMECTL_GOG_CLAIMER_CMD:-}" ]; then
        printf '%s\n' "$GAMECTL_GOG_CLAIMER_CMD"
        return 0
    fi
    if declare -F get_config_value >/dev/null 2>&1; then
        local cfg=""
        cfg="$(get_config_value "gog_claimer_cmd" "" 2>/dev/null || true)"
        if [ -n "$cfg" ]; then
            printf '%s\n' "$cfg"
            return 0
        fi
    fi
    return 0
}

gog_claim_free_games() {
    local dry_run=0 print_url=0 refresh=0 no_browser=0 no_auth=0 all_free=0 open_all=0 limit=5 runner="auto"
    while [ $# -gt 0 ]; do
        case "$1" in
            --dry-run|-n) dry_run=1; shift ;;
            --print-url) print_url=1; shift ;;
            --refresh|-r) refresh=1; shift ;;
            --no-browser) no_browser=1; shift ;;
            --no-auth) no_auth=1; shift ;;
            --all-free) all_free=1; shift ;;
            --open-all) open_all=1; shift ;;
            --limit)
                [ -n "${2:-}" ] && [[ "${2:-}" =~ ^[1-9][0-9]*$ ]] || { echo "[ERROR] --limit requires a positive integer." >&2; return 1; }
                limit="$2"; shift 2 ;;
            --limit=*)
                limit="${1#*=}"
                [[ "$limit" =~ ^[1-9][0-9]*$ ]] || { echo "[ERROR] --limit requires a positive integer." >&2; return 1; }
                shift ;;
            --runner)
                [ -n "${2:-}" ] || { echo "[ERROR] --runner requires auto, browser, or external." >&2; return 1; }
                runner="$2"; shift 2 ;;
            --runner=*) runner="${1#*=}"; shift ;;
            --help|-h)
                echo "Usage: gamectl gog claim [--dry-run] [--print-url] [--refresh] [--no-browser] [--no-auth] [--all-free] [--open-all] [--limit <N>] [--runner <auto|browser|external>]"
                return 0 ;;
            *) echo "[ERROR] Unknown option '$1' for gog claim" >&2; return 1 ;;
        esac
    done

    case "$runner" in
        auto|browser|external) ;;
        *) echo "[ERROR] Invalid --runner '$runner' (expected: auto, browser, external)" >&2; return 1 ;;
    esac

    local -a fetch_opts=()
    [ "$refresh" -eq 1 ] && fetch_opts+=("--refresh")
    [ "$no_auth" -eq 1 ] && fetch_opts+=("--no-auth")

    local rows=""
    rows=$(gog_free_games_detailed "${fetch_opts[@]}") || return $?

    local titles_csv="" first_url="" gstate owned gid gtitle _plats gurl
    local unclaimed_cnt=0 giveaway_cnt=0
    local -a unclaimed_urls=()
    local -A seen_urls=()
    while IFS=$'\t' read -r gstate owned gid gtitle _plats gurl; do
        [ -n "$gid" ] || continue
        [ "$owned" != "OWNED" ] || continue
        if [ "$all_free" -eq 0 ] && [ "$gstate" != "GIVEAWAY" ]; then
            continue
        fi
        [ "$gstate" = "GIVEAWAY" ] && giveaway_cnt=$((giveaway_cnt + 1))
        [ -z "$first_url" ] && first_url="$gurl"
        if [[ "$gurl" == https://www.gog.com/* ]] && [ -z "${seen_urls[$gurl]:-}" ]; then
            seen_urls["$gurl"]=1
            unclaimed_urls+=("$gurl")
        fi
        titles_csv+="${titles_csv:+, }$gtitle"
        unclaimed_cnt=$((unclaimed_cnt + 1))
    done <<< "$rows"

    if [ "$unclaimed_cnt" -eq 0 ]; then
        if [ "$all_free" -eq 0 ]; then
            echo "[INFO] No active unclaimed GOG giveaways right now (pass --all-free to include permanent free standalone games)."
        else
            echo "[INFO] All free GOG standalone games in catalog are already owned."
        fi
        return 0
    fi

    local claim_url="$first_url"
    if [ "$giveaway_cnt" -gt 1 ]; then
        claim_url="https://www.gog.com/#giveaway"
    fi
    if [[ "$claim_url" != https://www.gog.com/* ]]; then
        echo "[ERROR] Refusing unsafe GOG claim URL: $claim_url" >&2
        return 1
    fi

    if [ "$print_url" -eq 1 ]; then
        if [ "$open_all" -eq 1 ] && [ "${#unclaimed_urls[@]}" -gt 0 ]; then
            local p_idx=0 p_u
            for p_u in "${unclaimed_urls[@]}"; do
                [ "$p_idx" -lt "$limit" ] || break
                printf '%s\n' "$p_u"
                p_idx=$((p_idx + 1))
            done
        else
            printf '%s\n' "$claim_url"
        fi
        return 0
    fi

    local claimer_cmd="" mode="browser"
    claimer_cmd="$(_gog_resolve_claimer_cmd)"
    if [ "$runner" = "external" ]; then
        if [ -z "$claimer_cmd" ]; then
            echo "[ERROR] External GOG autoclaim runner not configured (set GAMECTL_GOG_CLAIMER_CMD or 'gamectl config set gog_claimer_cmd <cmd>')." >&2
            return 1
        fi
        mode="external"
    elif [ "$runner" = "auto" ] && [ -n "$claimer_cmd" ]; then
        mode="external"
    fi

    if [ "$dry_run" -eq 1 ]; then
        echo "[DRY-RUN] mode=$mode unclaimed=$unclaimed_cnt titles=$titles_csv"
        echo "[DRY-RUN] claim_url=$claim_url"
        [ "$open_all" -eq 1 ] && echo "[DRY-RUN] open_all=1 limit=$limit"
        [ "$mode" = "external" ] && echo "[DRY-RUN] external_cmd=$claimer_cmd"
        return 0
    fi

    if [ "$mode" = "external" ]; then
        local rc=0
        (
            export GAMECTL_GOG_CLAIM_URL="$claim_url"
            export GAMECTL_GOG_UNCLAIMED_COUNT="$unclaimed_cnt"
            export GAMECTL_GOG_UNCLAIMED_TITLES="$titles_csv"
            bash -c "$claimer_cmd"
        ) || rc=$?
        if [ "$rc" -ne 0 ]; then
            echo "[WARN] External GOG autoclaim runner exited with code $rc. Fallback claim URL: $claim_url" >&2
            return "$rc"
        fi
        return 0
    fi

    if [ "$open_all" -eq 1 ] && [ "${#unclaimed_urls[@]}" -gt 0 ]; then
        local -a batch=()
        local b_idx=0 b_u
        for b_u in "${unclaimed_urls[@]}"; do
            [ "$b_idx" -lt "$limit" ] || break
            batch+=("$b_u")
            b_idx=$((b_idx + 1))
        done
        echo "[INFO] Unclaimed GOG freebies ($unclaimed_cnt): $titles_csv"
        local opened_browser=0
        [ "$no_browser" -eq 0 ] && command -v xdg-open >/dev/null 2>&1 && [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ] && opened_browser=1
        for b_u in "${batch[@]}"; do
            echo "[INFO] Official GOG claim URL: $b_u"
            [ "$opened_browser" -eq 1 ] && xdg-open "$b_u" >/dev/null 2>&1 &
        done
        [ "$unclaimed_cnt" -gt "$limit" ] && echo "[INFO] Opened ${#batch[@]} of $unclaimed_cnt URL(s) (--limit $limit)."
        if [ "$opened_browser" -eq 1 ]; then
            echo "[VERIFIED] Opened ${#batch[@]} official GOG claim page(s) in your browser."
        else
            echo "[INFO] Open the URL(s) above in your browser to claim."
        fi
        return 0
    fi

    echo "[INFO] Unclaimed GOG freebies ($unclaimed_cnt): $titles_csv"
    echo "[INFO] Official GOG claim URL: $claim_url"
    if [ "$no_browser" -eq 0 ] && command -v xdg-open >/dev/null 2>&1 && [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; then
        xdg-open "$claim_url" >/dev/null 2>&1 &
        echo "[VERIFIED] Opened official GOG claim page in your browser."
    else
        echo "[INFO] Open the URL above in your browser to claim."
    fi
}

_gog_send_webhook() {
    local webhook_url="$1" summary_text="$2" claim_url="$3" titles_csv="$4"
    if declare -F _epic_send_webhook >/dev/null 2>&1; then
        _epic_send_webhook "$webhook_url" "$summary_text" "$claim_url" "$titles_csv"
        return $?
    fi
    [[ "$webhook_url" == https://* ]] || { echo "[ERROR] Webhook URL must use https://" >&2; return 1; }
    command -v jq >/dev/null 2>&1 && command -v curl >/dev/null 2>&1 || {
        echo "[ERROR] Webhook delivery requires curl and jq." >&2
        return 1
    }
    local payload=""
    payload=$(jq -n --arg text "$summary_text" --arg url "$claim_url" --arg titles "$titles_csv" \
        '{text: $text, url: $url, titles: $titles}')
    curl -fsS --connect-timeout 8 --max-time 15 -H "Content-Type: application/json" -d "$payload" "$webhook_url" >/dev/null
}

gog_watch_free_games() {
    local do_notify=1 use_webhook=0 do_autoclaim=0 dry_run=0 refresh=0 reset_state=0
    while [ $# -gt 0 ]; do
        case "$1" in
            --notify) do_notify=1; shift ;;
            --no-notify) do_notify=0; shift ;;
            --webhook) use_webhook=1; shift ;;
            --autoclaim) do_autoclaim=1; shift ;;
            --dry-run|-n) dry_run=1; shift ;;
            --refresh|-r) refresh=1; shift ;;
            --reset-state) reset_state=1; shift ;;
            --help|-h)
                echo "Usage: gamectl gog watch [--notify|--no-notify] [--webhook] [--autoclaim] [--dry-run] [--refresh] [--reset-state]"
                return 0 ;;
            *) echo "[ERROR] Unknown option '$1' for gog watch" >&2; return 1 ;;
        esac
    done

    local state_file="${GAMECTL_GOG_WATCH_STATE:-${XDG_STATE_HOME:-$HOME/.local/state}/gamectl/gog_watch_seen.txt}"
    [ "$reset_state" -eq 1 ] && [ "$dry_run" -eq 0 ] && rm -f "$state_file" 2>/dev/null || true

    local -a fetch_opts=("--unclaimed-only")
    [ "$refresh" -eq 1 ] && fetch_opts+=("--refresh")
    local rows=""
    rows=$(gog_free_games_detailed "${fetch_opts[@]}" 2>/dev/null || true)

    local titles_csv="" first_url="" key="" new_cnt=0
    local -a new_keys=()
    local gstate owned gid gtitle _plats gurl
    while IFS=$'\t' read -r gstate owned gid gtitle _plats gurl; do
        [ "$gstate" = "GIVEAWAY" ] && [ "$owned" != "OWNED" ] && [ -n "$gid" ] || continue
        key="gog:${gid}"
        if [ "$reset_state" -eq 0 ] && [ -f "$state_file" ] && grep -Fxq "$key" "$state_file" 2>/dev/null; then
            continue
        fi
        new_keys+=("$key")
        [ -z "$first_url" ] && first_url="$gurl"
        titles_csv+="${titles_csv:+, }$gtitle"
        new_cnt=$((new_cnt + 1))
    done <<< "$rows"

    if [ "$new_cnt" -eq 0 ]; then
        echo "[INFO] No new unclaimed GOG giveaways."
        return 0
    fi

    local claim_url="${first_url:-https://www.gog.com/#giveaway}"
    [ "$new_cnt" -gt 1 ] && claim_url="https://www.gog.com/#giveaway"
    local summary="GOG Giveaways Unclaimed ($new_cnt): $titles_csv"
    echo "$summary"
    echo "Claim: $claim_url"

    if [ "$do_notify" -eq 1 ]; then
        if [ "$dry_run" -eq 1 ]; then
            echo "[DRY-RUN] notify-send: $summary"
        elif command -v notify-send >/dev/null 2>&1 && [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; then
            notify-send "GOG Giveaway" "${titles_csv}"$'\n'"${claim_url}" 2>/dev/null || true
        fi
    fi

    local webhook_url="${GAMECTL_GOG_WEBHOOK_URL:-}"
    [ -z "$webhook_url" ] && declare -F get_config_value >/dev/null 2>&1 && \
        webhook_url="$(get_config_value "gog_webhook_url" "" 2>/dev/null || true)"
    [ -z "$webhook_url" ] && webhook_url="${GAMECTL_EPIC_WEBHOOK_URL:-}"
    [ -z "$webhook_url" ] && declare -F get_config_value >/dev/null 2>&1 && \
        webhook_url="$(get_config_value "epic_webhook_url" "" 2>/dev/null || true)"

    if [ "$use_webhook" -eq 1 ] || [ -n "$webhook_url" ]; then
        if [ -z "$webhook_url" ]; then
            echo "[WARN] --webhook requested but gog_webhook_url is not configured." >&2
        elif [ "$dry_run" -eq 1 ]; then
            [[ "$webhook_url" == https://* ]] || { echo "[ERROR] Webhook URL must use https://" >&2; return 1; }
            local wh_host="${webhook_url#https://}"
            echo "[DRY-RUN] webhook -> ${wh_host%%/*}"
        else
            _gog_send_webhook "$webhook_url" "$summary" "$claim_url" "$titles_csv" || return $?
        fi
    fi

    if [ "$do_autoclaim" -eq 1 ]; then
        local claimer_cmd=""
        claimer_cmd="$(_gog_resolve_claimer_cmd)"
        if [ -z "$claimer_cmd" ]; then
            echo "[WARN] --autoclaim skipped: gog_claimer_cmd is not configured (use direct claim URL)." >&2
        else
            local -a claim_opts=("--runner" "external")
            [ "$dry_run" -eq 1 ] && claim_opts+=("--dry-run")
            gog_claim_free_games "${claim_opts[@]}" || return $?
        fi
    fi

    if [ "$dry_run" -eq 0 ]; then
        local state_dir tmp_state
        state_dir="$(dirname "$state_file")"
        mkdir -p "$state_dir" || return 1
        tmp_state=$(mktemp "${state_file}.tmp.XXXXXX") || return 1
        {
            [ "$reset_state" -eq 0 ] && [ -f "$state_file" ] && cat "$state_file"
            printf '%s\n' "${new_keys[@]}"
        } | tail -n 100 > "$tmp_state" && mv -fT -- "$tmp_state" "$state_file" || {
            rm -f -- "$tmp_state" 2>/dev/null || true
            return 1
        }
    fi
}

gog_schedule_manage() {
    local subcmd="${1:-status}"
    [ $# -gt 0 ] && shift
    local on_calendar="daily" with_autoclaim=0 with_webhook=0 dry_run=0
    while [ $# -gt 0 ]; do
        case "$1" in
            --on-calendar)
                [ -n "${2:-}" ] || { echo "[ERROR] --on-calendar requires a schedule spec." >&2; return 1; }
                on_calendar="$2"; shift 2 ;;
            --on-calendar=*) on_calendar="${1#*=}"; shift ;;
            --autoclaim) with_autoclaim=1; shift ;;
            --webhook) with_webhook=1; shift ;;
            --dry-run|-n) dry_run=1; shift ;;
            --help|-h)
                echo "Usage: gamectl gog schedule <install|remove|status> [--on-calendar <spec>] [--autoclaim] [--webhook] [--dry-run]"
                return 0 ;;
            *) echo "[ERROR] Unknown option '$1' for gog schedule" >&2; return 1 ;;
        esac
    done

    if [[ "$on_calendar" == *$'\n'* ]] || [[ "$on_calendar" == *$'\r'* ]]; then
        echo "[ERROR] Invalid OnCalendar specification." >&2
        return 1
    fi

    local unit_dir="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
    local svc_file="$unit_dir/gamectl-gog-watch.service"
    local tmr_file="$unit_dir/gamectl-gog-watch.timer"

    case "$subcmd" in
        install)
            local bin_path=""
            if [ -n "${SELF_BIN:-}" ] && [ -x "${SELF_BIN:-}" ]; then
                bin_path="$SELF_BIN"
            elif command -v gamectl >/dev/null 2>&1; then
                bin_path="$(command -v gamectl)"
            else
                bin_path="$HOME/.local/bin/gamectl"
            fi
            local exec_cmd="$bin_path gog watch --notify"
            [ "$with_webhook" -eq 1 ] && exec_cmd+=" --webhook"
            [ "$with_autoclaim" -eq 1 ] && exec_cmd+=" --autoclaim"

            local svc_body tmr_body
            svc_body=$(printf '[Unit]\nDescription=gamectl GOG Giveaways Watchdog\nAfter=network-online.target\n\n[Service]\nType=oneshot\nExecStart=%s\n' "$exec_cmd")
            tmr_body=$(printf '[Unit]\nDescription=Daily GOG Giveaways Check\n\n[Timer]\nOnCalendar=%s\nRandomizedDelaySec=30m\nPersistent=true\n\n[Install]\nWantedBy=timers.target\n' "$on_calendar")

            if [ "$dry_run" -eq 1 ]; then
                echo "[DRY-RUN] Service: $svc_file"
                printf '%s\n' "$svc_body"
                echo "[DRY-RUN] Timer: $tmr_file"
                printf '%s\n' "$tmr_body"
                return 0
            fi

            mkdir -p "$unit_dir" || return 1
            local tmp_s tmp_t
            tmp_s=$(mktemp "${svc_file}.tmp.XXXXXX") || return 1
            tmp_t=$(mktemp "${tmr_file}.tmp.XXXXXX") || { rm -f "$tmp_s"; return 1; }
            printf '%s\n' "$svc_body" > "$tmp_s" && mv -fT -- "$tmp_s" "$svc_file" || { rm -f "$tmp_s" "$tmp_t"; return 1; }
            printf '%s\n' "$tmr_body" > "$tmp_t" && mv -fT -- "$tmp_t" "$tmr_file" || { rm -f "$tmp_t"; return 1; }

            if [ "${GAMECTL_SKIP_SYSTEMCTL:-0}" != "1" ] && command -v systemctl >/dev/null 2>&1; then
                systemctl --user daemon-reload && systemctl --user enable --now gamectl-gog-watch.timer
            fi
            echo "[VERIFIED] Installed GOG watch timer ($on_calendar)."
            ;;
        remove)
            if [ "$dry_run" -eq 1 ]; then
                echo "[DRY-RUN] Would remove $svc_file and $tmr_file"
                return 0
            fi
            if [ "${GAMECTL_SKIP_SYSTEMCTL:-0}" != "1" ] && command -v systemctl >/dev/null 2>&1; then
                systemctl --user disable --now gamectl-gog-watch.timer 2>/dev/null || true
            fi
            rm -f -- "$tmr_file" "$svc_file"
            if [ "${GAMECTL_SKIP_SYSTEMCTL:-0}" != "1" ] && command -v systemctl >/dev/null 2>&1; then
                systemctl --user daemon-reload 2>/dev/null || true
            fi
            echo "[VERIFIED] Removed GOG watch timer."
            ;;
        status)
            if [ ! -f "$svc_file" ] || [ ! -f "$tmr_file" ]; then
                echo "gog_schedule=missing ($tmr_file)"
                return 0
            fi
            local cal_line exec_line active_state="static-files-only"
            cal_line=$(grep -E '^OnCalendar=' "$tmr_file" 2>/dev/null | head -n 1 | cut -d'=' -f2-)
            exec_line=$(grep -E '^ExecStart=' "$svc_file" 2>/dev/null | head -n 1 | cut -d'=' -f2-)
            if [ "${GAMECTL_SKIP_SYSTEMCTL:-0}" != "1" ] && command -v systemctl >/dev/null 2>&1; then
                active_state=$(systemctl --user is-enabled gamectl-gog-watch.timer 2>/dev/null || echo "inactive")
            fi
            printf 'gog_schedule=installed\n  timer      : %s\n  on_calendar: %s\n  exec_start : %s\n' \
                "$active_state" "$cal_line" "$exec_line"
            ;;
        *)
            echo "[ERROR] Unknown schedule action '$subcmd' (expected: install, remove, status)" >&2
            return 1 ;;
    esac
}
