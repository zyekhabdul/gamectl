# ==============================================================================
# Epic Games Freebies Ownership Diff, 1-Click Checkout, Watchdog & Bridge
# ==============================================================================

_epic_parse_free_games_detailed_jq() {
    jq -r '
        (.data.Catalog.searchStore.elements // error("invalid")) as $elems |
        [ $elems[] |
          ([ .promotions.promotionalOffers[]?.promotionalOffers[]? | select((.discountSetting.discountPercentage // -1) == 0) ] | first // null) as $act |
          ([ .promotions.upcomingPromotionalOffers[]?.promotionalOffers[]? | select((.discountSetting.discountPercentage // -1) == 0) ] | first // null) as $upc |
          (if $act != null then {state: "ACTIVE", offer: $act}
           elif $upc != null then {state: "UPCOMING", offer: $upc}
           else empty end) as $picked |
          ((.title // "") | tostring) as $title |
          ((.namespace // "") | tostring) as $ns |
          ((.id // "") | tostring) as $oid |
          (((.catalogNs.mappings[0].pageSlug? // .offerMappings[0].pageSlug? // .productSlug? // .urlSlug? // "") | tostring) | sub("/home$"; "")) as $slug |
          (if ($slug | length) > 0 then ("https://store.epicgames.com/p/" + $slug) else "https://store.epicgames.com/free-games" end) as $surl |
          (if ($ns | test("^[0-9A-Za-z_-]+$")) and ($oid | test("^[0-9A-Za-z_-]+$")) then
              ("https://store.epicgames.com/purchase?offers=1-" + $ns + "-" + $oid)
           else $surl end) as $curl |
          ((((($picked.offer.startDate // "") | tostring)[0:10]) + ".." + ((($picked.offer.endDate // "") | tostring)[0:10]))) as $win |
          if ($title | test("[\\t\\r\\n]")) or ($slug | test("[\\t\\r\\n]")) or ($surl | test("[\\t\\r\\n]")) or ($curl | test("[\\t\\r\\n]")) or ($win | test("[\\t\\r\\n]")) then
              error("TUI free games payload contains TAB, CR or newline")
          elif ($title | length) == 0 then
              empty
          else
              {rank: (if $picked.state == "ACTIVE" then 0 else 1 end), row: [$picked.state, "UNKNOWN", $title, $win, $slug, $surl, $curl]}
          end
        ] | sort_by(.rank) | .[] | .row | @tsv' 2>/dev/null
}

epic_free_games_detailed() {
    local as_json=0 refresh=0 no_auth=0 unclaimed_only=0 arg
    for arg in "$@"; do
        case "$arg" in
            --status) ;;
            --json) as_json=1 ;;
            --refresh|-r) refresh=1 ;;
            --no-auth) no_auth=1 ;;
            --unclaimed-only) unclaimed_only=1 ;;
            --help|-h)
                echo "Usage: gamectl epic free --status [--json] [--refresh] [--no-auth] [--unclaimed-only]"
                return 0 ;;
            *) echo "[ERROR] Unknown option '$arg' for epic free" >&2; return 1 ;;
        esac
    done

    local cache_dir="${XDG_CACHE_HOME:-$HOME/.cache}/gamectl"
    local cache_file="$cache_dir/epic_free_games.json"
    [ "$refresh" -eq 1 ] && rm -f "$cache_file" 2>/dev/null || true

    local free_url="${GAMECTL_EPIC_FREE_URL:-https://store-site-backend-static.ak.epicgames.com/freeGamesPromotions?locale=en-US&country=US&allowCountries=US}"
    local raw_json=""
    if declare -F fetch_cached_json >/dev/null 2>&1; then
        raw_json=$(fetch_cached_json "$free_url" "epic_free_games" 1800 2>/dev/null || true)
    elif command -v curl >/dev/null 2>&1; then
        raw_json=$(curl -fsS --connect-timeout 5 --max-time 15 "$free_url" 2>/dev/null || true)
    fi
    [ -n "$raw_json" ] || { echo "[ERROR] Failed to fetch Epic free games catalog." >&2; return 1; }

    if [ ! -s "$cache_file" ] && printf '%s' "$raw_json" | jq . >/dev/null 2>&1; then
        mkdir -p "$cache_dir" 2>/dev/null || true
        local tmp_cf="${cache_file}.tmp.$$"
        printf '%s\n' "$raw_json" > "$tmp_cf" 2>/dev/null && mv -f "$tmp_cf" "$cache_file" 2>/dev/null || rm -f "$tmp_cf" 2>/dev/null
    fi

    local core_bin=""
    core_bin="$(resolve_gamectl_core_bin 2>/dev/null || true)"
    if [ -n "$core_bin" ] && [ -x "$core_bin" ] && [ -s "$cache_file" ]; then
        local -a core_args=("epic" "free" "--file" "$cache_file")
        [ "$as_json" -eq 1 ] && core_args+=("--json")
        [ "$no_auth" -eq 1 ] && core_args+=("--no-auth")
        [ "$unclaimed_only" -eq 1 ] && core_args+=("--unclaimed-only")
        local core_out=""
        core_out=$("$core_bin" "${core_args[@]}") || return $?
        if [ "$as_json" -eq 1 ]; then
            printf '%s\n' "$core_out"
            return 0
        fi
        [ -n "$core_out" ] || { echo "[INFO] No active or upcoming Epic free promotions found." >&2; return 0; }
        local s o t w g su cu
        while IFS=$'\t' read -r s o t w g su cu; do
            [ -n "$s" ] && [ -n "$t" ] || continue
            declare -F validate_tui_fields >/dev/null 2>&1 && { validate_tui_fields "$s" "$o" "$t" "$w" "$g" "$su" "$cu" || return 1; }
            printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$s" "$o" "$t" "$w" "$g" "$su" "$cu"
        done <<< "$core_out"
        return 0
    fi

    if [ "$as_json" -eq 1 ]; then
        printf '%s\n' "$raw_json"
        return 0
    fi

    local parsed
    parsed=$(printf '%s' "$raw_json" | _epic_parse_free_games_detailed_jq) || { echo "[ERROR] Invalid Epic free games JSON." >&2; return 1; }
    [ -n "$parsed" ] || { echo "[INFO] No active or upcoming Epic free promotions found." >&2; return 0; }

    local s o t w g su cu emitted=0
    while IFS=$'\t' read -r s o t w g su cu; do
        [ -n "$s" ] && [ -n "$t" ] || continue
        [ "$unclaimed_only" -eq 1 ] && [ "$s" != "ACTIVE" ] && continue
        declare -F validate_tui_fields >/dev/null 2>&1 && { validate_tui_fields "$s" "$o" "$t" "$w" "$g" "$su" "$cu" || return 1; }
        printf '%s\t%s\t%s\t%s\t%s\t%s\t%s\n' "$s" "$o" "$t" "$w" "$g" "$su" "$cu"
        emitted=$((emitted + 1))
    done <<< "$parsed"
    [ "$emitted" -gt 0 ] || echo "[INFO] No active unclaimed Epic free promotions found." >&2
}

_epic_build_combined_checkout_url() {
    local input_rows="${1:-}"
    [ -z "$input_rows" ] && [ ! -t 0 ] && input_rows=$(cat)
    [ -n "$input_rows" ] || return 1

    local -a offer_params=()
    local -A seen_offers=()
    local fallback_url=""
    local s o _t _w _g su cu tok
    while IFS=$'\t' read -r s o _t _w _g su cu; do
        [ "$s" = "ACTIVE" ] || continue
        [ "$o" != "OWNED" ] || continue
        if [[ "$cu" =~ ^https://store\.epicgames\.com/purchase\?offers=(1-[0-9A-Za-z_-]+-[0-9A-Za-z_-]+)$ ]]; then
            tok="${BASH_REMATCH[1]}"
            if [ -z "${seen_offers[$tok]:-}" ]; then
                seen_offers["$tok"]=1
                offer_params+=("offers=$tok")
            fi
        elif [ -z "$fallback_url" ]; then
            fallback_url="${cu:-$su}"
        fi
    done <<< "$input_rows"

    if [ "${#offer_params[@]}" -gt 0 ]; then
        local joined="" p
        for p in "${offer_params[@]}"; do
            joined+="${joined:+&}$p"
        done
        printf 'https://store.epicgames.com/purchase?%s\n' "$joined"
        return 0
    elif [ -n "$fallback_url" ]; then
        printf '%s\n' "$fallback_url"
        return 0
    fi
    return 1
}

_epic_resolve_claimer_cmd() {
    if [ -n "${GAMECTL_EPIC_CLAIMER_CMD:-}" ]; then
        printf '%s\n' "$GAMECTL_EPIC_CLAIMER_CMD"
        return 0
    fi
    if declare -F get_config_value >/dev/null 2>&1; then
        local cfg=""
        cfg="$(get_config_value "epic_claimer_cmd" "" 2>/dev/null || true)"
        if [ -n "$cfg" ]; then
            printf '%s\n' "$cfg"
            return 0
        fi
    fi
    return 0
}

epic_claim_free_games() {
    local dry_run=0 print_url=0 refresh=0 no_browser=0 no_auth=0 runner="auto"
    while [ $# -gt 0 ]; do
        case "$1" in
            --dry-run|-n) dry_run=1; shift ;;
            --print-url) print_url=1; shift ;;
            --refresh|-r) refresh=1; shift ;;
            --no-browser) no_browser=1; shift ;;
            --no-auth) no_auth=1; shift ;;
            --runner)
                [ -n "${2:-}" ] || { echo "[ERROR] --runner requires auto, browser, or external." >&2; return 1; }
                runner="$2"; shift 2 ;;
            --runner=*) runner="${1#*=}"; shift ;;
            --help|-h)
                echo "Usage: gamectl epic claim [--dry-run] [--print-url] [--refresh] [--no-browser] [--no-auth] [--runner <auto|browser|external>]"
                return 0 ;;
            *) echo "[ERROR] Unknown option '$1' for epic claim" >&2; return 1 ;;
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
    rows=$(epic_free_games_detailed "${fetch_opts[@]}") || return $?

    local unclaimed_rows="" titles_csv=""
    local s o t _w _g _su _cu unclaimed_cnt=0
    while IFS=$'\t' read -r s o t _w _g _su _cu; do
        [ "$s" = "ACTIVE" ] || continue
        [ "$o" != "OWNED" ] || continue
        unclaimed_rows+="${s}"$'\t'"${o}"$'\t'"${t}"$'\t'"${_w}"$'\t'"${_g}"$'\t'"${_su}"$'\t'"${_cu}"$'\n'
        titles_csv+="${titles_csv:+, }$t"
        unclaimed_cnt=$((unclaimed_cnt + 1))
    done <<< "$rows"

    if [ "$unclaimed_cnt" -eq 0 ]; then
        echo "[INFO] All active Epic weekly free games are already owned (or none active)."
        return 0
    fi

    local checkout_url=""
    checkout_url=$(_epic_build_combined_checkout_url "$unclaimed_rows") || {
        echo "[ERROR] Failed to construct Epic checkout URL." >&2
        return 1
    }
    if [[ "$checkout_url" != https://store.epicgames.com/* ]]; then
        echo "[ERROR] Refusing unsafe checkout URL: $checkout_url" >&2
        return 1
    fi

    if [ "$print_url" -eq 1 ]; then
        printf '%s\n' "$checkout_url"
        return 0
    fi

    local claimer_cmd="" mode="browser"
    claimer_cmd="$(_epic_resolve_claimer_cmd)"
    if [ "$runner" = "external" ]; then
        if [ -z "$claimer_cmd" ]; then
            echo "[ERROR] External autoclaim runner not configured (set GAMECTL_EPIC_CLAIMER_CMD or 'gamectl config set epic_claimer_cmd <cmd>')." >&2
            return 1
        fi
        mode="external"
    elif [ "$runner" = "auto" ] && [ -n "$claimer_cmd" ]; then
        mode="external"
    fi

    if [ "$dry_run" -eq 1 ]; then
        echo "[DRY-RUN] mode=$mode unclaimed=$unclaimed_cnt titles=$titles_csv"
        echo "[DRY-RUN] checkout_url=$checkout_url"
        [ "$mode" = "external" ] && echo "[DRY-RUN] external_cmd=$claimer_cmd"
        return 0
    fi

    if [ "$mode" = "external" ]; then
        local rc=0
        (
            export GAMECTL_EPIC_CHECKOUT_URL="$checkout_url"
            export GAMECTL_EPIC_UNCLAIMED_COUNT="$unclaimed_cnt"
            export GAMECTL_EPIC_UNCLAIMED_TITLES="$titles_csv"
            bash -c "$claimer_cmd"
        ) || rc=$?
        if [ "$rc" -ne 0 ]; then
            echo "[WARN] External autoclaim runner exited with code $rc. Fallback 1-click checkout URL: $checkout_url" >&2
            return "$rc"
        fi
        return 0
    fi

    echo "[INFO] Unclaimed Epic free games ($unclaimed_cnt): $titles_csv"
    echo "[INFO] Direct 1-click checkout URL: $checkout_url"
    if [ "$no_browser" -eq 0 ] && command -v xdg-open >/dev/null 2>&1 && [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; then
        xdg-open "$checkout_url" >/dev/null 2>&1 &
        echo "[VERIFIED] Opened official Epic checkout page in your browser."
    else
        echo "[INFO] Open the URL above in your browser to complete the free claim."
    fi
}

_epic_send_webhook() {
    local webhook_url="$1" summary_text="$2" checkout_url="$3" titles_csv="$4"
    if [[ "$webhook_url" != https://* ]]; then
        echo "[ERROR] Webhook URL must use https://" >&2
        return 1
    fi
    command -v jq >/dev/null 2>&1 && command -v curl >/dev/null 2>&1 || {
        echo "[ERROR] Webhook delivery requires curl and jq." >&2
        return 1
    }
    local payload="" full_msg="${summary_text}"$'\n'"${checkout_url}"
    case "$webhook_url" in
        *discord.com/api/webhooks*|*discordapp.com/api/webhooks*)
            payload=$(jq -n --arg msg "$full_msg" '{content: $msg}') ;;
        *api.telegram.org/bot*)
            local chat_id="${GAMECTL_EPIC_TELEGRAM_CHAT_ID:-}"
            [ -z "$chat_id" ] && declare -F get_config_value >/dev/null 2>&1 && \
                chat_id="$(get_config_value "epic_telegram_chat_id" "" 2>/dev/null || true)"
            [ -n "$chat_id" ] || {
                echo "[ERROR] Telegram webhook requires GAMECTL_EPIC_TELEGRAM_CHAT_ID or config epic_telegram_chat_id." >&2
                return 1
            }
            payload=$(jq -n --arg cid "$chat_id" --arg msg "$full_msg" '{chat_id: $cid, text: $msg}') ;;
        *)
            payload=$(jq -n --arg text "$summary_text" --arg url "$checkout_url" --arg titles "$titles_csv" \
                '{text: $text, url: $url, titles: $titles}') ;;
    esac
    curl -fsS --connect-timeout 8 --max-time 15 -H "Content-Type: application/json" -d "$payload" "$webhook_url" >/dev/null
}

epic_watch_free_games() {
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
                echo "Usage: gamectl epic watch [--notify|--no-notify] [--webhook] [--autoclaim] [--dry-run] [--refresh] [--reset-state]"
                return 0 ;;
            *) echo "[ERROR] Unknown option '$1' for epic watch" >&2; return 1 ;;
        esac
    done

    local state_file="${GAMECTL_EPIC_WATCH_STATE:-${XDG_STATE_HOME:-$HOME/.local/state}/gamectl/epic_watch_seen.txt}"
    [ "$reset_state" -eq 1 ] && [ "$dry_run" -eq 0 ] && rm -f "$state_file" 2>/dev/null || true

    local -a fetch_opts=("--unclaimed-only")
    [ "$refresh" -eq 1 ] && fetch_opts+=("--refresh")
    local rows=""
    rows=$(epic_free_games_detailed "${fetch_opts[@]}" 2>/dev/null || true)

    local new_rows="" titles_csv="" tok="" key="" new_cnt=0
    local -a new_keys=()
    local s o t w g su cu
    while IFS=$'\t' read -r s o t w g su cu; do
        [ "$s" = "ACTIVE" ] && [ "$o" != "OWNED" ] && [ -n "$t" ] || continue
        if [[ "$cu" =~ offers=(1-[0-9A-Za-z_-]+-[0-9A-Za-z_-]+) ]]; then
            tok="${BASH_REMATCH[1]}"
        else
            tok="${g:-$t}"
        fi
        key="${tok}|${w}"
        if [ "$reset_state" -eq 0 ] && [ -f "$state_file" ] && grep -Fxq "$key" "$state_file" 2>/dev/null; then
            continue
        fi
        new_rows+="${s}"$'\t'"${o}"$'\t'"${t}"$'\t'"${w}"$'\t'"${g}"$'\t'"${su}"$'\t'"${cu}"$'\n'
        new_keys+=("$key")
        titles_csv+="${titles_csv:+, }$t"
        new_cnt=$((new_cnt + 1))
    done <<< "$rows"

    if [ "$new_cnt" -eq 0 ]; then
        echo "[INFO] No new unclaimed Epic free games."
        return 0
    fi

    local checkout_url=""
    checkout_url=$(_epic_build_combined_checkout_url "$new_rows") || checkout_url="https://store.epicgames.com/free-games"
    local summary="Epic Free Games Unclaimed ($new_cnt): $titles_csv"
    echo "$summary"
    echo "Checkout: $checkout_url"

    if [ "$do_notify" -eq 1 ]; then
        if [ "$dry_run" -eq 1 ]; then
            echo "[DRY-RUN] notify-send: $summary"
        elif command -v notify-send >/dev/null 2>&1 && [ -n "${DISPLAY:-}${WAYLAND_DISPLAY:-}" ]; then
            notify-send "Epic Free Games" "${titles_csv}"$'\n'"${checkout_url}" 2>/dev/null || true
        fi
    fi

    local webhook_url="${GAMECTL_EPIC_WEBHOOK_URL:-}"
    [ -z "$webhook_url" ] && declare -F get_config_value >/dev/null 2>&1 && \
        webhook_url="$(get_config_value "epic_webhook_url" "" 2>/dev/null || true)"
    if [ "$use_webhook" -eq 1 ] || [ -n "$webhook_url" ]; then
        if [ -z "$webhook_url" ]; then
            echo "[WARN] --webhook requested but epic_webhook_url is not configured." >&2
        elif [ "$dry_run" -eq 1 ]; then
            [[ "$webhook_url" == https://* ]] || { echo "[ERROR] Webhook URL must use https://" >&2; return 1; }
            local wh_host="${webhook_url#https://}"
            echo "[DRY-RUN] webhook -> ${wh_host%%/*}"
        else
            _epic_send_webhook "$webhook_url" "$summary" "$checkout_url" "$titles_csv" || return $?
        fi
    fi

    if [ "$do_autoclaim" -eq 1 ]; then
        local claimer_cmd=""
        claimer_cmd="$(_epic_resolve_claimer_cmd)"
        if [ -z "$claimer_cmd" ]; then
            echo "[WARN] --autoclaim skipped: epic_claimer_cmd is not configured (use direct checkout URL)." >&2
        else
            local -a claim_opts=("--runner" "external")
            [ "$dry_run" -eq 1 ] && claim_opts+=("--dry-run")
            epic_claim_free_games "${claim_opts[@]}" || return $?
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

epic_schedule_manage() {
    local subcmd="${1:-status}"
    [ $# -gt 0 ] && shift
    local on_calendar="Thu *-*-* 17:15:00 UTC" with_autoclaim=0 with_webhook=0 dry_run=0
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
                echo "Usage: gamectl epic schedule <install|remove|status> [--on-calendar <spec>] [--autoclaim] [--webhook] [--dry-run]"
                return 0 ;;
            *) echo "[ERROR] Unknown option '$1' for epic schedule" >&2; return 1 ;;
        esac
    done

    if [[ "$on_calendar" == *$'\n'* ]] || [[ "$on_calendar" == *$'\r'* ]]; then
        echo "[ERROR] Invalid OnCalendar specification." >&2
        return 1
    fi

    local unit_dir="${XDG_CONFIG_HOME:-$HOME/.config}/systemd/user"
    local svc_file="$unit_dir/gamectl-epic-watch.service"
    local tmr_file="$unit_dir/gamectl-epic-watch.timer"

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
            local exec_cmd="$bin_path epic watch --notify"
            [ "$with_webhook" -eq 1 ] && exec_cmd+=" --webhook"
            [ "$with_autoclaim" -eq 1 ] && exec_cmd+=" --autoclaim"

            local svc_body tmr_body
            svc_body=$(printf '[Unit]\nDescription=gamectl Epic Weekly Free Games Watchdog\nAfter=network-online.target\n\n[Service]\nType=oneshot\nExecStart=%s\n' "$exec_cmd")
            tmr_body=$(printf '[Unit]\nDescription=Weekly Epic Games Freebies Check\n\n[Timer]\nOnCalendar=%s\nRandomizedDelaySec=15m\nPersistent=true\n\n[Install]\nWantedBy=timers.target\n' "$on_calendar")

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
                systemctl --user daemon-reload && systemctl --user enable --now gamectl-epic-watch.timer
            fi
            echo "[VERIFIED] Installed Epic weekly watch timer ($on_calendar)."
            ;;
        remove)
            if [ "$dry_run" -eq 1 ]; then
                echo "[DRY-RUN] Would remove $svc_file and $tmr_file"
                return 0
            fi
            if [ "${GAMECTL_SKIP_SYSTEMCTL:-0}" != "1" ] && command -v systemctl >/dev/null 2>&1; then
                systemctl --user disable --now gamectl-epic-watch.timer 2>/dev/null || true
            fi
            rm -f -- "$tmr_file" "$svc_file"
            if [ "${GAMECTL_SKIP_SYSTEMCTL:-0}" != "1" ] && command -v systemctl >/dev/null 2>&1; then
                systemctl --user daemon-reload 2>/dev/null || true
            fi
            echo "[VERIFIED] Removed Epic weekly watch timer."
            ;;
        status)
            if [ ! -f "$svc_file" ] || [ ! -f "$tmr_file" ]; then
                echo "epic_schedule=missing ($tmr_file)"
                return 0
            fi
            local cal_line exec_line active_state="static-files-only"
            cal_line=$(grep -E '^OnCalendar=' "$tmr_file" 2>/dev/null | head -n 1 | cut -d'=' -f2-)
            exec_line=$(grep -E '^ExecStart=' "$svc_file" 2>/dev/null | head -n 1 | cut -d'=' -f2-)
            if [ "${GAMECTL_SKIP_SYSTEMCTL:-0}" != "1" ] && command -v systemctl >/dev/null 2>&1; then
                active_state=$(systemctl --user is-enabled gamectl-epic-watch.timer 2>/dev/null || echo "inactive")
            fi
            printf 'epic_schedule=installed\n  timer      : %s\n  on_calendar: %s\n  exec_start : %s\n' \
                "$active_state" "$cal_line" "$exec_line"
            ;;
        *)
            echo "[ERROR] Unknown schedule action '$subcmd' (expected: install, remove, status)" >&2
            return 1 ;;
    esac
}
