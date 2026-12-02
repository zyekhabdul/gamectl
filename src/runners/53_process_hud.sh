# ==============================================================================
# Running Process Controller HUD & Log Context Preview (Split from 50_launcher.sh)
# ==============================================================================

# Preview pane generator for Process HUD Log context (3 lines before and 3 lines after)
preview_process_log() {
    local lfile="$1"
    local lnum="${2:-1}"
    [ -f "$lfile" ] || return 0
    [[ "$lnum" =~ ^[0-9]+$ ]] || lnum=1

    local total_lines
    total_lines=$(wc -l < "$lfile" 2>/dev/null || echo 1)
    local start_line=$(( lnum > 3 ? lnum - 3 : 1 ))
    local end_line=$(( lnum + 3 < total_lines ? lnum + 3 : total_lines ))

    echo "${UI_BOX}╭─ PROCESS LOG CONTEXT (Lines $start_line..$end_line of $total_lines) ────────────────╮${UI_RST}"
    local cur=1
    while IFS= read -r line || [ -n "$line" ]; do
        if [ "$cur" -ge "$start_line" ] && [ "$cur" -le "$end_line" ]; then
            if [ "$cur" -eq "$lnum" ]; then
                printf "  ${UI_GREEN}-> [%3d]${UI_RST} ${UI_BOLD}${UI_CYAN}%s${UI_RST}\n" "$cur" "$line"
            else
                printf "     ${UI_DIM}[%3d] %s${UI_RST}\n" "$cur" "$line"
            fi
        fi
        cur=$((cur + 1))
        [ "$cur" -gt "$end_line" ] && break
    done < "$lfile"
    echo "${UI_BOX}╰─────────────────────────────────────────────────────────────────────╯${UI_RST}"
}

# Spawn background file watcher that pushes trigger(f12) to fzf --listen socket on log/state change
_hud_spawn_log_watcher() {
    local sock="$1" log_file="$2" game_pid="$3" info_file="$4" parent_pid="$5"
    _HUD_WATCHER_PID=""
    (
        local tries=0
        while [ ! -S "$sock" ] && [ "$tries" -lt 40 ]; do
            kill -0 "$parent_pid" 2>/dev/null || exit 0
            sleep 0.05
            tries=$((tries + 1))
        done
        [ -S "$sock" ] || exit 0

        local last_sig="" cur_sig="" l_stat="" p_alive="0" p_paused="0"
        l_stat=$(stat -c '%s:%Y' "$log_file" 2>/dev/null || echo "0:0")
        kill -0 "$game_pid" 2>/dev/null && p_alive="1"
        [ -f "${info_file%.info}.paused" ] && p_paused="1"
        last_sig="${l_stat}|${p_alive}|${p_paused}"

        while [ -S "$sock" ] && kill -0 "$parent_pid" 2>/dev/null; do
            sleep 0.3
            [ -S "$sock" ] || break
            l_stat=$(stat -c '%s:%Y' "$log_file" 2>/dev/null || echo "0:0")
            p_alive="0"; kill -0 "$game_pid" 2>/dev/null && p_alive="1"
            p_paused="0"; [ -f "${info_file%.info}.paused" ] && p_paused="1"
            cur_sig="${l_stat}|${p_alive}|${p_paused}"
            if [ "$cur_sig" != "$last_sig" ]; then
                last_sig="$cur_sig"
                curl -sS --max-time 1 --unix-socket "$sock" -X POST http://localhost/ -d 'trigger(f12)' >/dev/null 2>&1 || break
            fi
        done
    ) </dev/null >/dev/null 2>&1 &
    _HUD_WATCHER_PID="$!"
}

# Interactive Live HUD for running game process (Zero-Flicker FZF Modal)
game_controller_hud() {
    if [ ! -t 0 ] || [ ! -t 1 ]; then
        echo "[ERROR] Process HUD requires a terminal (TTY)." >&2
        return 1
    fi
    if ! command -v fzf >/dev/null 2>&1; then
        echo "[ERROR] fzf is required for Process HUD but was not found in PATH." >&2
        return 127
    fi

    local game_pid="$1"
    local title="$2"
    local log_file="$3"
    local gdir="$4"
    local gbin="$5"
    local info_file="$6"
    local run_type="$7"

    flush_tty_input

    while true; do
        local is_alive=0
        is_pid_running "$game_pid" && is_alive=1
        local s_unit="" is_sandboxed="0" target_pid="$game_pid" is_paused=0
        [ -f "$info_file" ] && s_unit=$(grep -E '^SCOPE_UNIT=' "$info_file" 2>/dev/null | cut -d'=' -f2- || true)
        [ -f "$info_file" ] && is_sandboxed=$(grep -E '^SANDBOXED=' "$info_file" 2>/dev/null | cut -d'=' -f2- || true)
        [ -z "$is_sandboxed" ] && is_sandboxed="0"
        if [ "$is_alive" -eq 1 ] && declare -F resolve_game_target_pid >/dev/null 2>&1; then
            target_pid=$(resolve_game_target_pid "$game_pid" "$s_unit" "$gbin")
            is_game_paused "$game_pid" "$s_unit" "$target_pid" && is_paused=1
        fi

        local status_badge="[TERMINATED / EXITED]"
        local status_color="\033[38;5;111m"
        if [ "$is_alive" -eq 1 ] && [ "$is_paused" -eq 1 ]; then
            status_badge="[PAUSED]"
            status_color="\033[38;5;214m"
        elif [ "$is_alive" -eq 1 ]; then
            status_badge="[RUNNING]"
            status_color="\033[38;5;120m"
        fi

        local pause_label="Pause Game (SIGSTOP/Freeze)"
        local pause_desc="Send SIGSTOP / cgroup freeze to target PID $target_pid"
        if [ "$is_paused" -eq 1 ]; then
            pause_label="Resume Game (SIGCONT/Thaw)"
            pause_desc="Send SIGCONT / cgroup thaw to target PID $target_pid"
        fi

        local hud_palette
        if [ "$is_alive" -eq 1 ]; then
            hud_palette=$(cat <<EOF
1	Return to Game Library	Keep process $game_pid active in background
2	Return to Master Dashboard	Keep process $game_pid active in background
3	Live Game Log Stream	View recent process output & runtime traces
4	Stop Game (SIGTERM)	Send graceful shutdown signal to process
5	Force Kill Game (SIGKILL)	Emergency teardown & terminate wineserver
6	$pause_label	$pause_desc
7	Launch Trainer (.trainers/ / In-Prefix)	Run verified trainer inside game prefix (snapshot + AC guarded)
8	Attach External Tool (scanmem / PINCE / ceserver)	Attach optional memory tool to target PID $target_pid
EOF
)
        else
            hud_palette=$(cat <<EOF
1	Return to Game Library	Game process has exited
2	Return to Master Dashboard	Game process has exited
3	View Recent Logs	Inspect final process stdout & error logs
EOF
)
        fi

        local log_hint
        log_hint=$(inspect_game_log_hint "$log_file" 2>/dev/null || true)

        export GAMECTL_HUD_TITLE="$title"
        export GAMECTL_HUD_PID="$game_pid"
        export GAMECTL_HUD_TARGET_PID="$target_pid"
        export GAMECTL_HUD_SANDBOX="$is_sandboxed"
        export GAMECTL_HUD_RUN_TYPE="$run_type"
        export GAMECTL_HUD_COLOR="$status_color"
        export GAMECTL_HUD_BADGE="$status_badge"
        export GAMECTL_HUD_LOG="$log_file"
        export GAMECTL_HUD_HINT="$log_hint"

        local preview_cmd
        preview_cmd='printf "\033[38;5;60m╭─ PROCESS STATUS ────────────────────────────────────╮\033[0m\n  Target Game : \033[1m%s\033[0m\n  Wrapper PID : \033[1m%s\033[0m (%s)\n  Target PID  : \033[1m%s\033[0m  Sandbox: %s\n  Status      : %b%s\033[0m\n  Log File    : %s\n\033[38;5;60m╰─────────────────────────────────────────────────────╯\033[0m\n" "$GAMECTL_HUD_TITLE" "$GAMECTL_HUD_PID" "$GAMECTL_HUD_RUN_TYPE" "$GAMECTL_HUD_TARGET_PID" "$GAMECTL_HUD_SANDBOX" "$GAMECTL_HUD_COLOR" "$GAMECTL_HUD_BADGE" "$GAMECTL_HUD_LOG"; if [ -n "$GAMECTL_HUD_HINT" ]; then printf "  \033[38;5;214m[HINT]\033[0m %s\n" "$GAMECTL_HUD_HINT"; fi; printf "\033[38;5;60m╭─ LIVE LOG TAIL (Auto-refresh • 3: Full Stream) ────╮\033[0m\n"; if [ -n "$GAMECTL_HUD_LOG" ] && [ -f "$GAMECTL_HUD_LOG" ]; then tail -n 25 "$GAMECTL_HUD_LOG" 2>/dev/null; else echo "  (No logs recorded)"; fi'

        local hud_sock="" hud_watcher=""
        local -a hud_live_args=()
        if declare -F tui_supports_live_events >/dev/null 2>&1 && tui_supports_live_events; then
            local hud_ldir; hud_ldir="$(get_runtime_dir)/tui_listeners"
            mkdir -p -m 700 "$hud_ldir" 2>/dev/null || true
            hud_sock="$hud_ldir/hud_${BASHPID}.sock"
            if [ "${#hud_sock}" -le 100 ]; then
                rm -f "$hud_sock" 2>/dev/null || true
                hud_live_args=("--listen=$hud_sock" "--bind=f12:refresh-preview")
                _hud_spawn_log_watcher "$hud_sock" "$log_file" "$game_pid" "$info_file" "${BASHPID:-$$}"
                hud_watcher="$_HUD_WATCHER_PID"
            else
                hud_sock=""
            fi
        fi

        local hud_sel fzf_rc=0
        hud_sel=$(echo "$hud_palette" | fzf \
            --delimiter=$'\t' \
            --with-nth=1,2 \
            --border-label="  ╢ gamectl :: Process Controller :: $title ╟  " \
            --border-label-pos=2 \
            --header="Enter: Execute │ r: Refresh Log │ Esc: Return to Library" \
            --prompt="HUD > " \
            --bind="r:refresh-preview" \
            --preview="$preview_cmd" \
            --preview-window=down:68%:border-rounded:wrap \
            "${hud_live_args[@]}" \
            --reverse 2>/dev/null) || fzf_rc=$?
        [ -n "$hud_watcher" ] && { kill "$hud_watcher" 2>/dev/null || true; wait "$hud_watcher" 2>/dev/null || true; }
        [ -n "$hud_sock" ] && rm -f "$hud_sock" 2>/dev/null || true

        if [ "$fzf_rc" -eq 130 ]; then
            return 0
        fi
        if [ "$fzf_rc" -ne 0 ] && [ "$fzf_rc" -ne 1 ]; then
            echo "[ERROR] Process HUD failed (fzf exit code $fzf_rc)." >&2
            return "$fzf_rc"
        fi
        [ -z "$hud_sel" ] && return 0

        local opt
        opt=$(echo "$hud_sel" | awk -F'\t' '{print $1}')

        case "$opt" in
            1)
                return 0
                ;;
            2)
                return 10
                ;;
            3)
                if [ -s "$log_file" ]; then
                    export GAMECTL_LOG_FILE="$log_file"
                    export GAMECTL_PREVIEW_BIN="$SELF_BIN"
                    local log_sock="" log_watcher=""
                    local -a log_live_args=()
                    if declare -F tui_supports_live_events >/dev/null 2>&1 && tui_supports_live_events; then
                        local log_ldir; log_ldir="$(get_runtime_dir)/tui_listeners"
                        mkdir -p -m 700 "$log_ldir" 2>/dev/null || true
                        log_sock="$log_ldir/hlog_${BASHPID}.sock"
                        if [ "${#log_sock}" -le 100 ]; then
                            rm -f "$log_sock" 2>/dev/null || true
                            log_live_args=("--listen=$log_sock" '--bind=f12:reload(awk '\''{printf "%d\t%s\n", NR, $0}'\'' "$GAMECTL_LOG_FILE" 2>/dev/null | (command -v tac >/dev/null 2>&1 && tac || sed -e "1!G;h;\$!d"))')
                            _hud_spawn_log_watcher "$log_sock" "$log_file" "$game_pid" "$info_file" "${BASHPID:-$$}"
                            log_watcher="$_HUD_WATCHER_PID"
                        else
                            log_sock=""
                        fi
                    fi
                    local log_fzf_rc=0
                    awk '{printf "%d\t%s\n", NR, $0}' "$log_file" 2>/dev/null | (command -v tac >/dev/null 2>&1 && tac || sed -e '1!G;h;$!d') | fzf \
                        --delimiter=$'\t' \
                        --with-nth=1,2 \
                        --border-label="  ╢ Logs :: $title (PID: $game_pid) ╟  " \
                        --border-label-pos=2 \
                        --header="PROCESS LOGS (Auto-refresh │ f: less +F │ r: Reload │ Esc / Enter: Return)" \
                        --prompt="Log > " \
                        --bind='r:reload(awk '\''{printf "%d\t%s\n", NR, $0}'\'' "$GAMECTL_LOG_FILE" 2>/dev/null | (command -v tac >/dev/null 2>&1 && tac || sed -e "1!G;h;\$!d"))' \
                        --bind='f:execute(if command -v less >/dev/null 2>&1; then less -R +F "$GAMECTL_LOG_FILE"; else tail -n 50 -f "$GAMECTL_LOG_FILE"; fi)' \
                        --preview='"$GAMECTL_PREVIEW_BIN" --preview-process-log "$GAMECTL_LOG_FILE" {1}' \
                        --preview-window=down:35%:border-rounded:wrap \
                        "${log_live_args[@]}" \
                        --reverse 2>/dev/null || log_fzf_rc=$?
                    [ -n "$log_watcher" ] && { kill "$log_watcher" 2>/dev/null || true; wait "$log_watcher" 2>/dev/null || true; }
                    [ -n "$log_sock" ] && rm -f "$log_sock" 2>/dev/null || true

                    if [ "$log_fzf_rc" -ne 0 ] && [ "$log_fzf_rc" -ne 1 ] && [ "$log_fzf_rc" -ne 130 ]; then
                        echo "[ERROR] Process log viewer failed (fzf exit code $log_fzf_rc)." >&2
                        return "$log_fzf_rc"
                    fi
                else
                    tui_modal_notice "Log Stream" "Log file is currently empty or does not exist:\n$log_file" || return $?
                fi
                ;;
            4)
                declare -F _live_resume_raw >/dev/null 2>&1 && _live_resume_raw "$game_pid" "$s_unit" "$target_pid"
                log_msg "INFO" "LAUNCH" "Sending SIGTERM to process PID $game_pid ($title)..."
                if [ -n "$s_unit" ]; then
                    systemctl --user stop --no-block "$s_unit.scope" 2>/dev/null || true
                fi
                kill "$game_pid" 2>/dev/null || true
                local wait_cnt=0
                while is_pid_running "$game_pid" && [ "$wait_cnt" -lt 6 ]; do
                    sleep 0.2
                    wait_cnt=$((wait_cnt + 1))
                done
                if [ -d "$gdir/pfx" ]; then
                    local ws_bin
                    ws_bin="$(get_wineserver_bin "$(find_runner "$gdir" 2>/dev/null || true)" 2>/dev/null || true)"
                    [ -n "$ws_bin" ] && WINEPREFIX="$gdir/pfx" "$ws_bin" -w 2>/dev/null || true # wineserver -w
                fi
                if ! is_pid_running "$game_pid"; then
                    rm -f "$info_file" "${info_file%.info}.paused" 2>/dev/null || true; record_game_exit_event "$game_pid" "$title" "$gdir" "$log_file"; notify_tui_listeners
                    log_msg "INFO" "LAUNCH" "Game '$title' (PID $game_pid) terminated gracefully"
                    tui_modal_notice "Game Stopped" "Game '$title' (PID $game_pid) terminated gracefully." || return $?
                else
                    tui_modal_notice "Process Still Alive" "Process did not respond to SIGTERM. Select 'Force Kill' (Option 5) for immediate teardown." || return $?
                fi
                ;;
            5)
                declare -F _live_resume_raw >/dev/null 2>&1 && _live_resume_raw "$game_pid" "$s_unit" "$target_pid"
                log_msg "WARN" "LAUNCH" "Sending SIGKILL to process PID $game_pid ($title)..."
                if [ -n "$s_unit" ]; then
                    systemctl --user kill -s SIGKILL "$s_unit.scope" 2>/dev/null || true
                    systemctl --user stop --no-block "$s_unit.scope" 2>/dev/null || true
                fi
                kill -9 "$game_pid" 2>/dev/null || true
                if [ -d "$gdir/pfx" ]; then
                    local ws_bin
                    ws_bin="$(get_wineserver_bin "$(find_runner "$gdir" 2>/dev/null || true)" 2>/dev/null || true)"
                    [ -n "$ws_bin" ] && WINEPREFIX="$gdir/pfx" "$ws_bin" -k 2>/dev/null || true # wineserver -k
                fi
                rm -f "$info_file" "${info_file%.info}.paused" 2>/dev/null || true; record_game_exit_event "$game_pid" "$title" "$gdir" "$log_file"; notify_tui_listeners
                log_msg "WARN" "LAUNCH" "Game '$title' (PID $game_pid) force-killed"
                tui_modal_notice "Force Terminated" "Game '$title' (PID $game_pid) force-killed via SIGKILL." || return $?
                ;;
            6)
                tui_run_engine --fail-title "Pause/Resume Failed" "Toggle Pause ($title)" toggle_game_pause "$game_pid" || true
                ;;
            7)
                local trainers="" chosen_tr=""
                trainers=$(list_game_trainers "$gdir")
                if [ -z "$trainers" ]; then
                    tui_modal_notice "Trainer Launcher" "No verified trainers found in:\n$gdir/.trainers/\n\nPlace .exe or executable trainers there, or run:\ngamectl trainer \"$gdir\" <path>" || return $?
                else
                    chosen_tr=$(printf '%s\n' "$trainers" | fzf --border-label="  ╢ Trainers :: $title ╟  " --border-label-pos=2 --header="Enter: Launch Trainer │ Esc: Cancel" --prompt="Trainer > " --reverse 2>/dev/null || true)
                    if [ -n "$chosen_tr" ]; then
                        tui_exec_interactive "Launch Trainer ($chosen_tr)" launch_game_trainer "$gdir" "$chosen_tr" || true
                    fi
                fi
                ;;
            8)
                local sm_st="[OPT]" pn_st="[OPT]" ce_st="[OPT]"
                command -v scanmem >/dev/null 2>&1 && sm_st="[READY]"
                { command -v PINCE >/dev/null 2>&1 || command -v pince >/dev/null 2>&1; } && pn_st="[READY]"
                command -v ceserver >/dev/null 2>&1 && ce_st="[READY]"
                local tool_pick=""
                tool_pick=$(printf 'scanmem\t%s\tTerminal memory scanner (scanmem -p %s)\npince\t%s\tGUI reverse-engineering trainer/debugger (PINCE)\nceserver\t%s\tCheat Engine Linux remote server (ceserver)\n' \
                    "$sm_st" "$target_pid" "$pn_st" "$ce_st" | \
                    fzf --delimiter=$'\t' --with-nth=1,2,3 --border-label="  ╢ External Tool Bridge :: $title ╟  " --border-label-pos=2 \
                        --header="Enter: Attach │ Esc: Cancel" --prompt="Tool > " --reverse 2>/dev/null || true)
                if [ -n "$tool_pick" ]; then
                    local chosen_tool
                    chosen_tool=$(echo "$tool_pick" | awk -F'\t' '{print $1}')
                    tui_exec_interactive "Attach $chosen_tool" attach_external_tool "$game_pid" "$chosen_tool" || true
                fi
                ;;
            *)
                return 0
                ;;
        esac
    done
}
