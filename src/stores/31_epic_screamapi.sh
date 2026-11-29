# ==============================================================================
# Epic ScreamAPI DLC Unlocker Provisioner & Opt-In Injector (Packet 43D)
# ==============================================================================

_screamapi_template_dir() {
    printf '%s\n' "${GAMECTL_SCREAMAPI_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/gamectl/screamapi}"
}

_screamapi_resolve_proxy_dll() {
    local arch="${1:-x64}"
    local dll_name="EOSSDK-Win64-Shipping.dll"
    [ "$arch" = "x86" ] && dll_name="EOSSDK-Win32-Shipping.dll"

    local base_dir p
    base_dir="$(_screamapi_template_dir)"
    for p in \
        "$base_dir/$dll_name" \
        "$base_dir/$arch/$dll_name" \
        "$base_dir/release/$dll_name" \
        "$base_dir/ScreamAPI/$dll_name" \
        "$base_dir/ScreamAPI/$arch/$dll_name"; do
        [ -f "$p" ] && { printf '%s\n' "$p"; return 0; }
    done
    return 1
}

setup_screamapi_templates() {
    local src_url="" expected_sha="" dest_dir="" force=false dry_run=false auto_yes=false
    dest_dir="$(_screamapi_template_dir)"
    while [ $# -gt 0 ]; do
        case "$1" in
            --source|-s) [ -n "${2:-}" ] || { echo "[ERROR] --source requires a file or URL." >&2; return 1; }; src_url="$2"; shift 2 ;;
            --source=*)  src_url="${1#*=}"; shift ;;
            --sha256)    [ -n "${2:-}" ] || { echo "[ERROR] --sha256 requires a hex digest." >&2; return 1; }; expected_sha="${2,,}"; shift 2 ;;
            --sha256=*)  expected_sha="${1#*=}"; expected_sha="${expected_sha,,}"; shift ;;
            --dest|-d)   [ -n "${2:-}" ] || { echo "[ERROR] --dest requires a directory path." >&2; return 1; }; dest_dir="$2"; shift 2 ;;
            --dest=*)    dest_dir="${1#*=}"; shift ;;
            --force|-f)  force=true; shift ;;
            --dry-run|-n) dry_run=true; shift ;;
            --yes|-y)    auto_yes=true; shift ;;
            --help|-h)
                echo "Usage: gamectl setup-screamapi [--source <file|url>] [--sha256 <hex>] [--dest <dir>] [--force] [--dry-run] [--yes]"
                return 0 ;;
            *) echo "[ERROR] Unknown option for setup-screamapi: $1" >&2; return 1 ;;
        esac
    done
    if [ -n "$expected_sha" ] && [[ ! "$expected_sha" =~ ^[0-9a-f]{64}$ ]]; then
        echo "[ERROR] Invalid SHA-256 digest format: $expected_sha" >&2; return 1
    fi
    if [ "$dry_run" = true ]; then
        echo "[DRY-RUN] ScreamAPI target destination: $dest_dir"
        echo "[DRY-RUN] ScreamAPI source: ${src_url:-GitHub acidicoala/ScreamAPI latest}"
        return 0
    fi
    if [ "$force" = false ] && { [ -f "$dest_dir/EOSSDK-Win64-Shipping.dll" ] || [ -f "$dest_dir/EOSSDK-Win32-Shipping.dll" ]; }; then
        echo "[PASS] ScreamAPI templates already provisioned in $dest_dir."; return 0
    fi
    [ -z "$src_url" ] && [ "$auto_yes" = false ] && [ -t 0 ] && [ -t 1 ] && \
        echo "[INFO] Fetching latest ScreamAPI release metadata from GitHub..."

    local tmp_work=""
    tmp_work=$(mktemp -d "${TMPDIR:-/tmp}/gamectl_screamapi_XXXXXX") || return 1
    trap 'rm -rf "${tmp_work:-}" 2>/dev/null || true; trap - RETURN' RETURN

    local archive="$tmp_work/screamapi.zip"
    if [ -n "$src_url" ] && [ -f "$src_url" ]; then
        cp -f -- "$src_url" "$archive" || return 1
    else
        local dl_url="$src_url"
        if [ -z "$dl_url" ]; then
            if command -v curl >/dev/null 2>&1 && command -v jq >/dev/null 2>&1; then
                dl_url=$(curl -fsSL --connect-timeout 8 --max-time 20 \
                    "https://api.github.com/repos/acidicoala/ScreamAPI/releases/latest" 2>/dev/null | \
                    jq -r '.assets[]? | select(.name | test("\\.zip$")) | .browser_download_url' 2>/dev/null | head -n 1 || true)
            fi
            [ -n "$dl_url" ] || dl_url="https://github.com/acidicoala/ScreamAPI/releases/latest/download/ScreamAPI-v3.0.0.zip"
        fi
        echo "[INFO] Downloading ScreamAPI archive from: $dl_url"
        curl -fsSL --connect-timeout 8 --max-time 60 "$dl_url" -o "$archive" || {
            echo "[ERROR] Failed to download ScreamAPI archive from $dl_url" >&2; return 1; }
    fi
    [ -s "$archive" ] || { echo "[ERROR] ScreamAPI archive is empty or missing." >&2; return 1; }
    if [ -n "$expected_sha" ]; then
        local actual_sha=""
        actual_sha=$(sha256sum "$archive" 2>/dev/null | awk '{print tolower($1)}' || true)
        [ "$actual_sha" = "$expected_sha" ] || {
            echo "[ERROR] ScreamAPI SHA-256 mismatch (expected: $expected_sha, actual: ${actual_sha:-none})." >&2; return 1; }
    fi
    declare -F audit_zip_safety >/dev/null 2>&1 && { audit_zip_safety "$archive" || return 1; }
    command -v unzip >/dev/null 2>&1 || { echo "[ERROR] 'unzip' is required to extract ScreamAPI archive." >&2; return 1; }
    mkdir -p "$tmp_work/extract" || return 1
    unzip -q -o "$archive" -d "$tmp_work/extract" || { echo "[ERROR] Failed to extract ScreamAPI archive." >&2; return 1; }

    local src_x64="" src_x86=""
    src_x64=$(find "$tmp_work/extract" -type f -name "EOSSDK-Win64-Shipping.dll" 2>/dev/null | head -n 1 || true)
    src_x86=$(find "$tmp_work/extract" -type f -name "EOSSDK-Win32-Shipping.dll" 2>/dev/null | head -n 1 || true)
    [ -n "$src_x64" ] || [ -n "$src_x86" ] || {
        echo "[ERROR] No EOSSDK-Win*-Shipping.dll found inside ScreamAPI archive." >&2; return 1; }
    mkdir -p "$dest_dir" || return 1
    [ -n "$src_x64" ] && { cp -f -- "$src_x64" "$dest_dir/EOSSDK-Win64-Shipping.dll" || return 1; }
    [ -n "$src_x86" ] && { cp -f -- "$src_x86" "$dest_dir/EOSSDK-Win32-Shipping.dll" || return 1; }
    echo "[VERIFIED] ScreamAPI templates provisioned in $dest_dir."
}

_epic_detect_anticheat() {
    local game_dir="${1:-}"
    [ -n "$game_dir" ] && [ -d "$game_dir" ] || return 1
    local hits=""
    hits=$(find "$game_dir" -maxdepth 4 \
        \( -name "pfx" -o -name ".git" -o -name "saves" -o -name ".save_snapshots" \) -prune -o \
        \( -iname "EasyAntiCheat*" -o -iname "start_protected_game.exe" -o -iname "BattlEye*" -o \
           -iname "BEService*" -o -iname "BEDaisy*" -o -iname "EOSAntiCheat*" \) -print 2>/dev/null || true)
    if [ -n "$hits" ]; then
        printf '%s\n' "$hits"
        return 0
    fi
    return 1
}

_screamapi_write_default_config() {
    local dest_json="$1"
    [ -f "$dest_json" ] && return 0
    local staged=""
    staged=$(mktemp "${dest_json}.gamectl.XXXXXX") || return 1
    cat <<'EOF' > "$staged"
{
  "version": 2,
  "logging": false,
  "eos_logging": false,
  "block_metrics": true,
  "catalog_items": {
    "unlock_all": true
  },
  "entitlements": {
    "unlock_all": true,
    "auto_inject": true
  }
}
EOF
    if ! mv -fT -- "$staged" "$dest_json"; then
        rm -f -- "$staged" 2>/dev/null || true
        return 1
    fi
    return 0
}

epic_screamapi_inject() {
    local game_dir="" revert_mode=false dry_run=false force_ac=false
    while [ $# -gt 0 ]; do
        case "$1" in
            --revert) revert_mode=true; shift ;;
            --dry-run|-n) dry_run=true; shift ;;
            --force|-f) force_ac=true; shift ;;
            --help|-h)
                cat <<'EOF'
Usage: gamectl epic screamapi <game_dir> [--revert] [--dry-run] [--force]
Opt-in Epic ScreamAPI DLC unlocker with Anti-Cheat Hard-Stop and atomic rollback.
EOF
                return 0 ;;
            -*)
                echo "[ERROR] Unknown option for epic screamapi: $1" >&2
                return 1 ;;
            *)
                if [ -z "$game_dir" ]; then game_dir="$1"
                else echo "[ERROR] Unexpected argument: $1" >&2; return 1; fi
                shift ;;
        esac
    done

    if [ -z "$game_dir" ] || [ ! -d "$game_dir" ] || [ "$game_dir" = "/" ] || [[ "$game_dir" == *".."* ]]; then
        echo "[ERROR] Valid game directory required: ${game_dir:-<empty>}" >&2
        return 1
    fi
    if declare -F validate_tui_fields >/dev/null 2>&1; then
        validate_tui_fields "$game_dir" || return 1
    fi
    game_dir=$(cd "$game_dir" 2>/dev/null && pwd || echo "$game_dir")

    if [ "$dry_run" = false ] && declare -F is_game_active_for_dir >/dev/null 2>&1; then
        local active_pid=""
        if active_pid=$(is_game_active_for_dir "$game_dir" 2>/dev/null); then
            echo "[ERROR] Cannot modify ScreamAPI in $game_dir while game process is active (PID: $active_pid)." >&2
            return 1
        fi
    fi

    if [ "$revert_mode" = true ]; then
        local -a backups=()
        local b
        while IFS= read -r b; do
            [ -f "$b" ] && backups+=("$b")
        done < <(find "$game_dir" -maxdepth 5 \
            \( -name "pfx" -o -name ".git" -o -name "saves" -o -name ".save_snapshots" \) -prune -o \
            \( -name "EOSSDK-Win64-Shipping_o.dll" -o -name "EOSSDK-Win32-Shipping_o.dll" \) -print 2>/dev/null | sort)
        if [ "${#backups[@]}" -eq 0 ]; then
            echo "[ERROR] No ScreamAPI originals (*_o.dll) found in $game_dir." >&2
            return 1
        fi
        if [ "$dry_run" = true ]; then
            echo "[INFO] [DRY-RUN] Would revert ${#backups[@]} EOSSDK library(s) in $game_dir."
            return 0
        fi
        local count=0 live=""
        for b in "${backups[@]}"; do
            live="${b%_o.dll}.dll"
            mv -fT -- "$b" "$live" || return 1
            rm -f -- "$(dirname "$live")/ScreamAPI.json" 2>/dev/null || true
            count=$((count + 1))
        done
        echo "[VERIFIED] Reverted ScreamAPI cleanly in $game_dir ($count library(s) restored)."
        return 0
    fi

    local ac_hits=""
    if ac_hits=$(_epic_detect_anticheat "$game_dir"); then
        if [ "$force_ac" = false ]; then
            local first_hit="${ac_hits%%$'\n'*}"
            echo "[HARD-STOP] Anti-Cheat signature detected ($first_hit) — refusing ScreamAPI injection to protect account. Pass --force to override." >&2
            return 1
        fi
        echo "[WARN] Anti-Cheat signature detected, proceeding by explicit --force override." >&2
    fi

    local -a targets=() templates=()
    local dll arch tpl bak=""
    while IFS= read -r dll; do
        [ -f "$dll" ] || continue
        case "${dll##*/}" in
            EOSSDK-Win64-Shipping.dll) arch="x64" ;;
            EOSSDK-Win32-Shipping.dll) arch="x86" ;;
            *) continue ;;
        esac
        tpl=$(_screamapi_resolve_proxy_dll "$arch") || {
            echo "[ERROR] ScreamAPI proxy template ($arch) not found. Run 'gamectl setup-screamapi' first." >&2
            return 1
        }
        bak="${dll%.dll}_o.dll"
        if [ ! -e "$bak" ] && [ ! -L "$bak" ] && cmp -s -- "$tpl" "$dll"; then
            echo "[ERROR] Refusing ScreamAPI inject: $dll already matches proxy template without ${bak##*/} (prevents infinite recursion)." >&2
            return 1
        fi
        targets+=("$dll")
        templates+=("$tpl")
    done < <(find "$game_dir" -maxdepth 5 \
        \( -name "pfx" -o -name ".git" -o -name "saves" -o -name ".save_snapshots" \) -prune -o \
        \( -name "EOSSDK-Win64-Shipping.dll" -o -name "EOSSDK-Win32-Shipping.dll" \) -print 2>/dev/null | sort)

    if [ "${#targets[@]}" -eq 0 ]; then
        echo "[ERROR] No EOSSDK-Win*-Shipping.dll found under $game_dir." >&2
        return 1
    fi

    if [ "$dry_run" = true ]; then
        echo "[INFO] [DRY-RUN] Would inject ScreamAPI into ${#targets[@]} EOSSDK library(s) in $game_dir."
        return 0
    fi

    local -a created_baks=() created_cfgs=()
    _rollback_screamapi() {
        local rb rc
        for rb in "${created_baks[@]}"; do [ -f "$rb" ] && mv -fT -- "$rb" "${rb%_o.dll}.dll" 2>/dev/null || true; done
        for rc in "${created_cfgs[@]}"; do rm -f -- "$rc" 2>/dev/null || true; done
    }
    local idx=0 staged="" cfg_path=""
    for idx in "${!targets[@]}"; do
        dll="${targets[$idx]}"; tpl="${templates[$idx]}"; bak="${dll%.dll}_o.dll"
        if [ ! -e "$bak" ] && [ ! -L "$bak" ]; then
            staged=$(mktemp "${bak}.tmp.XXXXXX") || { _rollback_screamapi; unset -f _rollback_screamapi; return 1; }
            if ! cp -a -- "$dll" "$staged" || ! mv -nT -- "$staged" "$bak"; then
                rm -f -- "$staged" 2>/dev/null || true; _rollback_screamapi; unset -f _rollback_screamapi; return 1
            fi
            created_baks+=("$bak")
        fi
        staged=$(mktemp "${dll}.gamectl.XXXXXX") || { _rollback_screamapi; unset -f _rollback_screamapi; return 1; }
        if ! cp -- "$tpl" "$staged" || ! cmp -s -- "$tpl" "$staged" || ! mv -fT -- "$staged" "$dll"; then
            rm -f -- "$staged" 2>/dev/null || true
            echo "[ERROR] Failed to stage ScreamAPI proxy into $dll" >&2
            _rollback_screamapi; unset -f _rollback_screamapi; return 1
        fi
        cfg_path="$(dirname "$dll")/ScreamAPI.json"
        if [ ! -f "$cfg_path" ]; then
            _screamapi_write_default_config "$cfg_path" || { _rollback_screamapi; unset -f _rollback_screamapi; return 1; }
            created_cfgs+=("$cfg_path")
        fi
    done
    unset -f _rollback_screamapi

    echo "[VERIFIED] ScreamAPI injected into ${#targets[@]} EOSSDK library(s) in $game_dir."
    return 0
}
