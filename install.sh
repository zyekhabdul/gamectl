#!/usr/bin/env bash
# ==============================================================================
# gamectl - Turnkey Installer (Local Repository & Piped Web Execution)
# ==============================================================================
# Usage:
#   Local Clone:    ./install.sh [--dry-run] [--force]
#   Piped Remote:   curl -fsSL https://raw.githubusercontent.com/zyekhabdul/gamectl/main/install.sh | bash
#   Piped Dry-Run:  curl -fsSL https://raw.githubusercontent.com/zyekhabdul/gamectl/main/install.sh | bash -s -- --dry-run
# ==============================================================================
set -euo pipefail

BIN_DIR="$HOME/.local/bin"
CONFIG_DIR="$HOME/.config/gamectl"
COMPLETION_DIR="$HOME/.local/share/bash-completion/completions"
APP_DIR="$HOME/.local/share/applications"

REPO_RAW_URL="${GAMECTL_RAW_URL:-https://raw.githubusercontent.com/zyekhabdul/gamectl/main}"
RELEASE_BASE_URL="${GAMECTL_RELEASE_URL:-https://github.com/zyekhabdul/gamectl/releases/latest/download}"

DRY_RUN=false
FORCE=false

while [ $# -gt 0 ]; do
    case "$1" in
        --dry-run|-n)
            DRY_RUN=true
            shift
            ;;
        --force|-f)
            FORCE=true
            shift
            ;;
        --help|-h)
            echo "Usage: install.sh [OPTIONS]"
            echo
            echo "Options:"
            echo "  --dry-run, -n   Simulate installation without modifying the system"
            echo "  --force, -f     Overwrite existing configuration templates and binaries"
            echo "  --help, -h      Show this help documentation"
            exit 0
            ;;
        *)
            echo "[WARN] Unknown argument: $1"
            shift
            ;;
    esac
done

if [ "$DRY_RUN" = true ]; then
    echo "[INFO] Running gamectl installer in DRY-RUN mode (Simulation only)."
fi

# Detect local repository execution vs piped remote execution
SCRIPT_SOURCE="${BASH_SOURCE[0]:-}"
IS_LOCAL=false
SRC_DIR=""
SRC_BIN=""
SRC_DEPOT_DL=""

if [ -n "$SCRIPT_SOURCE" ] && [ "$SCRIPT_SOURCE" != "bash" ] && [ -f "$SCRIPT_SOURCE" ]; then
    SRC_DIR="$(cd "$(dirname "$SCRIPT_SOURCE")" && pwd)"
    if [ -f "$SRC_DIR/bin/gamectl" ] || [ -f "$SRC_DIR/scripts/build.sh" ]; then
        IS_LOCAL=true
        SRC_BIN="$SRC_DIR/bin/gamectl"
        SRC_DEPOT_DL="$SRC_DIR/bin/gamectl-depot-dl"
        SRC_CORE_BIN="$SRC_DIR/bin/gamectl-core"
        SRC_TUI_BIN="$SRC_DIR/bin/gamectl-tui"
    fi
fi

if [ "$IS_LOCAL" = true ]; then
    echo "[INFO] Detected local repository source at: $SRC_DIR"
    if [ -f "$SRC_DIR/scripts/build.sh" ] && [ -d "$SRC_DIR/src" ]; then
        if [ ! -f "$SRC_BIN" ] || ! "$SRC_DIR/scripts/build.sh" --check >/dev/null 2>&1; then
            if [ "$DRY_RUN" = true ]; then
                echo "[INFO] [DRY-RUN] Would compile modular sources into bin/gamectl"
            else
                echo "[INFO] Compiling modular sources into bin/gamectl..."
                "$SRC_DIR/scripts/build.sh"
            fi
        fi
    fi
    if [ -f "$SRC_DIR/scripts/build-depot-dl.sh" ] && [ -d "$SRC_DIR/crates/depot-dl" ]; then
        if [ ! -f "$SRC_DEPOT_DL" ] || ! "$SRC_DIR/scripts/build-depot-dl.sh" --check >/dev/null 2>&1; then
            if [ "$DRY_RUN" = true ]; then
                echo "[INFO] [DRY-RUN] Would compile native depot downloader into bin/gamectl-depot-dl"
            else
                echo "[INFO] Compiling native depot downloader into bin/gamectl-depot-dl..."
                "$SRC_DIR/scripts/build-depot-dl.sh" || true
            fi
        fi
    fi
    if [ -f "$SRC_DIR/scripts/build-core.sh" ] && [ -d "$SRC_DIR/crates/gamectl-core" ]; then
        if [ ! -f "$SRC_CORE_BIN" ] || ! "$SRC_DIR/scripts/build-core.sh" --check >/dev/null 2>&1; then
            if [ "$DRY_RUN" = true ]; then
                echo "[INFO] [DRY-RUN] Would compile MIT native core engine into bin/gamectl-core"
            else
                echo "[INFO] Compiling MIT native core engine into bin/gamectl-core..."
                "$SRC_DIR/scripts/build-core.sh" || true
            fi
        fi
    fi
    if [ -f "$SRC_DIR/scripts/build-tui.sh" ] && [ -d "$SRC_DIR/crates/gamectl-tui" ]; then
        if [ ! -f "$SRC_TUI_BIN" ] || ! "$SRC_DIR/scripts/build-tui.sh" --check >/dev/null 2>&1; then
            if [ "$DRY_RUN" = true ]; then
                echo "[INFO] [DRY-RUN] Would compile native Ratatui cockpit TUI into bin/gamectl-tui"
            else
                echo "[INFO] Compiling native Ratatui cockpit TUI into bin/gamectl-tui..."
                "$SRC_DIR/scripts/build-tui.sh" || true
            fi
        fi
    fi
else
    echo "[INFO] Running turnkey piped web installer (remote endpoint: $REPO_RAW_URL)"
fi

# Audit system dependencies
echo "[INFO] Auditing core system dependencies..."
MISSING_DEPS=()
for cmd in fzf jq curl rsync ssh file zip unzip python3; do
    if ! command -v "$cmd" >/dev/null 2>&1; then
        MISSING_DEPS+=("$cmd")
    fi
done

if [ ${#MISSING_DEPS[@]} -gt 0 ]; then
    echo "[ERROR] Missing required system dependencies: ${MISSING_DEPS[*]}" >&2
    echo "        Please install missing tools via your Linux distribution package manager:" >&2
    echo "        • Arch Linux : sudo pacman -S ${MISSING_DEPS[*]}" >&2
    echo "        • Debian/Ubuntu: sudo apt install ${MISSING_DEPS[*]}" >&2
    echo "        • Fedora     : sudo dnf install ${MISSING_DEPS[*]}" >&2
    if [ "$DRY_RUN" = false ]; then
        exit 1
    fi
else
    echo "[VERIFIED] All core system dependencies found."
fi

# YAML is used only by explicitly requested Steam bridge commands.
if python3 -c "import ruamel.yaml" >/dev/null 2>&1; then
    echo "[INFO] Optional Steam bridge: ruamel.yaml available."
elif python3 -c "import yaml" >/dev/null 2>&1; then
    echo "[INFO] Optional Steam bridge: PyYAML available."
else
    echo "[INFO] Optional Steam bridge YAML engine not installed; standalone operation does not require it."
fi

# Audit Decentralized LAN runtime templates (Goldberg Emulator Fork)
GBE_X64="$HOME/.local/share/gbe-fork/regular/x64/libsteam_api.so"
GBE_X86="$HOME/.local/share/gbe-fork/regular/x86/libsteam_api.so"

GBE_WIN_X64=""
for p in "$HOME/.local/share/gbe-fork/windows/release/regular/x64/steam_api64.dll" \
         "$HOME/.local/share/gbe-fork/windows/regular/x64/steam_api64.dll" \
         "$HOME/.local/share/gbe-fork/regular/x64/steam_api64.dll"; do
    if [ -f "$p" ]; then GBE_WIN_X64="$p"; break; fi
done

GBE_WIN_X86=""
for p in "$HOME/.local/share/gbe-fork/windows/release/regular/x86/steam_api.dll" \
         "$HOME/.local/share/gbe-fork/windows/regular/x86/steam_api.dll" \
         "$HOME/.local/share/gbe-fork/regular/x86/steam_api.dll"; do
    if [ -f "$p" ]; then GBE_WIN_X86="$p"; break; fi
done

if [ -f "$GBE_X64" ]; then
    echo "[VERIFIED] Decentralized LAN runtime Linux x64 detected: $GBE_X64"
else
    echo "[WARN] Decentralized LAN runtime Linux x64 template missing in: $GBE_X64"
    echo "       Run 'gamectl setup-gbe' to automatically provision Goldberg Emulator templates."
fi

if [ -f "$GBE_X86" ]; then
    echo "[VERIFIED] Decentralized LAN runtime Linux x86 detected: $GBE_X86"
fi

if [ -n "$GBE_WIN_X64" ]; then
    echo "[VERIFIED] Decentralized LAN runtime Windows x64 detected: $GBE_WIN_X64"
else
    echo "[WARN] Decentralized LAN runtime Windows x64 template missing (steam_api64.dll)."
    echo "       Run 'gamectl setup-gbe' to automatically provision Goldberg Emulator templates."
fi

if [ -n "$GBE_WIN_X86" ]; then
    echo "[VERIFIED] Decentralized LAN runtime Windows x86 detected: $GBE_WIN_X86"
else
    echo "[WARN] Decentralized LAN runtime Windows x86 template missing (steam_api.dll)."
    echo "       Run 'gamectl setup-gbe' to automatically provision Goldberg Emulator templates."
fi

# Audit Windows compatibility runners (umu-run, GE-Proton, Wine)
RUNNER_INFO=""
if command -v umu-run >/dev/null 2>&1; then
    RUNNER_INFO="umu-run ($(command -v umu-run))"
elif [ -d "$HOME/.local/share/Steam/compatibilitytools.d" ] && find "$HOME/.local/share/Steam/compatibilitytools.d" -mindepth 1 -maxdepth 1 -type d -name "*Proton*" 2>/dev/null | grep -q .; then
    p_name=$(find "$HOME/.local/share/Steam/compatibilitytools.d" -mindepth 1 -maxdepth 1 -type d -name "*Proton*" | head -n 1 | xargs basename)
    RUNNER_INFO="GE-Proton ($p_name)"
elif command -v wine64 >/dev/null 2>&1; then
    RUNNER_INFO="System Wine ($(command -v wine64))"
elif command -v wine >/dev/null 2>&1; then
    RUNNER_INFO="System Wine ($(command -v wine))"
fi

if [ -n "$RUNNER_INFO" ]; then
    echo "[VERIFIED] Windows compatibility runner detected: $RUNNER_INFO"
else
    echo "[WARN] No Windows runner found (umu-run, GE-Proton, or wine)."
    echo "       Install GE-Proton into ~/.local/share/Steam/compatibilitytools.d/ to run Windows games."
fi

# Audit performance and display wrappers
WRAPPER_STATUS=()
command -v gamemoderun >/dev/null 2>&1 && WRAPPER_STATUS+=("gamemode: [READY]") || WRAPPER_STATUS+=("gamemode: [N/A]")
command -v mangohud >/dev/null 2>&1 && WRAPPER_STATUS+=("mangohud: [READY]") || WRAPPER_STATUS+=("mangohud: [N/A]")
command -v gamescope >/dev/null 2>&1 && WRAPPER_STATUS+=("gamescope: [READY]") || WRAPPER_STATUS+=("gamescope: [N/A]")
echo "[INFO] Performance wrappers: ${WRAPPER_STATUS[*]}"

# Scaffold configuration directory and templates
if [ "$DRY_RUN" = true ]; then
    echo "[INFO] [DRY-RUN] Would scaffold user configuration in: $CONFIG_DIR"
else
    mkdir -p "$CONFIG_DIR"

    if [ ! -f "$CONFIG_DIR/wrappers.example" ] || [ "$FORCE" = true ]; then
        DEF_GSCOPE_ARGS="-W 1280 -H 720 -w 1920 -h 1080 -F fsr -f"
        if [ -n "$SRC_BIN" ] && [ -x "$SRC_BIN" ]; then
            D_ARGS=$("$SRC_BIN" get-gamescope-args 2>/dev/null || true)
            [ -n "$D_ARGS" ] && DEF_GSCOPE_ARGS="$D_ARGS"
        fi
        cat <<EOF > "$CONFIG_DIR/wrappers.example"
# ==============================================================================
# gamectl - Default Runtime Performance & Display Wrappers
# ==============================================================================
# Copy this file to 'wrappers' in ~/.config/gamectl/wrappers to enable global defaults.
# Values: 1 (enabled), 0 (disabled)
#
gamemode=0
hud=0
gamescope=0
fsr=0
gamescope_args=$DEF_GSCOPE_ARGS
EOF
        echo "[INFO] Configuration template created: $CONFIG_DIR/wrappers.example"
    fi

    if [ ! -f "$CONFIG_DIR/persona.example" ] || [ "$FORCE" = true ]; then
        cat <<'EOF' > "$CONFIG_DIR/persona.example"
# ==============================================================================
# gamectl - Default LAN Multi-Identity & SteamID Persona
# ==============================================================================
# Copy this file to 'persona' in ~/.config/gamectl/persona to set default gamer tags.
#
account_name=Player
account_steamid=76561198000000001
language=english
# Custom broadcast IP or subnet peers for LAN co-op discovery (comma-separated):
# broadcasts=127.0.0.1,255.255.255.255,192.168.1.50
EOF
        echo "[INFO] Configuration template created: $CONFIG_DIR/persona.example"
    fi

    if [ ! -f "$CONFIG_DIR/libraries.example" ] || [ "$FORCE" = true ]; then
        cat <<'EOF' > "$CONFIG_DIR/libraries.example"
# ==============================================================================
# gamectl - Custom Game Library Directories
# ==============================================================================
# List one game library directory per line.
# Lines beginning with '#' are comments. Tilde (~) expands to \$HOME.
#
# Examples:
# ~/Games
# ~/Downloads/LinuxGames
# /mnt/storage/games/steamapps/common
EOF
        echo "[INFO] Configuration template created: $CONFIG_DIR/libraries.example"
    fi



    if [ ! -f "$CONFIG_DIR/remote_host.example" ] || [ "$FORCE" = true ]; then
        cat <<'EOF' > "$CONFIG_DIR/remote_host.example"
# ==============================================================================
# gamectl - Remote Savegame Sync Host
# ==============================================================================
# Copy this file to 'remote_host' and fill with SSH alias or IP address.
# Used by <Ctrl-S> or 'gamectl --sync' to synchronize portable savegames.
#
# Examples:
# steamdeck
# companion-pc
# 192.168.1.50
EOF
        echo "[INFO] Configuration template created: $CONFIG_DIR/remote_host.example"
    fi
fi

detect_depot_dl_asset() {
    local arch="${GAMECTL_ARCH:-$(uname -m 2>/dev/null || echo unknown)}"
    case "$arch" in
        x86_64|amd64) printf '%s\n' "gamectl-depot-dl-linux-x86_64" ;;
        aarch64|arm64) printf '%s\n' "gamectl-depot-dl-linux-aarch64" ;;
        *) return 1 ;;
    esac
}

detect_core_asset() {
    local arch="${GAMECTL_ARCH:-$(uname -m 2>/dev/null || echo unknown)}"
    case "$arch" in
        x86_64|amd64) printf '%s\n' "gamectl-core-linux-x86_64" ;;
        aarch64|arm64) printf '%s\n' "gamectl-core-linux-aarch64" ;;
        *) return 1 ;;
    esac
}

detect_tui_asset() {
    local arch="${GAMECTL_ARCH:-$(uname -m 2>/dev/null || echo unknown)}"
    case "$arch" in
        x86_64|amd64) printf '%s\n' "gamectl-tui-linux-x86_64" ;;
        aarch64|arm64) printf '%s\n' "gamectl-tui-linux-aarch64" ;;
        *) return 1 ;;
    esac
}

verify_release_sha256() {
    local asset_name="$1" local_file="$2" sums_file="$3"
    [ -s "$sums_file" ] || return 0
    command -v sha256sum >/dev/null 2>&1 || return 0
    local expected actual
    expected=$(awk -v f="$asset_name" '$2 == f || $2 == ("*" f) { print $1; exit }' "$sums_file" 2>/dev/null || true)
    [ -n "$expected" ] || return 0
    actual=$(sha256sum "$local_file" 2>/dev/null | awk '{print $1}')
    [ "$actual" = "$expected" ]
}

install_release_binary() {
    local bin_name="$1" asset_name="$2" label="$3" build_hint="$4" sums_file="$5"
    if [ -z "$asset_name" ]; then
        echo "[WARN] No prebuilt $bin_name release asset for architecture $(uname -m). Clone repo and run $build_hint." >&2
        return 0
    fi
    local candidates=("$asset_name")
    [ "$asset_name" = "${bin_name}-linux-x86_64" ] && candidates+=("$bin_name")
    local bin_tmp dl_ok=false cand
    bin_tmp="$(mktemp "$BIN_DIR/.${bin_name}.tmp.XXXXXX")"
    for cand in "${candidates[@]}"; do
        if curl -fsSL "$RELEASE_BASE_URL/$cand" -o "$bin_tmp" 2>/dev/null; then
            if ! verify_release_sha256 "$cand" "$bin_tmp" "$sums_file"; then
                echo "[ERROR] SHA256 mismatch for $cand from $RELEASE_BASE_URL" >&2
                rm -f "$bin_tmp"
                return 1
            fi
            chmod 0755 "$bin_tmp"
            mv -f "$bin_tmp" "$BIN_DIR/$bin_name"
            echo "[VERIFIED] $label installed ($cand): $BIN_DIR/$bin_name"
            dl_ok=true
            break
        fi
    done
    rm -f "$bin_tmp" 2>/dev/null || true
    if [ "$dl_ok" = false ]; then
        echo "[WARN] Could not fetch prebuilt $bin_name from $RELEASE_BASE_URL; build from source with $build_hint." >&2
    fi
    return 0
}

# Install standalone binary and aliases
if [ "$DRY_RUN" = true ]; then
    echo "[INFO] [DRY-RUN] Would install executable to: $BIN_DIR/gamectl"
    echo "[INFO] [DRY-RUN] Would create shorthand symlink: $BIN_DIR/game -> gamectl"
    if [ "$IS_LOCAL" = true ]; then
        if [ -n "$SRC_DEPOT_DL" ] && [ -f "$SRC_DEPOT_DL" ]; then
            echo "[INFO] [DRY-RUN] Would install native depot downloader to: $BIN_DIR/gamectl-depot-dl"
        fi
        if [ -n "${SRC_CORE_BIN:-}" ] && [ -f "$SRC_CORE_BIN" ]; then
            echo "[INFO] [DRY-RUN] Would install native core engine to: $BIN_DIR/gamectl-core"
        fi
        if [ -n "${SRC_TUI_BIN:-}" ] && [ -f "$SRC_TUI_BIN" ]; then
            echo "[INFO] [DRY-RUN] Would install native Ratatui cockpit TUI to: $BIN_DIR/gamectl-tui"
        fi
    else
        dry_asset="$(detect_depot_dl_asset 2>/dev/null || true)"
        if [ -n "$dry_asset" ]; then
            echo "[INFO] [DRY-RUN] Would download native depot downloader ($dry_asset) to: $BIN_DIR/gamectl-depot-dl"
        else
            echo "[INFO] [DRY-RUN] No prebuilt gamectl-depot-dl asset for host arch; would build from source or skip."
        fi
        dry_core_asset="$(detect_core_asset 2>/dev/null || true)"
        if [ -n "$dry_core_asset" ]; then
            echo "[INFO] [DRY-RUN] Would download native core engine ($dry_core_asset) to: $BIN_DIR/gamectl-core"
        else
            echo "[INFO] [DRY-RUN] No prebuilt gamectl-core asset for host arch; would build from source or skip."
        fi
        dry_tui_asset="$(detect_tui_asset 2>/dev/null || true)"
        if [ -n "$dry_tui_asset" ]; then
            echo "[INFO] [DRY-RUN] Would download native Ratatui cockpit TUI ($dry_tui_asset) to: $BIN_DIR/gamectl-tui"
        else
            echo "[INFO] [DRY-RUN] No prebuilt gamectl-tui asset for host arch; would build from source or skip."
        fi
    fi
else
    mkdir -p "$BIN_DIR"
    if [ "$IS_LOCAL" = true ]; then
        chmod +x "$SRC_BIN"
        ln -sf "$SRC_BIN" "$BIN_DIR/gamectl"
        ln -sf "$SRC_BIN" "$BIN_DIR/game"
        if [ -f "$SRC_DEPOT_DL" ]; then
            chmod +x "$SRC_DEPOT_DL"
            ln -sf "$SRC_DEPOT_DL" "$BIN_DIR/gamectl-depot-dl"
            echo "[VERIFIED] Depot downloader installed: $BIN_DIR/gamectl-depot-dl"
        fi
        if [ -n "${SRC_CORE_BIN:-}" ] && [ -f "$SRC_CORE_BIN" ]; then
            chmod +x "$SRC_CORE_BIN"
            ln -sf "$SRC_CORE_BIN" "$BIN_DIR/gamectl-core"
            echo "[VERIFIED] Native core engine installed: $BIN_DIR/gamectl-core"
        fi
        if [ -n "${SRC_TUI_BIN:-}" ] && [ -f "$SRC_TUI_BIN" ]; then
            chmod +x "$SRC_TUI_BIN"
            ln -sf "$SRC_TUI_BIN" "$BIN_DIR/gamectl-tui"
            echo "[VERIFIED] Native Ratatui cockpit TUI installed: $BIN_DIR/gamectl-tui"
        fi
    else
        echo "[INFO] Downloading standalone binary from $REPO_RAW_URL/bin/gamectl..."
        curl -fsSL "$REPO_RAW_URL/bin/gamectl" -o "$BIN_DIR/gamectl"
        chmod +x "$BIN_DIR/gamectl"
        ln -sf "$BIN_DIR/gamectl" "$BIN_DIR/game"
        depot_asset="$(detect_depot_dl_asset 2>/dev/null || true)"
        core_asset="$(detect_core_asset 2>/dev/null || true)"
        tui_asset="$(detect_tui_asset 2>/dev/null || true)"
        sums_tmp="$(mktemp "${TMPDIR:-/tmp}/.gamectl-sums.tmp.XXXXXX")"
        trap 'rm -f "$sums_tmp"' EXIT
        curl -fsSL "$RELEASE_BASE_URL/SHA256SUMS" -o "$sums_tmp" 2>/dev/null || rm -f "$sums_tmp"
        install_release_binary "gamectl-depot-dl" "$depot_asset" "Depot downloader" "./scripts/build-depot-dl.sh" "$sums_tmp"
        install_release_binary "gamectl-core" "$core_asset" "Native core engine" "./scripts/build-core.sh" "$sums_tmp"
        install_release_binary "gamectl-tui" "$tui_asset" "Native Ratatui cockpit TUI" "./scripts/build-tui.sh" "$sums_tmp"
        rm -f "$sums_tmp"
        trap - EXIT
    fi
    echo "[VERIFIED] Binary installed: $BIN_DIR/gamectl (alias: $BIN_DIR/game)"
fi

# Install shell autocompletion
if [ "$DRY_RUN" = true ]; then
    echo "[INFO] [DRY-RUN] Would install bash completion to: $COMPLETION_DIR/gamectl"
else
    mkdir -p "$COMPLETION_DIR"
    if [ "$IS_LOCAL" = true ] && [ -f "$SRC_DIR/completions/gamectl.bash" ]; then
        ln -sf "$SRC_DIR/completions/gamectl.bash" "$COMPLETION_DIR/gamectl"
        ln -sf "$COMPLETION_DIR/gamectl" "$COMPLETION_DIR/game"
    else
        echo "[INFO] Downloading bash completion script..."
        curl -fsSL "$REPO_RAW_URL/completions/gamectl.bash" -o "$COMPLETION_DIR/gamectl"
        ln -sf "$COMPLETION_DIR/gamectl" "$COMPLETION_DIR/game"
    fi
    echo "[VERIFIED] Shell completion installed: $COMPLETION_DIR/gamectl"
fi

# Install desktop application launcher
if [ "$DRY_RUN" = true ]; then
    echo "[INFO] [DRY-RUN] Would install FreeDesktop launcher to: $APP_DIR/gamectl.desktop"
else
    mkdir -p "$APP_DIR"
    if [ "$IS_LOCAL" = true ] && [ -f "$SRC_DIR/gamectl.desktop" ]; then
        cp "$SRC_DIR/gamectl.desktop" "$APP_DIR/gamectl.desktop"
    else
        echo "[INFO] Downloading FreeDesktop launcher entry..."
        curl -fsSL "$REPO_RAW_URL/gamectl.desktop" -o "$APP_DIR/gamectl.desktop"
    fi
    if command -v update-desktop-database >/dev/null 2>&1; then
        update-desktop-database "$APP_DIR" >/dev/null 2>&1 || true
    fi
    echo "[VERIFIED] Desktop application entry installed: $APP_DIR/gamectl.desktop"
fi

# Verify Manifest Harvester & CDN tools
if [ "$DRY_RUN" = false ]; then
    for tool in curl jq zip unzip; do
        command -v "$tool" >/dev/null 2>&1 || echo "[WARN] Harvester dependency '$tool' missing."
    done
fi

# Check PATH
case ":$PATH:" in
    *":$BIN_DIR:"*) ;;
    *)
        echo "[WARN] $BIN_DIR is not in your current PATH environment variable."
        echo "       Add it to ~/.bashrc or ~/.zshrc:"
        echo "       export PATH=\"\$HOME/.local/bin:\$PATH\""
        ;;
esac

echo
if [ "$DRY_RUN" = true ]; then
    echo "[PASS] Dry-run pre-flight check completed successfully with exit code 0."
else
    echo "[PASS] gamectl turnkey installation completed successfully."
    echo "       Launch the interface in your terminal by running 'gamectl' or 'game'."
fi

