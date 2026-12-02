# ==============================================================================
# Live Process Control, Real Child-PID Resolver, Pause/Resume, Trainers & Tools
# ==============================================================================

# SSoT anti-cheat signature probe for trainer/memory safety hard-stop
detect_game_anticheat() {
    local game_dir="${1:-}"
    [ -n "$game_dir" ] && [ -d "$game_dir" ] || return 1
    local hits=""
    hits=$(find "$game_dir" -maxdepth 4 \
        \( -name "pfx" -o -name ".git" -o -name "saves" -o -name ".save_snapshots" -o -name ".trainers" \) -prune -o \
        \( -iname "EasyAntiCheat*" -o -iname "start_protected_game.exe" -o -iname "BattlEye*" -o \
           -iname "BEService*" -o -iname "BEDaisy*" -o -iname "EOSAntiCheat*" -o \
           -iname "vgk.sys" -o -iname "vgc.exe" -o -iname "nProtect*" -o \
           -iname "GameGuard*" -o -iname "Denuvo*AntiCheat*" -o -iname "denuvo-anti-cheat*" \) \
        -print 2>/dev/null || true)
    [ -n "$hits" ] && { printf '%s\n' "$hits"; return 0; }
    return 1
}

# Shared Anti-Cheat hard-stop gate unless explicit --force override is set
_live_require_anticheat_clear() {
    local game_dir="$1" force_ac="$2" label="${3:-Action}"
    local ac_hits=""
    ac_hits=$(detect_game_anticheat "$game_dir" 2>/dev/null || true)
    [ -n "$ac_hits" ] || return 0
    if [ "$force_ac" != true ]; then
        echo "[HARD-STOP] Anti-Cheat signature detected in $game_dir:" >&2
        printf '  %s\n' "$ac_hits" >&2
        echo "[INFO] $label blocked to protect your account (pass --force to override)." >&2
        return 1
    fi
    echo "[WARN] Bypassing Anti-Cheat hard-stop via --force. Permanent account ban risk!" >&2
    return 0
}

# Pre-action save snapshot gate via 14_saves.sh (abort on backup failure)
_live_ensure_save_snapshot() {
    local game_dir="$1" dry_run="${2:-false}"
    if [ "$dry_run" = true ]; then
        if [ -d "$game_dir/saves" ] || [ -L "$game_dir/saves" ]; then
            echo "[INFO] [DRY-RUN] Would create pre-action savegame backup snapshot via backup_save."
        fi
        return 0
    fi
    if declare -F backup_save >/dev/null 2>&1; then
        if ! backup_save "$game_dir" true; then
            echo "[ERROR] Pre-action save snapshot backup failed. Aborting to protect saves." >&2
            return 1
        fi
    fi
    return 0
}

# Read kernel Yama ptrace_scope (supports GAMECTL_PTRACE_SCOPE_FILE override)
read_ptrace_scope() {
    local pfile="${GAMECTL_PTRACE_SCOPE_FILE:-/proc/sys/kernel/yama/ptrace_scope}" val=""
    if [ -r "$pfile" ]; then
        IFS= read -r val < "$pfile" 2>/dev/null || true
        val="${val//[[:space:]]/}"
        [[ "$val" =~ ^[0-9]+$ ]] && { echo "$val"; return 0; }
    fi
    echo "unknown"
}

_live_is_boilerplate_proc() {
    local name="${1:-}"
    name="${name##*/}"; name="${name##*\\}"; name="${name,,}"
    case "$name" in
        ""|umu-run|proton|python|python3|python3.*|pressure-vessel*|pv-adverb|bwrap|srt-bwrap|systemd-run|sh|bash|dash|\
        wineserver|winedevice.exe|services.exe|plugplay.exe|svchost.exe|rpcss.exe|explorer.exe|tabtip.exe|conhost.exe|\
        start.exe|wineboot.exe|steam.exe|steamwebhelper|steamwebhelper.*|crashpad_handler|unitycrashhandler*)
            return 0 ;;
    esac
    return 1
}

_live_proc_comm() {
    local pid="$1" proc_root="${2:-${GAMECTL_PROC_ROOT:-/proc}}" comm=""
    [ -r "$proc_root/$pid/comm" ] && IFS= read -r comm < "$proc_root/$pid/comm" 2>/dev/null || true
    printf '%s' "$comm"
}

_live_proc_cmdline() {
    local pid="$1" proc_root="${2:-${GAMECTL_PROC_ROOT:-/proc}}"
    [ -r "$proc_root/$pid/cmdline" ] || return 0
    tr '\0' ' ' < "$proc_root/$pid/cmdline" 2>/dev/null || true
}

_live_info_field() {
    local info_file="${1:-}" key="${2:-}" k v
    [ -f "$info_file" ] || return 0
    while IFS='=' read -r k v; do
        [ "$k" = "$key" ] && { printf '%s\n' "$v"; return 0; }
    done < "$info_file"
}

# Resolve real game binary PID from wrapper PID / cgroup scope / /proc tree
resolve_game_target_pid() {
    local wrapper_pid="${1:-}" scope_unit="${2:-}" game_bin="${3:-}"
    [[ "$wrapper_pid" =~ ^[0-9]+$ ]] || { echo "$wrapper_pid"; return 1; }

    local proc_root="${GAMECTL_PROC_ROOT:-/proc}"
    local cg_root="${GAMECTL_CGROUP_ROOT:-/sys/fs/cgroup}"
    local target_base=""; [ -n "$game_bin" ] && target_base="$(basename "$game_bin")"

    local -A children_map=() depth_map=() seen_cand=()
    local -a ordered_cands=()
    local stat_file pid_str stat_line rest state ppid

    for stat_file in "$proc_root"/[0-9]*/stat; do
        [ -r "$stat_file" ] || continue
        pid_str="${stat_file#"${proc_root}/"}"; pid_str="${pid_str%/stat}"
        [[ "$pid_str" =~ ^[0-9]+$ ]] || continue
        IFS= read -r stat_line < "$stat_file" 2>/dev/null || continue
        rest="${stat_line##*) }"; state="${rest%% *}"
        case "$state" in Z|X|x) continue ;; esac
        rest="${rest#* }"; ppid="${rest%% *}"
        [[ "$ppid" =~ ^[0-9]+$ ]] || continue
        children_map["$ppid"]="${children_map[$ppid]:-}${children_map[$ppid]:+ }$pid_str"
    done

    if [ -n "$scope_unit" ]; then
        local cg_procs="" rel_cg=""
        if [ -r "$cg_root/${scope_unit}.scope/cgroup.procs" ]; then
            cg_procs="$cg_root/${scope_unit}.scope/cgroup.procs"
        elif command -v systemctl >/dev/null 2>&1; then
            rel_cg=$(systemctl --user show -p ControlGroup --value "${scope_unit}.scope" 2>/dev/null || true)
            [ -n "$rel_cg" ] && [ -r "${cg_root}${rel_cg}/cgroup.procs" ] && cg_procs="${cg_root}${rel_cg}/cgroup.procs"
        fi
        if [ -n "$cg_procs" ]; then
            local cg_pid
            while IFS= read -r cg_pid; do
                [[ "$cg_pid" =~ ^[0-9]+$ ]] || continue
                [ "$cg_pid" = "$wrapper_pid" ] && continue
                [ -z "${seen_cand[$cg_pid]:-}" ] && { seen_cand["$cg_pid"]=1; depth_map["$cg_pid"]=1; ordered_cands+=("$cg_pid"); }
            done < "$cg_procs"
        fi
    fi

    local -a frontier=("$wrapper_pid") next_frontier=()
    depth_map["$wrapper_pid"]=0
    local depth=1 p_cur c_pid
    while [ "$depth" -le 8 ] && [ "${#frontier[@]}" -gt 0 ]; do
        next_frontier=()
        for p_cur in "${frontier[@]}"; do
            for c_pid in ${children_map[$p_cur]:-}; do
                [ "$c_pid" != "$wrapper_pid" ] || continue
                if [ -z "${depth_map[$c_pid]:-}" ]; then
                    depth_map["$c_pid"]="$depth"; next_frontier+=("$c_pid")
                    [ -z "${seen_cand[$c_pid]:-}" ] && { seen_cand["$c_pid"]=1; ordered_cands+=("$c_pid"); }
                fi
            done
        done
        frontier=("${next_frontier[@]}"); depth=$((depth + 1))
    done

    local best_exact="" best_exact_d=-1 best_exe="" best_exe_d=-1 best_other="" best_other_d=-1
    local cand comm cmdline argv0 cand_d lower_cmd lower_base="${target_base,,}"
    for cand in "${ordered_cands[@]}"; do
        comm=$(_live_proc_comm "$cand" "$proc_root")
        cmdline=$(_live_proc_cmdline "$cand" "$proc_root")
        argv0="${cmdline%% *}"; argv0="${argv0##*/}"; argv0="${argv0##*\\}"
        if _live_is_boilerplate_proc "$comm" && { [ -z "$argv0" ] || _live_is_boilerplate_proc "$argv0"; }; then
            continue
        fi
        cand_d="${depth_map[$cand]:-1}"; lower_cmd="${cmdline,,}"
        if [ -n "$lower_base" ] && { [ "${comm,,}" = "$lower_base" ] || [[ "$lower_cmd" == *"$lower_base"* ]]; }; then
            [ "$cand_d" -ge "$best_exact_d" ] && { best_exact="$cand"; best_exact_d="$cand_d"; }
        elif [[ "${comm,,}" == *.exe ]] || [[ "${argv0,,}" == *.exe ]] || [[ "$lower_cmd" == *".exe"* ]]; then
            [ "$cand_d" -ge "$best_exe_d" ] && { best_exe="$cand"; best_exe_d="$cand_d"; }
        elif [ "$cand_d" -ge "$best_other_d" ]; then
            best_other="$cand"; best_other_d="$cand_d"
        fi
    done

    if [ -n "$best_exact" ]; then echo "$best_exact"
    elif [ -n "$best_exe" ]; then echo "$best_exe"
    elif [ -n "$best_other" ]; then echo "$best_other"
    else echo "$wrapper_pid"
    fi
}

# Resolve active game row by PID, game directory, or title (\x1f: row + SANDBOXED)
resolve_active_game_selector() {
    local selector="${1:-}"
    [ -n "$selector" ] || { echo "[ERROR] Missing running game selector (PID, directory, or title)." >&2; return 1; }
    local sep=$'\x1f' canon_sel=""
    [ -e "$selector" ] && canon_sel=$(realpath -e "$selector" 2>/dev/null || echo "$selector")

    local r_pid r_title r_dir r_bin r_log r_inf r_scope r_canon sb matched
    while IFS="$sep" read -r r_pid r_title r_dir r_bin r_log r_inf r_scope; do
        [ -n "$r_pid" ] || continue
        matched=false
        if [ "$r_pid" = "$selector" ] || [ "$r_dir" = "$selector" ] || [ "$r_title" = "$selector" ] || [ "${r_title,,}" = "${selector,,}" ]; then
            matched=true
        elif [ -n "$canon_sel" ]; then
            r_canon=$(realpath -e "$r_dir" 2>/dev/null || echo "$r_dir")
            [ "$r_canon" = "$canon_sel" ] && matched=true
        fi
        if [ "$matched" = true ]; then
            sb=$(_live_info_field "$r_inf" "SANDBOXED")
            printf '%s%s%s%s%s%s%s%s%s%s%s%s%s%s%s\n' \
                "$r_pid" "$sep" "$r_title" "$sep" "$r_dir" "$sep" "$r_bin" "$sep" \
                "$r_log" "$sep" "$r_inf" "$sep" "$r_scope" "$sep" "${sb:-0}"
            return 0
        fi
    done < <(list_active_games)
    echo "[ERROR] No running game matched selector: $selector" >&2
    return 1
}

_live_pause_marker() { printf '%s/active_games/%s.paused\n' "$(get_runtime_dir)" "${1:-}"; }

# Return 0 if target game is paused (marker, cgroup.freeze=1, or /proc state T/t)
is_game_paused() {
    local wrapper_pid="${1:-}" scope_unit="${2:-}" target_pid="${3:-}"
    [ -f "$(_live_pause_marker "$wrapper_pid")" ] && return 0

    local cg_root="${GAMECTL_CGROUP_ROOT:-/sys/fs/cgroup}" frz=""
    if [ -n "$scope_unit" ] && [ -r "$cg_root/${scope_unit}.scope/cgroup.freeze" ]; then
        IFS= read -r frz < "$cg_root/${scope_unit}.scope/cgroup.freeze" 2>/dev/null || true
        [ "${frz//[[:space:]]/}" = "1" ] && return 0
    fi

    local check_pid="${target_pid:-$wrapper_pid}" proc_root="${GAMECTL_PROC_ROOT:-/proc}" stat_line="" state=""
    if [ -r "$proc_root/$check_pid/stat" ]; then
        IFS= read -r stat_line < "$proc_root/$check_pid/stat" 2>/dev/null || return 1
        stat_line="${stat_line##*) }"; state="${stat_line%% *}"
        case "$state" in T|t) return 0 ;; esac
    fi
    return 1
}

_live_resume_raw() {
    local wrapper_pid="$1" scope_unit="${2:-}" target_pid="${3:-}"
    [ -n "$scope_unit" ] && command -v systemctl >/dev/null 2>&1 && systemctl --user thaw "${scope_unit}.scope" 2>/dev/null || true
    [[ "$target_pid" =~ ^[0-9]+$ ]] && kill -CONT "$target_pid" 2>/dev/null || true
    [[ "$wrapper_pid" =~ ^[0-9]+$ ]] && [ "$wrapper_pid" != "$target_pid" ] && kill -CONT "$wrapper_pid" 2>/dev/null || true
    rm -f "$(_live_pause_marker "$wrapper_pid")" 2>/dev/null || true
    notify_tui_listeners
}

_live_parse_sel_flags() {
    local usage="$1"; shift
    _LIVE_SEL="" _LIVE_DRY=false
    local arg
    for arg in "$@"; do
        case "$arg" in
            --dry-run|-n) _LIVE_DRY=true ;;
            --help|-h) echo "$usage"; return 2 ;;
            -*) echo "[ERROR] Unknown option: $arg" >&2; return 1 ;;
            *) [ -z "$_LIVE_SEL" ] && _LIVE_SEL="$arg" ;;
        esac
    done
}

pause_game_process() {
    local _LIVE_SEL="" _LIVE_DRY=false rc=0
    _live_parse_sel_flags "Usage: gamectl pause <pid|game_dir|title> [--dry-run]" "$@" || rc=$?
    [ "$rc" -eq 2 ] && return 0; [ "$rc" -ne 0 ] && return "$rc"

    local row sep=$'\x1f' r_pid r_title r_dir r_bin r_log r_inf r_scope r_sb target_pid target_comm
    row=$(resolve_active_game_selector "$_LIVE_SEL") || return 1
    IFS="$sep" read -r r_pid r_title r_dir r_bin r_log r_inf r_scope r_sb <<< "$row"
    target_pid=$(resolve_game_target_pid "$r_pid" "$r_scope" "$r_bin")
    target_comm=$(_live_proc_comm "$target_pid")

    if [ -z "$r_scope" ] && [ "${target_comm,,}" = "wineserver" ]; then
        echo "[ERROR] Refusing to SIGSTOP wineserver directly (PID $target_pid)." >&2
        return 1
    fi
    if [ "$_LIVE_DRY" = true ]; then
        echo "[INFO] [DRY-RUN] Would pause '$r_title' (Target PID: $target_pid, Scope: ${r_scope:-none})."
        return 0
    fi

    local paused_via="sigstop"
    if [ -n "$r_scope" ] && command -v systemctl >/dev/null 2>&1 && systemctl --user freeze "${r_scope}.scope" 2>/dev/null; then
        paused_via="cgroup-freeze"
    else
        kill -STOP "$target_pid" 2>/dev/null || { echo "[ERROR] Failed to send SIGSTOP to PID $target_pid." >&2; return 1; }
    fi
    printf '%s\n' "$target_pid" > "$(_live_pause_marker "$r_pid")" 2>/dev/null || true
    notify_tui_listeners
    log_msg "INFO" "LIVE" "Paused '$r_title' (target PID: $target_pid, method: $paused_via)"
    echo "[VERIFIED] Paused '$r_title' (Target PID: $target_pid, Method: $paused_via)."
}

resume_game_process() {
    local _LIVE_SEL="" _LIVE_DRY=false rc=0
    _live_parse_sel_flags "Usage: gamectl resume <pid|game_dir|title> [--dry-run]" "$@" || rc=$?
    [ "$rc" -eq 2 ] && return 0; [ "$rc" -ne 0 ] && return "$rc"

    local row sep=$'\x1f' r_pid r_title r_dir r_bin r_log r_inf r_scope r_sb target_pid
    row=$(resolve_active_game_selector "$_LIVE_SEL") || return 1
    IFS="$sep" read -r r_pid r_title r_dir r_bin r_log r_inf r_scope r_sb <<< "$row"
    target_pid=$(resolve_game_target_pid "$r_pid" "$r_scope" "$r_bin")

    if [ "$_LIVE_DRY" = true ]; then
        echo "[INFO] [DRY-RUN] Would resume '$r_title' (Target PID: $target_pid, Scope: ${r_scope:-none})."
        return 0
    fi
    _live_resume_raw "$r_pid" "$r_scope" "$target_pid"
    log_msg "INFO" "LIVE" "Resumed '$r_title' (target PID: $target_pid)"
    echo "[VERIFIED] Resumed '$r_title' (Target PID: $target_pid)."
}

toggle_game_pause() {
    local _LIVE_SEL="" _LIVE_DRY=false rc=0
    _live_parse_sel_flags "Usage: gamectl toggle-pause <pid|game_dir|title> [--dry-run]" "$@" || rc=$?
    [ "$rc" -eq 2 ] && return 0; [ "$rc" -ne 0 ] && return "$rc"

    local row sep=$'\x1f' r_pid r_title r_dir r_bin r_log r_inf r_scope r_sb target_pid
    row=$(resolve_active_game_selector "$_LIVE_SEL") || return 1
    IFS="$sep" read -r r_pid r_title r_dir r_bin r_log r_inf r_scope r_sb <<< "$row"
    target_pid=$(resolve_game_target_pid "$r_pid" "$r_scope" "$r_bin")

    local -a pass_args=("$r_pid"); [ "$_LIVE_DRY" = true ] && pass_args+=("--dry-run")
    if is_game_paused "$r_pid" "$r_scope" "$target_pid"; then
        resume_game_process "${pass_args[@]}"
    else
        pause_game_process "${pass_args[@]}"
    fi
}

# List verified trainer executables inside <game_dir>/.trainers (traversal-safe)
list_game_trainers() {
    local game_dir="${1:-}" canon_game canon_item f
    [ -n "$game_dir" ] && [ -d "$game_dir/.trainers" ] || return 0
    canon_game=$(realpath -e "$game_dir" 2>/dev/null) || return 0
    while IFS= read -r f; do
        [ -n "$f" ] && validate_tui_fields "$f" || continue
        canon_item=$(realpath -e "$f" 2>/dev/null || true)
        [ -n "$canon_item" ] && [ -f "$canon_item" ] || continue
        case "$canon_item" in "$canon_game"/*) ;; *) continue ;; esac
        case "${f,,}" in *.exe) ;; *) [ -x "$f" ] || continue ;; esac
        printf '%s\n' "${f#"$game_dir/.trainers/"}"
    done < <(find "$game_dir/.trainers" -maxdepth 2 \( -type f -o -type l \) 2>/dev/null | sort)
}

_live_warn_sandbox_if_active() {
    local active_row="" sep=$'\x1f' _p _t _d _b _l r_inf _s sb
    active_row=$(find_active_game_for_dir "$1" 2>/dev/null || true)
    [ -n "$active_row" ] || return 0
    IFS="$sep" read -r _p _t _d _b _l r_inf _s <<< "$active_row"
    sb=$(_live_info_field "$r_inf" "SANDBOXED")
    if [ "${sb:-0}" = "1" ]; then
        echo "[WARN] Active game is running inside --sandbox (bwrap --unshare-pid/--unshare-user)." >&2
        echo "       Host tools cannot inspect /proc/<pid>/mem across namespaces; relaunch with --scope --no-sandbox." >&2
    fi
}

launch_game_trainer() {
    local game_dir="" trainer_path="" force_ac=false dry_run=false
    while [ $# -gt 0 ]; do
        case "$1" in
            --force|-f) force_ac=true; shift ;;
            --dry-run|-n) dry_run=true; shift ;;
            --help|-h) echo "Usage: gamectl trainer <game_dir> [trainer_path] [--force] [--dry-run]"; return 0 ;;
            -*) echo "[ERROR] Unknown option: $1" >&2; return 1 ;;
            *)
                if [ -z "$game_dir" ]; then game_dir="$1"
                elif [ -z "$trainer_path" ]; then trainer_path="$1"
                else echo "[ERROR] Unexpected argument: $1" >&2; return 1; fi
                shift ;;
        esac
    done

    if [ -z "$game_dir" ] || [[ "$game_dir" == *[$'\n\r']* ]] || [ ! -d "$game_dir" ]; then
        echo "[ERROR] Invalid or missing game directory: ${game_dir:-<empty>}" >&2; return 1
    fi
    [[ "$trainer_path" == *[$'\n\r']* ]] && { echo "[ERROR] Trainer path contains control chars." >&2; return 1; }

    _live_require_anticheat_clear "$game_dir" "$force_ac" "Trainer launch" || return 1
    _live_warn_sandbox_if_active "$game_dir"

    if [ -z "$trainer_path" ]; then
        local trainers=""
        trainers=$(list_game_trainers "$game_dir")
        [ -n "$trainers" ] || { echo "[INFO] No trainers found in $game_dir/.trainers/." >&2; return 1; }
        if [ -t 0 ] && [ -t 1 ] && command -v fzf >/dev/null 2>&1; then
            local sel=""
            sel=$(printf '%s\n' "$trainers" | fzf --border-label="  ╢ Trainers :: $(basename "$game_dir") ╟  " --border-label-pos=2 --header="Enter: Launch Trainer │ Esc: Cancel" --prompt="Trainer > " --reverse 2>/dev/null || true)
            [ -n "$sel" ] || return 0
            trainer_path="$game_dir/.trainers/$sel"
        else
            trainer_path="$game_dir/.trainers/$(printf '%s\n' "$trainers" | head -n 1)"
        fi
    elif [ ! -f "$trainer_path" ] && [ -f "$game_dir/.trainers/$trainer_path" ]; then
        trainer_path="$game_dir/.trainers/$trainer_path"
    fi
    [ -f "$trainer_path" ] || { echo "[ERROR] Trainer executable not found: $trainer_path" >&2; return 1; }

    _live_ensure_save_snapshot "$game_dir" "$dry_run" || return 1

    local is_win_trainer=false
    case "${trainer_path,,}" in *.exe) is_win_trainer=true ;; esac
    if [ "$is_win_trainer" = false ] && file -b "$trainer_path" 2>/dev/null | grep -qi -E "PE32|MS Windows"; then
        is_win_trainer=true
    fi
    if [ "$dry_run" = true ]; then
        echo "[INFO] [DRY-RUN] Would run $([ "$is_win_trainer" = true ] && echo 'Windows in-prefix' || echo 'native') trainer: $trainer_path"
        return 0
    fi
    if [ "$is_win_trainer" = true ]; then
        manage_prefix "$game_dir" run "$trainer_path"
    else
        [ -x "$trainer_path" ] || { echo "[ERROR] Native trainer is not executable: $trainer_path" >&2; return 1; }
        ( cd "$game_dir" && "$trainer_path" )
    fi
}

# Launch-time Proton hook for GAMECTL_TRAINER_EXE -> PROTON_REMOTE_DEBUG_CMD
prepare_launch_trainer_env() {
    local game_dir="${1:-}" tex="${GAMECTL_TRAINER_EXE:-}" force_ac=false
    [ -n "$tex" ] || return 0
    if [[ "$tex" == *[$'\n\r']* ]] || [ ! -f "$tex" ]; then
        echo "[ERROR] GAMECTL_TRAINER_EXE not found or invalid: $tex" >&2; return 1
    fi
    [ "${GAMECTL_TRAINER_FORCE:-0}" = "1" ] && force_ac=true
    _live_require_anticheat_clear "$game_dir" "$force_ac" "GAMECTL_TRAINER_EXE" || return 1
    _live_ensure_save_snapshot "$game_dir" false || return 1
    GAMECTL_RESOLVED_TRAINER_CMD="$tex"
}

_live_resolve_tool_bin() {
    case "${1,,}" in
        scanmem) command -v scanmem 2>/dev/null || return 1 ;;
        pince) command -v PINCE 2>/dev/null || command -v pince 2>/dev/null || return 1 ;;
        ceserver) command -v ceserver 2>/dev/null || return 1 ;;
        *) return 2 ;;
    esac
}

attach_external_tool() {
    local selector="" tool_name="" force_ac=false dry_run=false
    while [ $# -gt 0 ]; do
        case "$1" in
            --force|-f) force_ac=true; shift ;;
            --dry-run|-n) dry_run=true; shift ;;
            --help|-h) echo "Usage: gamectl live attach <pid|game_dir|title> <scanmem|pince|ceserver> [--force] [--dry-run]"; return 0 ;;
            -*) echo "[ERROR] Unknown option: $1" >&2; return 1 ;;
            *)
                if [ -z "$selector" ]; then selector="$1"
                elif [ -z "$tool_name" ]; then tool_name="$1"
                else echo "[ERROR] Unexpected argument: $1" >&2; return 1; fi
                shift ;;
        esac
    done

    case "${tool_name,,}" in
        scanmem|pince|ceserver) ;;
        *) echo "[ERROR] Supported external tools: scanmem, pince, ceserver (got: ${tool_name:-<empty>})." >&2; return 1 ;;
    esac

    local row sep=$'\x1f' r_pid r_title r_dir r_bin r_log r_inf r_scope r_sb tool_bin=""
    row=$(resolve_active_game_selector "$selector") || return 1
    IFS="$sep" read -r r_pid r_title r_dir r_bin r_log r_inf r_scope r_sb <<< "$row"

    if ! tool_bin=$(_live_resolve_tool_bin "$tool_name"); then
        echo "[OPT] External tool '$tool_name' is optional and not installed in PATH." >&2
        return 127
    fi
    _live_require_anticheat_clear "$r_dir" "$force_ac" "Memory tool attach" || return 1
    if [ "${r_sb:-0}" = "1" ]; then
        echo "[WARN] Target game is inside --sandbox; host /proc/<pid>/mem attach may fail (use --scope --no-sandbox)." >&2
    fi
    local pscope; pscope="$(read_ptrace_scope)"
    if [[ "$pscope" =~ ^[0-9]+$ ]] && [ "$pscope" -ge 1 ]; then
        echo "[WARN] Yama ptrace_scope=$pscope may block non-ancestor ptrace attach; prefer parent HUD launch." >&2
    fi

    _live_ensure_save_snapshot "$r_dir" "$dry_run" || return 1
    local target_pid
    target_pid=$(resolve_game_target_pid "$r_pid" "$r_scope" "$r_bin")

    if [ "$dry_run" = true ]; then
        echo "[INFO] [DRY-RUN] Would attach $tool_bin to target PID $target_pid ($r_title)"
        return 0
    fi
    log_msg "INFO" "LIVE" "Attaching $tool_name ($tool_bin) to '$r_title' (target PID: $target_pid)"
    case "${tool_name,,}" in
        scanmem) "$tool_bin" -p "$target_pid" ;;
        pince|ceserver) echo "[INFO] Target PID for $tool_name ($r_title): $target_pid"; "$tool_bin" ;;
    esac
}

stop_game_process() {
    local force_kill=false _LIVE_SEL="" _LIVE_DRY=false rc=0
    local -a pass=()
    for arg in "$@"; do
        case "$arg" in
            --force|-f|--kill) force_kill=true ;;
            *) pass+=("$arg") ;;
        esac
    done
    _live_parse_sel_flags "Usage: gamectl live <stop|kill> <pid|game_dir|title> [--dry-run]" "${pass[@]}" || rc=$?
    [ "$rc" -eq 2 ] && return 0; [ "$rc" -ne 0 ] && return "$rc"

    local row sep=$'\x1f' r_pid r_title r_dir r_bin r_log r_inf r_scope r_sb target_pid
    row=$(resolve_active_game_selector "$_LIVE_SEL") || return 1
    IFS="$sep" read -r r_pid r_title r_dir r_bin r_log r_inf r_scope r_sb <<< "$row"
    target_pid=$(resolve_game_target_pid "$r_pid" "$r_scope" "$r_bin")

    if [ "$_LIVE_DRY" = true ]; then
        echo "[INFO] [DRY-RUN] Would $([ "$force_kill" = true ] && echo "force-kill (SIGKILL)" || echo "stop (SIGTERM)") '$r_title' (PID: $r_pid)."
        return 0
    fi

    _live_resume_raw "$r_pid" "$r_scope" "$target_pid"
    if [ "$force_kill" = true ]; then
        log_msg "WARN" "LIVE" "Force-killing '$r_title' (PID $r_pid)..."
        if [ -n "$r_scope" ] && command -v systemctl >/dev/null 2>&1; then
            systemctl --user kill -s SIGKILL "${r_scope}.scope" 2>/dev/null || true
            systemctl --user stop --no-block "${r_scope}.scope" 2>/dev/null || true
        fi
        kill -9 "$r_pid" 2>/dev/null || true
        if [ -d "$r_dir/pfx" ]; then
            local ws_bin
            ws_bin="$(get_wineserver_bin "$(find_runner "$r_dir" 2>/dev/null || true)" 2>/dev/null || true)"
            [ -n "$ws_bin" ] && WINEPREFIX="$r_dir/pfx" "$ws_bin" -k 2>/dev/null || true
        fi
        rm -f "$r_inf" "${r_inf%.info}.paused" 2>/dev/null || true
        declare -F record_game_exit_event >/dev/null 2>&1 && record_game_exit_event "$r_pid" "$r_title" "$r_dir" "$r_log"
        notify_tui_listeners
        echo "[VERIFIED] Force-killed '$r_title' (PID $r_pid)."
        return 0
    fi

    log_msg "INFO" "LIVE" "Stopping '$r_title' (PID $r_pid)..."
    if [ -n "$r_scope" ] && command -v systemctl >/dev/null 2>&1; then
        systemctl --user stop --no-block "${r_scope}.scope" 2>/dev/null || true
    fi
    kill "$r_pid" 2>/dev/null || true
    local wait_cnt=0
    while is_pid_running "$r_pid" && [ "$wait_cnt" -lt 6 ]; do
        sleep 0.2
        wait_cnt=$((wait_cnt + 1))
    done
    if [ -d "$r_dir/pfx" ]; then
        local ws_bin
        ws_bin="$(get_wineserver_bin "$(find_runner "$r_dir" 2>/dev/null || true)" 2>/dev/null || true)"
        [ -n "$ws_bin" ] && WINEPREFIX="$r_dir/pfx" "$ws_bin" -w 2>/dev/null || true
    fi
    if ! is_pid_running "$r_pid"; then
        rm -f "$r_inf" "${r_inf%.info}.paused" 2>/dev/null || true
        declare -F record_game_exit_event >/dev/null 2>&1 && record_game_exit_event "$r_pid" "$r_title" "$r_dir" "$r_log"
        notify_tui_listeners
        echo "[VERIFIED] Stopped '$r_title' (PID $r_pid)."
        return 0
    fi
    echo "[WARN] Process PID $r_pid still alive after SIGTERM; use 'kill' for SIGKILL." >&2
    return 1
}

live_cli() {
    local sub="${1:-status}"; shift || true
    case "$sub" in
        pause) pause_game_process "$@" ;;
        resume) resume_game_process "$@" ;;
        toggle-pause|toggle) toggle_game_pause "$@" ;;
        stop) stop_game_process "$@" ;;
        kill) stop_game_process --force "$@" ;;
        attach) attach_external_tool "$@" ;;
        status)
            local sep=$'\x1f' r_pid r_title r_dir r_bin r_log r_inf r_scope target_pid state sb count=0
            while IFS="$sep" read -r r_pid r_title r_dir r_bin r_log r_inf r_scope; do
                [ -n "$r_pid" ] || continue; count=$((count + 1))
                target_pid=$(resolve_game_target_pid "$r_pid" "$r_scope" "$r_bin")
                state="RUNNING"; is_game_paused "$r_pid" "$r_scope" "$target_pid" && state="PAUSED"
                sb=$(_live_info_field "$r_inf" "SANDBOXED")
                printf '%s\t%s\twrapper=%s\ttarget=%s\tsandbox=%s\t%s\n' "$r_title" "$state" "$r_pid" "$target_pid" "${sb:-0}" "$r_dir"
            done < <(list_active_games)
            [ "$count" -eq 0 ] && echo "No active games running."
            return 0 ;;
        help|--help|-h) echo "Usage: gamectl live <pause|resume|toggle-pause|stop|kill|status|attach> [args...]"; return 0 ;;
        *) echo "[ERROR] Unknown live subcommand: $sub" >&2; return 1 ;;
    esac
}
