# ==============================================================================
# gamectl & game - Bash Completion Script
# ==============================================================================

_gamectl_completions() {
    local cur prev words cword
    if declare -F _init_completion >/dev/null 2>&1; then
        _init_completion || return
    else
        COMPREPLY=()
        cur="${COMP_WORDS[COMP_CWORD]}"
        prev="${COMP_WORDS[COMP_CWORD-1]}"
        words=("${COMP_WORDS[@]}")
        cword=$COMP_CWORD
    fi

    local commands="menu dashboard tui --tui --legacy-tui legacy-tui --fzf dashboard-fzf store-hub storehub library list-ui config configure doctor audit stores gog install-gog gog-install import gog-import epic amazon auth search-stores search_stores launch run configure-wrappers set-id set-id-interactive generate-steamid get-gamescope-args get-resolution get-steam-root get-steam-libraries steam-libs download downloads download-status entitle adopt-steam unlock inject fetch-dlc sync-steam ensure-downloader detect-gpu check-scope check-sandbox list list-formatted search logs fix-check check-fix fix-install install-fix apply-fix fix-revert revert-fix restart-steam reload-steam fetch-manifest manifest deploy-manifest deploy-sls harvest-dlc dlc-manifests fetch-dlc-manifests login-luatools auth-luatools auth-status luatools-status detect-steamstub steamstub check-stub unpack-stub unpack steamless setup-gbe gbe-setup gbe-install install-gbe setup-screamapi screamapi-setup install-screamapi setup-runtime runtime-setup install-runtime backup backup-save restore restore-save sync sync-remote sync-companion sync-tuf sync-pull pull-remote pull-companion pull-tuf lan-pull mesh-pull lan-share mesh-share peers mod-overrides onlinefix onlinefix-setup detect-overrides dll-overrides proton-list proton-install proton-remove pfx prefix pause resume toggle-pause live trainer protondb pdb make-desktop desktop-entry fetch-art fetch-artwork get-art get-steam-grid add-to-steam add-steam get-steam-shortcuts --help --version -h -v --list --list-formatted --search --logs --sync --sync-pull --backup --restore --download --downloads --download-status --inject --fetch-dlc --sync-steam --dashboard --preview --preview-dashboard --preview-search --preview-download"
    local download_opts="--raw --inject-only --all --foreground -f --standalone --sls --source --os --allow-dlc --no-lan"
    local inject_opts="--all --no-sync"
    local launch_opts="--hud --no-hud --mangohud --no-mangohud --gamemode --no-gamemode --gamescope --no-gamescope --fsr --no-fsr --glthread --no-glthread --scope --no-scope --prime --no-prime --sandbox --no-sandbox"
    local set_id_opts="--broadcast --global"

    _complete_path() {
        if declare -F _filedir >/dev/null 2>&1; then
            _filedir -d 2>/dev/null || _filedir
        else
            local matches=()
            mapfile -t matches < <(compgen -d -- "$cur")
            if [ ${#matches[@]} -eq 0 ]; then
                mapfile -t matches < <(compgen -f -- "$cur")
            fi
            COMPREPLY=("${matches[@]}")
        fi
    }

    # Complete top-level subcommands
    if [ "$cword" -eq 1 ]; then
        COMPREPLY=( $(compgen -W "$commands" -- "$cur") )
        return 0
    fi

    # Subcommand-specific completions
    local subcmd="${words[1]}"
    case "$subcmd" in
        launch|run|--launch)
            if [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "$launch_opts" -- "$cur") )
            else
                _complete_path
            fi
            return 0
            ;;
        configure-wrappers|set-id-interactive|backup|backup-save|--backup|fetch-art|fetch-artwork|get-art|make-desktop|desktop-entry|add-to-steam|add-steam|shortcut-steam|mod-overrides|onlinefix|onlinefix-setup|detect-overrides|dll-overrides)
            _complete_path
            return 0
            ;;
        detect-steamstub|steamstub|check-stub|unpack-stub|unpack|steamless)
            _complete_path
            return 0
            ;;
        restore|restore-save|--restore)
            if [ "$cword" -eq 2 ]; then
                _complete_path
            elif [ "$cword" -eq 3 ]; then
                COMPREPLY=( $(compgen -W "1 2 3" -- "$cur") )
            fi
            return 0
            ;;
        sync|--sync|sync-remote|sync-companion|sync-tuf|sync-pull|--sync-pull|pull-remote|pull-companion|pull-tuf)
            if [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "--dry-run -n" -- "$cur") )
            else
                _complete_path
            fi
            return 0
            ;;
        lan-pull|mesh-pull|lan-share|mesh-share)
            if [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "--manifest-only -m --target -d --peer -p --with-pfx --dry-run -n --help -h" -- "$cur") )
            elif [ "$prev" = "--target" ] || [ "$prev" = "-d" ]; then
                _complete_path
            elif [ "$subcmd" = "lan-share" ] || [ "$subcmd" = "mesh-share" ]; then
                _complete_path
            fi
            return 0
            ;;
        peers)
            if [ "$cword" -eq 2 ]; then
                COMPREPLY=( $(compgen -W "list add remove --help" -- "$cur") )
            fi
            return 0
            ;;
        pfx|prefix)
            if [ "$cword" -eq 2 ]; then
                _complete_path
            elif [ "$cword" -eq 3 ]; then
                COMPREPLY=( $(compgen -W "winecfg regedit cmd run shell kill clean winetricks" -- "$cur") )
            elif [ "${words[3]:-}" = "run" ] && [ "$cword" -ge 4 ]; then
                _complete_path
            elif [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "--dry-run -n" -- "$cur") )
            fi
            return 0
            ;;
        pause|resume|toggle-pause)
            if [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "--dry-run -n --help -h" -- "$cur") )
            else
                _complete_path
            fi
            return 0
            ;;
        live)
            if [ "$cword" -eq 2 ]; then
                COMPREPLY=( $(compgen -W "pause resume toggle-pause stop kill status attach --help" -- "$cur") )
            elif [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "--force -f --dry-run -n --help -h" -- "$cur") )
            elif [ "${words[2]:-}" = "attach" ] && [ "$cword" -eq 4 ]; then
                COMPREPLY=( $(compgen -W "scanmem pince ceserver" -- "$cur") )
            else
                _complete_path
            fi
            return 0
            ;;
        trainer)
            if [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "--force -f --dry-run -n --help -h" -- "$cur") )
            else
                _complete_path
            fi
            return 0
            ;;
        fix-revert|revert-fix)
            if [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "--dry-run -n" -- "$cur") )
            else
                _complete_path
            fi
            return 0
            ;;
        fix-install|install-fix|apply-fix)
            if [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "--type --fix-id --yes -y --restart" -- "$cur") )
            elif [ "$prev" = "--type" ]; then
                COMPREPLY=( $(compgen -W "online generic voices38 all" -- "$cur") )
            elif [ "$cword" -eq 3 ]; then
                _complete_path
            fi
            return 0
            ;;
        setup-gbe|gbe-setup|gbe-install|install-gbe)
            if [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "--yes -y --force -f --linux-only --win-only --dest" -- "$cur") )
            fi
            return 0
            ;;
        setup-screamapi|screamapi-setup|install-screamapi)
            if [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "--source --sha256 --dest --force -f --dry-run -n --yes -y --help -h" -- "$cur") )
            elif [ "$prev" = "--source" ] || [ "$prev" = "--dest" ]; then
                _complete_path
            fi
            return 0
            ;;
        setup-runtime|runtime-setup|install-runtime)
            if [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "--yes -y --force -f --dry-run --source --sha256 --dest --help -h" -- "$cur") )
            fi
            return 0
            ;;
        fetch-manifest|manifest|harvest-dlc|dlc-manifests|fetch-dlc-manifests)
            if [ "$prev" = "--source" ] || [ "$cword" -eq 4 ]; then
                COMPREPLY=( $(compgen -W "auto ryuu sushi luatools" -- "$cur") )
            elif [ "$cword" -eq 3 ]; then
                _complete_path
            fi
            return 0
            ;;
        set-id)
            if [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "$set_id_opts" -- "$cur") )
            elif [ "$cword" -eq 3 ] && [[ "$cur" == a* || "$cur" == r* ]]; then
                COMPREPLY=( $(compgen -W "auto random" -- "$cur") )
            else
                _complete_path
            fi
            return 0
            ;;
        download|--download)
            if [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "$download_opts" -- "$cur") )
            elif [ "$prev" = "--source" ]; then
                COMPREPLY=( $(compgen -W "auto ryuu sushi luatools" -- "$cur") )
            elif [ "$prev" = "--os" ]; then
                COMPREPLY=( $(compgen -W "linux windows macos all" -- "$cur") )
            elif [ "$cword" -eq 3 ]; then
                _complete_path
            fi
            return 0
            ;;
        inject|--inject)
            if [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "$inject_opts" -- "$cur") )
            else
                _complete_path
            fi
            return 0
            ;;
        fetch-dlc|--fetch-dlc)
            _complete_path
            return 0
            ;;
        sync-steam|--sync-steam)
            if [ "$cword" -eq 4 ]; then
                _complete_path
            fi
            return 0
            ;;
        stores|store)
            if [ "$cword" -eq 2 ]; then
                COMPREPLY=( $(compgen -W "list status" -- "$cur") )
            fi
            return 0
            ;;
        gog)
            if [ "$cword" -eq 2 ]; then
                COMPREPLY=( $(compgen -W "status auth auth-url list free claim autoclaim watch schedule search info download sync install-offline --help" -- "$cur") )
            elif [ "${words[2]:-}" = "free" ] && [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "--status --json --refresh -r --include-demos --include-mods --no-auth --unclaimed-only --help -h" -- "$cur") )
            elif { [ "${words[2]:-}" = "claim" ] || [ "${words[2]:-}" = "autoclaim" ]; } && [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "--dry-run -n --print-url --refresh -r --no-browser --no-auth --all-free --open-all --limit --runner --help -h" -- "$cur") )
            elif [ "${words[2]:-}" = "claim" ] || [ "${words[2]:-}" = "autoclaim" ]; then
                [ "$prev" = "--runner" ] && COMPREPLY=( $(compgen -W "auto browser external" -- "$cur") )
            elif [ "${words[2]:-}" = "watch" ] && [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "--notify --no-notify --webhook --autoclaim --dry-run -n --refresh -r --reset-state --help -h" -- "$cur") )
            elif [ "${words[2]:-}" = "schedule" ]; then
                if [ "$cword" -eq 3 ]; then
                    COMPREPLY=( $(compgen -W "install remove status --help" -- "$cur") )
                elif [[ "$cur" == -* ]]; then
                    COMPREPLY=( $(compgen -W "--on-calendar --autoclaim --webhook --dry-run -n --help -h" -- "$cur") )
                fi
            elif [ "$cword" -ge 4 ]; then
                _complete_path
            fi
            return 0
            ;;
        install-gog|gog-install|import|gog-import)
            if [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "--title --no-prefix --dry-run -n --help -h" -- "$cur") )
            else
                _complete_path
            fi
            return 0
            ;;
        epic)
            if [ "$cword" -eq 2 ]; then
                COMPREPLY=( $(compgen -W "status auth list free claim autoclaim watch schedule search download sync launch screamapi --help" -- "$cur") )
            elif [ "${words[2]:-}" = "free" ] && [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "--status --json --refresh -r --no-auth --unclaimed-only --help -h" -- "$cur") )
            elif { [ "${words[2]:-}" = "claim" ] || [ "${words[2]:-}" = "autoclaim" ]; } && [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "--dry-run -n --print-url --refresh -r --no-browser --no-auth --runner --help -h" -- "$cur") )
            elif [ "${words[2]:-}" = "claim" ] || [ "${words[2]:-}" = "autoclaim" ]; then
                [ "$prev" = "--runner" ] && COMPREPLY=( $(compgen -W "auto browser external" -- "$cur") )
            elif [ "${words[2]:-}" = "watch" ] && [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "--notify --no-notify --webhook --autoclaim --dry-run -n --refresh -r --reset-state --help -h" -- "$cur") )
            elif [ "${words[2]:-}" = "schedule" ]; then
                if [ "$cword" -eq 3 ]; then
                    COMPREPLY=( $(compgen -W "install remove status --help" -- "$cur") )
                elif [[ "$cur" == -* ]]; then
                    COMPREPLY=( $(compgen -W "--on-calendar --autoclaim --webhook --dry-run -n --help -h" -- "$cur") )
                fi
            elif [ "${words[2]:-}" = "screamapi" ] && [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "--revert --dry-run -n --force -f --help -h" -- "$cur") )
            elif [ "$cword" -ge 3 ]; then
                _complete_path
            fi
            return 0
            ;;
        amazon)
            if [ "$cword" -eq 2 ]; then
                COMPREPLY=( $(compgen -W "status auth search download sync --help" -- "$cur") )
            elif [ "$cword" -ge 4 ]; then
                _complete_path
            fi
            return 0
            ;;
        auth)
            if [ "$cword" -eq 2 ]; then
                COMPREPLY=( $(compgen -W "status gog epic amazon luatools --help" -- "$cur") )
            fi
            return 0
            ;;
        search-stores|search_stores)
            if [ "$prev" = "--store" ]; then
                COMPREPLY=( $(compgen -W "all steam gog epic amazon" -- "$cur") )
            elif [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "--store --help" -- "$cur") )
            fi
            return 0
            ;;
        proton-remove)
            if [[ "$cur" == -* ]]; then
                COMPREPLY=( $(compgen -W "--yes -y" -- "$cur") )
            fi
            return 0
            ;;
        *)
            ;;
    esac
}

complete -F _gamectl_completions gamectl
complete -F _gamectl_completions game
