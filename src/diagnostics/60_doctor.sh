# System Diagnostics & Health Audit
doctor_audit() {
    local pass_cnt=0 warn_cnt=0 miss_cnt=0

    echo "${UI_BOX}╭─ GAMECTL SYSTEM DIAGNOSTICS & HEALTH AUDIT ─────────────────╮${UI_RST}"
    local os_str="Linux"
    [ -f /etc/os-release ] && os_str=$(grep -E '^PRETTY_NAME=' /etc/os-release | cut -d'=' -f2 | tr -d '"')
    echo "│ ${UI_CYAN}Host OS     ${UI_RST}: ${UI_BOLD}$os_str${UI_RST} ${UI_DIM}($(uname -sr) $(uname -m))${UI_RST}"
    echo "│ ${UI_CYAN}Display     ${UI_RST}: ${WAYLAND_DISPLAY:+Wayland ($WAYLAND_DISPLAY)}${DISPLAY:+ X11 ($DISPLAY)}"
    echo "${UI_BOX}╰─────────────────────────────────────────────────────────────╯${UI_RST}"

    # Layer 1: CLI Fundamental Tools
    echo
    echo "  ${UI_PURPLE}[LAYER 1] Fundamental CLI Tools${UI_RST}"
    local cli_tool
    for cli_tool in fzf jq curl file zip unzip rsync ssh; do
        if command -v "$cli_tool" >/dev/null 2>&1; then
            echo "    • $(printf '%-10s' "$cli_tool") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}($(command -v "$cli_tool"))${UI_RST}"
            pass_cnt=$((pass_cnt + 1))
        else
            echo "    • $(printf '%-10s' "$cli_tool") : ${UI_RED}[MISSING]${UI_RST} Install via distro package manager"
            miss_cnt=$((miss_cnt + 1))
        fi
    done

    local has_7z_bin=""
    for c in 7z 7za 7zr; do
        if command -v "$c" >/dev/null 2>&1; then
            has_7z_bin="$(command -v "$c")"
            break
        fi
    done
    if [ -n "$has_7z_bin" ]; then
        echo "    • $(printf '%-10s' "7z") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}($has_7z_bin)${UI_RST}"
        pass_cnt=$((pass_cnt + 1))
    else
        echo "    • $(printf '%-10s' "7z") : ${UI_AMBER}[WARN]${UI_RST} Optional (Install p7zip/7zip for Windows GBE templates)"
        warn_cnt=$((warn_cnt + 1))
    fi

    # YAML belongs to the optional Steam bridge, not standalone readiness.
    echo
    echo "  ${UI_PURPLE}[LAYER 2] Python Runtime${UI_RST}"
    if command -v python3 >/dev/null 2>&1; then
        echo "    • $(printf '%-10s' "python3") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}($(python3 --version 2>&1))${UI_RST}"
        pass_cnt=$((pass_cnt + 1))
        if python3 -c "import ruamel.yaml" 2>/dev/null; then
            echo "    • $(printf '%-10s' "YAML") : ${UI_DIM}[OPTIONAL]${UI_RST} ruamel.yaml available for explicit Steam bridge commands"
        elif python3 -c "import yaml" 2>/dev/null; then
            echo "    • $(printf '%-10s' "YAML") : ${UI_DIM}[OPTIONAL]${UI_RST} PyYAML available for explicit Steam bridge commands"
        else
            echo "    • $(printf '%-10s' "YAML") : ${UI_DIM}[OPTIONAL]${UI_RST} Not installed; standalone operation does not require YAML"
        fi
    else
        echo "    • $(printf '%-10s' "python3") : ${UI_RED}[MISSING]${UI_RST} Python 3 runtime not found"
        miss_cnt=$((miss_cnt + 1))
    fi

    # Layer 3: GBE Fork Templates
    echo
    echo "  ${UI_PURPLE}[LAYER 3] GBE Fork Binary Templates${UI_RST}"
    local gbe_targets=(
        "Linux x64:linux:x64"
        "Linux x86:linux:x86"
        "Windows x64:windows:x64"
        "Windows x86:windows:x86"
    )
    for gt in "${gbe_targets[@]}"; do
        local g_label="${gt%%:*}"
        local g_rest="${gt#*:}"
        local g_plat="${g_rest%%:*}"
        local g_arch="${g_rest##*:}"
        local g_path
        g_path=$(get_gbe_template "$g_plat" "$g_arch" 2>/dev/null || true)
        if [ -n "$g_path" ] && [ -f "$g_path" ]; then
            echo "    • $(printf '%-11s' "$g_label") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}($g_path)${UI_RST}"
            pass_cnt=$((pass_cnt + 1))
        else
            echo "    • $(printf '%-11s' "$g_label") : ${UI_RED}[MISSING]${UI_RST} Run 'gamectl setup-gbe' to install"
            miss_cnt=$((miss_cnt + 1))
        fi
    done

    # Layer 4: Windows Game Runner
    echo
    echo "  ${UI_PURPLE}[LAYER 4] Windows Game Runners${UI_RST}"
    local r_found=0
    if command -v umu-run >/dev/null 2>&1; then
        echo "    • $(printf '%-10s' "umu-run") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}($(command -v umu-run))${UI_RST}"
        r_found=1
    else
        echo "    • $(printf '%-10s' "umu-run") : ${UI_DIM}[N/A]${UI_RST} (Optional Unified Proton Runner)"
    fi

    local ge_proton=""
    local cdir
    while IFS= read -r cdir; do
        [ -n "$cdir" ] && [ -d "$cdir" ] || continue
        ge_proton=$(find "$cdir" -maxdepth 2 -name "proton" 2>/dev/null | head -n 1 || true)
        [ -n "$ge_proton" ] && break
    done < <(list_runner_dirs)
    if [ -n "$ge_proton" ]; then
        echo "    • $(printf '%-10s' "GE-Proton") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}($ge_proton)${UI_RST}"
        r_found=1
    else
        echo "    • $(printf '%-10s' "GE-Proton") : ${UI_DIM}[N/A]${UI_RST} (In gamectl/runners/ or compatibilitytools.d/)"
    fi

    if command -v wine >/dev/null 2>&1; then
        echo "    • $(printf '%-10s' "Wine") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}($(wine --version 2>/dev/null || echo 'wine'))${UI_RST}"
        r_found=1
    else
        echo "    • $(printf '%-10s' "Wine") : ${UI_DIM}[N/A]${UI_RST} (System Wine fallback)"
    fi

    if [ "$r_found" -eq 1 ]; then
        pass_cnt=$((pass_cnt + 1))
    else
        echo "    • ${UI_AMBER}[WARN] No Windows runners detected. Only Native Linux games can launch.${UI_RST}"
        warn_cnt=$((warn_cnt + 1))
    fi

    local standalone_rt_dir="" active_rt_run=""
    standalone_rt_dir="$(get_standalone_runtime_dir 2>/dev/null || true)"
    active_rt_run="$(find_steam_runtime_run "" 2>/dev/null || true)"
    if [ -n "$standalone_rt_dir" ] && [ -x "$standalone_rt_dir/run.sh" ]; then
        echo "    • $(printf '%-10s' "Native RT") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}(Standalone: $standalone_rt_dir/run.sh)${UI_RST}"
        pass_cnt=$((pass_cnt + 1))
    elif [ -n "$active_rt_run" ]; then
        echo "    • $(printf '%-10s' "Native RT") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}(Steam fallback: $active_rt_run; run 'gamectl setup-runtime' for standalone)${UI_RST}"
        pass_cnt=$((pass_cnt + 1))
    else
        echo "    • $(printf '%-10s' "Native RT") : ${UI_AMBER}[WARN]${UI_RST} Not provisioned for legacy 32-bit/native games (Run 'gamectl setup-runtime')"
        warn_cnt=$((warn_cnt + 1))
    fi

    # Layer 5: Performance & Display Wrappers
    echo
    echo "  ${UI_PURPLE}[LAYER 5] Performance & Display Wrappers${UI_RST}"
    for w_tool in "gamemoderun:GameMode" "mangohud:MangoHud" "gamescope:Gamescope"; do
        local wt_cmd="${w_tool%%:*}"
        local wt_name="${w_tool##*:}"
        if command -v "$wt_cmd" >/dev/null 2>&1; then
            echo "    • $(printf '%-10s' "$wt_name") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}($(command -v "$wt_cmd"))${UI_RST}"
            pass_cnt=$((pass_cnt + 1))
        else
            echo "    • $(printf '%-10s' "$wt_name") : ${UI_DIM}[OFF]${UI_RST} Not installed ($wt_cmd missing)"
            warn_cnt=$((warn_cnt + 1))
        fi
    done

    # Layer 6: Manifest Harvester & CDN Providers
    echo
    echo "  ${UI_PURPLE}[LAYER 6] Manifest Harvester & CDN Providers${UI_RST}"
    local harvest_ok=1
    command -v curl >/dev/null 2>&1 || harvest_ok=0
    command -v jq >/dev/null 2>&1 || harvest_ok=0
    command -v zip >/dev/null 2>&1 || harvest_ok=0
    command -v unzip >/dev/null 2>&1 || harvest_ok=0
    if [ "$harvest_ok" -eq 1 ]; then
        echo "    • $(printf '%-18s' "Harvester") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}(curl, jq, zip, unzip)${UI_RST}"
        pass_cnt=$((pass_cnt + 1))
    else
        echo "    • $(printf '%-18s' "Harvester") : ${UI_RED}[MISSING]${UI_RST} curl, jq, zip, or unzip not found"
        miss_cnt=$((miss_cnt + 1))
    fi

    local dl_bin
    dl_bin="$(resolve_depot_dl_bin 2>/dev/null || true)"
    if [ -n "$dl_bin" ] && [ -x "$dl_bin" ]; then
        echo "    • $(printf '%-18s' "Depot Downloader") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}($dl_bin)${UI_RST}"
        pass_cnt=$((pass_cnt + 1))
    else
        echo "    • $(printf '%-18s' "Depot Downloader") : ${UI_AMBER}[WARN]${UI_RST} Standalone Rust downloader not compiled (Run 'make build-depot-dl')"
        warn_cnt=$((warn_cnt + 1))
    fi

    local gog_native_bin=""
    declare -F resolve_gamectl_core_bin >/dev/null 2>&1 && gog_native_bin="$(resolve_gamectl_core_bin 2>/dev/null || true)"
    if command -v gogdl >/dev/null 2>&1; then
        echo "    • $(printf '%-18s' "GOG Store CLI") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}($(command -v gogdl))${UI_RST}"
        pass_cnt=$((pass_cnt + 1))
    elif command -v lgogdownloader >/dev/null 2>&1; then
        echo "    • $(printf '%-18s' "GOG Store CLI") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}($(command -v lgogdownloader))${UI_RST}"
        pass_cnt=$((pass_cnt + 1))
    elif [ -n "$gog_native_bin" ] && [ -x "$gog_native_bin" ]; then
        echo "    • $(printf '%-18s' "GOG Store CLI") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}(native: $gog_native_bin)${UI_RST}"
        pass_cnt=$((pass_cnt + 1))
    else
        echo "    • $(printf '%-18s' "GOG Store CLI") : ${UI_DIM}[OPT]${UI_RST} Optional (Build gamectl-core or install gogdl or lgogdownloader for GOG support)"
    fi

    if command -v innoextract >/dev/null 2>&1; then
        echo "    • $(printf '%-18s' "GOG Extractor") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}($(command -v innoextract))${UI_RST}"
        pass_cnt=$((pass_cnt + 1))
    else
        echo "    • $(printf '%-18s' "GOG Extractor") : ${UI_DIM}[OPT]${UI_RST} Optional (Install innoextract for offline GOG .exe installers)"
    fi

    local epic_native_bin=""
    declare -F resolve_gamectl_core_bin >/dev/null 2>&1 && epic_native_bin="$(resolve_gamectl_core_bin 2>/dev/null || true)"
    if command -v legendary >/dev/null 2>&1; then
        echo "    • $(printf '%-18s' "Epic Store CLI") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}($(command -v legendary))${UI_RST}"
        pass_cnt=$((pass_cnt + 1))
    elif [ -n "$epic_native_bin" ] && [ -x "$epic_native_bin" ]; then
        echo "    • $(printf '%-18s' "Epic Store CLI") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}(native: $epic_native_bin)${UI_RST}"
        pass_cnt=$((pass_cnt + 1))
    else
        echo "    • $(printf '%-18s' "Epic Store CLI") : ${UI_DIM}[OPT]${UI_RST} Optional (Build gamectl-core or install legendary for Epic Games support)"
    fi

    if command -v nile >/dev/null 2>&1; then
        echo "    • $(printf '%-18s' "Amazon Store CLI") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}($(command -v nile))${UI_RST}"
        pass_cnt=$((pass_cnt + 1))
    else
        echo "    • $(printf '%-18s' "Amazon Store CLI") : ${UI_DIM}[OPT]${UI_RST} Optional (Install nile for Amazon Games support)"
    fi

    # Layer 7: Steam Client & SLSsteam Integration
    echo
    echo "  ${UI_PURPLE}[LAYER 7] Steam Client & Secondary Bridge Integration${UI_RST}"
    local s_root
    s_root="$(get_steam_root 2>/dev/null || true)"
    if [ -n "$s_root" ] && [ -d "$s_root" ]; then
        echo "    • $(printf '%-12s' "Steam Root") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}($s_root)${UI_RST}"
        pass_cnt=$((pass_cnt + 1))
    else
        echo "    • $(printf '%-12s' "Steam Root") : ${UI_DIM}[OPTIONAL]${UI_RST} ${UI_DIM}Steam client not detected (Standalone primary)${UI_RST}"
    fi

    local sls_file="$HOME/.config/SLSsteam/config.yaml"
    if [ -f "$sls_file" ]; then
        echo "    • $(printf '%-12s' "SLSsteam") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}(Secondary bridge active: $sls_file)${UI_RST}"
        pass_cnt=$((pass_cnt + 1))
    else
        echo "    • $(printf '%-12s' "SLSsteam") : ${UI_DIM}[OPTIONAL]${UI_RST} ${UI_DIM}Secondary bridge inactive (Standalone GBE primary)${UI_RST}"
    fi

    # Layer 8: Security Sandboxing & Process Isolation
    echo
    echo "  ${UI_PURPLE}[LAYER 8] Security Sandboxing & Process Isolation${UI_RST}"
    if command -v bwrap >/dev/null 2>&1; then
        echo "    • $(printf '%-18s' "Bubblewrap") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}($(command -v bwrap))${UI_RST}"
        pass_cnt=$((pass_cnt + 1))
    else
        echo "    • $(printf '%-18s' "Bubblewrap") : ${UI_AMBER}[WARN]${UI_RST} bwrap not found in PATH (Rootless sandbox disabled: --sandbox)"
        warn_cnt=$((warn_cnt + 1))
    fi

    if check_systemd_scope_support; then
        echo "    • $(printf '%-18s' "cgroups v2 Scope") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}(systemd-run --user scope active)${UI_RST}"
        pass_cnt=$((pass_cnt + 1))
    else
        echo "    • $(printf '%-18s' "cgroups v2 Scope") : ${UI_AMBER}[WARN]${UI_RST} systemd-run user scope unsupported or inactive"
        warn_cnt=$((warn_cnt + 1))
    fi

    local ptrace_val="unknown"
    declare -F read_ptrace_scope >/dev/null 2>&1 && ptrace_val="$(read_ptrace_scope)"
    case "$ptrace_val" in
        0)
            echo "    • $(printf '%-18s' "Yama ptrace_scope") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}(ptrace_scope=0; unrestricted user ptrace)${UI_RST}"
            pass_cnt=$((pass_cnt + 1))
            ;;
        1)
            echo "    • $(printf '%-18s' "Yama ptrace_scope") : ${UI_DIM}[INFO]${UI_RST} ${UI_DIM}ptrace_scope=1 (parent/child attach supported via gamectl HUD)${UI_RST}"
            ;;
        2|3)
            echo "    • $(printf '%-18s' "Yama ptrace_scope") : ${UI_AMBER}[WARN]${UI_RST} ptrace_scope=$ptrace_val restricts user-level process attach"
            warn_cnt=$((warn_cnt + 1))
            ;;
        *)
            echo "    • $(printf '%-18s' "Yama ptrace_scope") : ${UI_DIM}[INFO]${UI_RST} ${UI_DIM}Yama ptrace_scope unavailable (non-Yama kernel)${UI_RST}"
            ;;
    esac

    local live_found=""
    command -v scanmem >/dev/null 2>&1 && live_found="scanmem"
    { command -v PINCE >/dev/null 2>&1 || command -v pince >/dev/null 2>&1; } && live_found="${live_found:+${live_found}, }PINCE"
    command -v ceserver >/dev/null 2>&1 && live_found="${live_found:+${live_found}, }ceserver"
    if [ -n "$live_found" ]; then
        echo "    • $(printf '%-18s' "Live Tools") : ${UI_GREEN}[READY]${UI_RST} ${UI_DIM}($live_found)${UI_RST}"
        pass_cnt=$((pass_cnt + 1))
    else
        echo "    • $(printf '%-18s' "Live Tools") : ${UI_DIM}[OPT]${UI_RST} Optional (Install scanmem, PINCE, or ceserver for live attach bridge)"
    fi

    # Hardware GPU & Mesa Driver Health
    echo
    echo "  ${UI_PURPLE}[HARDWARE] GPU Controller & Mesa Driver Health${UI_RST}"
    local gpu_line
    gpu_line=$(lspci 2>/dev/null | grep -E "VGA|3D" | head -n 1 | sed -E 's/^[0-9a-f:.]+ (VGA compatible controller|3D controller): //' || true)
    [ -z "$gpu_line" ] && gpu_line="Not detected via lspci"
    echo "    • GPU Controller : ${UI_BOLD}$gpu_line${UI_RST}"
    local vk_cap eff_renderer eff_label
    vk_cap="$(detect_vulkan_capability 2>/dev/null || echo "OPENGL_ONLY")"
    eff_renderer="$(resolve_graphics_renderer "auto" "0" 2>/dev/null || echo "wined3d")"
    if [ "$eff_renderer" = "dxvk" ]; then
        eff_label="DXVK (Vulkan)"
    else
        eff_label="WineD3D (OpenGL)"
    fi

    case "$vk_cap" in
        VULKAN_READY)
            echo "    • Vulkan Stack   : ${UI_GREEN}[READY]${UI_RST} Full Vulkan ICD ($vk_cap) -> Auto Renderer: $eff_label."
            pass_cnt=$((pass_cnt + 1))
            ;;
        VULKAN_LEGACY)
            echo "    • Vulkan Stack   : ${UI_AMBER}[LEGACY]${UI_RST} Incomplete/legacy Vulkan ICD ($vk_cap) -> Auto Renderer: $eff_label."
            warn_cnt=$((warn_cnt + 1))
            ;;
        *)
            echo "    • Vulkan Stack   : ${UI_AMBER}[OPENGL_ONLY]${UI_RST} No usable Vulkan ICD ($vk_cap) -> Auto Renderer: $eff_label."
            warn_cnt=$((warn_cnt + 1))
            ;;
    esac

    if is_haswell_gpu; then
        echo "    • Driver Safety  : ${UI_ICE}Mesa GL Threading is disabled by default on Haswell to prevent FNA/XNA asset decompression crashes.${UI_RST}"
    fi

    local lib32_gl="" ldconfig_bin=""
    if command -v ldconfig >/dev/null 2>&1; then
        ldconfig_bin=$(command -v ldconfig)
    elif [ -x /sbin/ldconfig ]; then
        ldconfig_bin="/sbin/ldconfig"
    elif [ -x /usr/sbin/ldconfig ]; then
        ldconfig_bin="/usr/sbin/ldconfig"
    fi
    if [ -n "$ldconfig_bin" ]; then
        lib32_gl=$("$ldconfig_bin" -p 2>/dev/null | awk '/^[[:space:]]*libGL\.so\.1[[:space:]]*\(libc6/ && !/x86-64|AArch64|64bit/ { sub(/^.*=>[[:space:]]*/, ""); print; exit }' || true)
    fi
    if [ -z "$lib32_gl" ]; then
        if [ -e "/usr/lib32/libGL.so.1" ]; then
            lib32_gl="/usr/lib32/libGL.so.1"
        elif [ -e "/usr/lib/i386-linux-gnu/libGL.so.1" ]; then
            lib32_gl="/usr/lib/i386-linux-gnu/libGL.so.1"
        elif [ -e "/usr/lib/libGL.so.1" ] && file -L "/usr/lib/libGL.so.1" 2>/dev/null | grep -q "32-bit"; then
            lib32_gl="/usr/lib/libGL.so.1 (32-bit)"
        fi
    fi
    if [ -n "$lib32_gl" ]; then
        echo "    • Multilib 32-bit: ${UI_GREEN}[READY]${UI_RST} 32-bit OpenGL runtime detected ($lib32_gl)."
        pass_cnt=$((pass_cnt + 1))
    else
        echo "    • Multilib 32-bit: ${UI_AMBER}[WARN]${UI_RST} 32-bit libGL.so.1 missing; PE32/32-bit Windows games may fail silently."
        warn_cnt=$((warn_cnt + 1))
    fi

    local dgpu_vend
    dgpu_vend="$(detect_dgpu_vendor 2>/dev/null || echo "none")"
    if [ "$dgpu_vend" != "none" ]; then
        echo "    • Hybrid dGPU    : ${UI_GREEN}[READY]${UI_RST} Discrete GPU detected ($dgpu_vend). PRIME offload available (--prime)."
        pass_cnt=$((pass_cnt + 1))
    else
        echo "    • Hybrid dGPU    : ${UI_DIM}[N/A]${UI_RST} No discrete secondary GPU detected (single GPU topology)."
    fi

    echo
    echo "${UI_BOX}╭─ DIAGNOSTIC AUDIT SUMMARY ──────────────────────────────────╮${UI_RST}"
    echo "│ ${UI_GREEN}Passed: $pass_cnt${UI_RST}  •  ${UI_AMBER}Warnings: $warn_cnt${UI_RST}  •  ${UI_RED}Missing: $miss_cnt${UI_RST}"
    if [ "$miss_cnt" -eq 0 ] && [ "$warn_cnt" -eq 0 ]; then
        echo "│ System Status: ${UI_GREEN}[READY] 100% optimal for sovereign offline gaming.${UI_RST}"
    elif [ "$miss_cnt" -eq 0 ]; then
        echo "│ System Status: ${UI_GREEN}[READY] Core dependencies satisfied. Review warnings above.${UI_RST}"
    else
        echo "│ System Status: ${UI_AMBER}[WARN] Essential dependencies missing. Install missing tools.${UI_RST}"
    fi
    echo "${UI_BOX}╰─────────────────────────────────────────────────────────────╯${UI_RST}"

    return $(( miss_cnt > 0 ? 1 : 0 ))
}

# Query ProtonDB community compatibility tier and rating (Chunk 5)
query_protondb() {
    local target="${1:-}"

    if [ -z "$target" ]; then
        echo "Usage: gamectl protondb <appid|game_dir>" >&2
        return 1
    fi

    local appid=""
    if [[ "$target" =~ ^[0-9]+$ ]]; then
        appid="$target"
    elif [ -d "$target" ]; then
        appid="$(resolve_game_appid "$target")"
        if [ -z "$appid" ]; then
            local base_dir
            base_dir="$(basename "$target")"
            local parent_apps
            parent_apps="$(dirname "$target")"
            if [ "$(basename "$parent_apps")" = "common" ]; then
                local steamapps_dir
                steamapps_dir="$(dirname "$parent_apps")"
                local acf
                for acf in "$steamapps_dir"/appmanifest_*.acf; do
                    [ -f "$acf" ] || continue
                    local installdir
                    installdir=$(grep -E '^\s*"installdir"' "$acf" | head -n 1 | sed -E 's/.*"installdir"[[:space:]]+"([^"]+)".*/\1/')
                    if [ "$installdir" = "$base_dir" ]; then
                        appid=$(grep -E '^\s*"appid"' "$acf" | head -n 1 | sed -E 's/.*"appid"[[:space:]]+"([0-9]+)".*/\1/')
                        break
                    fi
                done
            fi
        fi
    fi

    if [ -z "$appid" ] || [[ ! "$appid" =~ ^[0-9]+$ ]]; then
        echo "[ERROR] Invalid AppID or game directory lacks steam_appid.txt: $target" >&2
        return 1
    fi

    echo "${UI_BOX}╭─ PROTONDB COMPATIBILITY REPORT ─────────────────────────────╮${UI_RST}"
    echo "│ ${UI_CYAN}Target AppID${UI_RST}  : ${UI_BOLD}$appid${UI_RST}"

    local pdb=""
    pdb=$(fetch_cached_json "https://www.protondb.com/api/v1/reports/summaries/${appid}.json" "protondb_${appid}" 3600 2>/dev/null || true)

    if [ -n "$pdb" ] && [ "$pdb" != "null" ] && echo "$pdb" | jq . >/dev/null 2>&1; then
        local tier score conf trending
        tier=$(echo "$pdb" | jq -r ".tier // \"Unknown\"" 2>/dev/null)
        score=$(echo "$pdb" | jq -r ".score // \"-\"" 2>/dev/null)
        conf=$(echo "$pdb" | jq -r ".confidence // \"-\"" 2>/dev/null)
        trending=$(echo "$pdb" | jq -r ".trendingTier // \"-\"" 2>/dev/null)

        local tier_upper="${tier^^}"
        local c_tier="${UI_GREEN}[$tier_upper]${UI_RST}"
        local recommendation=""

        case "$tier_upper" in
            *PLATINUM*)
                c_tier="${UI_ICE}[PLATINUM]${UI_RST}"
                recommendation="Plug and play. Works flawlessly out of the box without special tweaking."
                ;;
            *GOLD*)
                c_tier="${UI_AMBER}[GOLD]${UI_RST}"
                recommendation="Runs well after minor tweaks (e.g. GE-Proton / DirectX DLL override)."
                ;;
            *SILVER*)
                c_tier="${UI_DIM}[SILVER]${UI_RST}"
                recommendation="Playable with minor issues / requires specific launch options."
                ;;
            *BRONZE*)
                c_tier="${UI_AMBER}[BRONZE]${UI_RST}"
                recommendation="Frequent crashes or graphical glitches. Specific GE-Proton version recommended."
                ;;
            *BORKED*)
                c_tier="${UI_RED}[BORKED]${UI_RST}"
                recommendation="Game currently does not run under Wine/Proton (likely invasive anti-cheat)."
                ;;
            *NATIVE*)
                c_tier="${UI_GREEN}[NATIVE]${UI_RST}"
                recommendation="Native Linux ELF build available without Wine emulation."
                ;;
            *)
                recommendation="Limited community reports. Test with latest GE-Proton release."
                ;;
        esac

        echo "│ ${UI_CYAN}ProtonDB Tier${UI_RST} : $c_tier"
        echo "│ ${UI_CYAN}Rating Score ${UI_RST} : ${UI_BOLD}$score${UI_RST} ${UI_DIM}(Confidence: $conf, Trending: $trending)${UI_RST}"
        echo "│ ${UI_CYAN}Recommendation${UI_RST}: $recommendation"
        echo "${UI_BOX}╰─────────────────────────────────────────────────────────────╯${UI_RST}"
        return 0
    else
        echo "│ ${UI_CYAN}ProtonDB Tier${UI_RST} : ${UI_DIM}[NO REPORTS YET]${UI_RST}"
        echo "│ ${UI_CYAN}Details       ${UI_RST}: No community reports currently recorded for AppID $appid."
        echo "${UI_BOX}╰─────────────────────────────────────────────────────────────╯${UI_RST}"
        return 0
    fi
}

