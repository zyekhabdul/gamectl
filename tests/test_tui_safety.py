#!/usr/bin/env python3
"""Exercise real menu previews and failing fzf processes through a terminal."""
import errno
import fcntl
import json
import os
from pathlib import Path
import pty
import re
import select
import subprocess
import shutil
import signal
import struct
import termios
import tempfile
import time
import unittest
from unittest.mock import patch


ROOT = Path(__file__).resolve().parents[1]


class TuiSafetyTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="gamectl-tui-review-")
        self.addCleanup(self.temp.cleanup)
        self.base = Path(self.temp.name)
        self.marker = self.base / "INJECTION_TRIGGERED"
        self.game = Path(str(self.base / "Player's 測試 game; touch ") +
                         str(self.marker) + "; echo 'test")
        backup = self.game / ".gamectl_fix_backup"
        (backup / "20261112_100000/backup_files").mkdir(parents=True)
        (backup / "latest.json").write_text(json.dumps({
            "timestamp": "20261112_100000", "appid": "105600",
            "fix_title": "SafeFixPreviewReached", "backed_up_count": 1}))
        cache = self.base / "cache/gamectl"
        cache.mkdir(parents=True)
        (cache / "luatools_fixes_105600.json").write_text('{"fixes": []}')
        self.env = dict(os.environ, HOME=str(self.base), SHELL="/bin/sh",
                        TERM="xterm-256color", XDG_CACHE_HOME=str(self.base / "cache"),
                        XDG_RUNTIME_DIR=str(self.base / "runtime"),
                        TEST_ROOT=str(ROOT), TEST_GAME=str(self.game))

    def run_shell(self, script):
        return subprocess.run(["bash", "-c", 'source "$TEST_ROOT/bin/gamectl"\n' + script],
                              env=self.env, capture_output=True, text=True, timeout=10)

    def scripted_fzf(self, responses):
        stub_dir = self.base / "stubs"
        stub_dir.mkdir(exist_ok=True)
        steps_dir = self.base / "fzf-steps"
        if steps_dir.exists():
            shutil.rmtree(steps_dir)
        steps_dir.mkdir()
        for idx, (code, output) in enumerate(responses):
            (steps_dir / f"{idx}.rc").write_text(str(code))
            (steps_dir / f"{idx}.out").write_text(output)
        script = stub_dir / "fzf"
        script.write_text('''#!/usr/bin/env bash
base="$HOME"
counter="$base/fzf-counter"
index=0
[ -f "$counter" ] && index=$(<"$counter")
printf '%s' "$((index + 1))" > "$counter"
cat > "$base/fzf-input"
rc_file="$base/fzf-steps/$index.rc"
out_file="$base/fzf-steps/$index.out"
if [ -f "$rc_file" ]; then
    rc=$(<"$rc_file")
    [ -f "$out_file" ] && cat "$out_file"
    exit "$rc"
fi
exit 130
''')
        script.chmod(0o755)
        (self.base / "fzf-counter").unlink(missing_ok=True)
        self.env["PATH"] = str(stub_dir) + os.pathsep + os.environ["PATH"]

    def test_library_inject_is_offline_and_reports_failure(self):
        row = f"105600\tTest\tSTANDALONE\t{self.game}\tgame.exe\n"
        self.env["TEST_INSTALLED_ROW"] = row
        for code in (0, 23):
            with self.subTest(injection_exit=code):
                self.env["TEST_INJECT_RC"] = str(code)
                self.scripted_fzf([(0, "ctrl-i\n" + row), (130, "")])
                rc, output = self.run_pty(["bash", "-c", '''
source "$TEST_ROOT/bin/gamectl"
clean_stale_locks() { :; }
invalidate_scan_cache() { :; }
scan_installed_games() { printf '%s' "$TEST_INSTALLED_ROW"; }
inject_game() { printf '%s\\n' "$*" > "$HOME/inject.calls"; return "$TEST_INJECT_RC"; }
sync_steam() { touch "$HOME/unexpected-steam"; }
tui_modal_notice() { printf '%s' "$1" > "$HOME/notice"; }
library_menu
'''])
                self.assertEqual(rc, 0, output.decode(errors="replace"))
                self.assertIn("--no-sync", (self.base / "inject.calls").read_text())
                self.assertFalse((self.base / "unexpected-steam").exists())
                expected = "Standalone GBE Injection" if code == 0 else "GBE Injection Failed"
                self.assertEqual((self.base / "notice").read_text(), expected)

    def test_scanner_rejects_row_separators_and_preserves_literal_backslashes(self):
        library = self.base / "library"
        valid = library / "Player's 測試 \\t game"
        for directory in (valid, library / "bad\ttab", library / "bad\nline"):
            directory.mkdir(parents=True)
            (directory / "game.exe").touch()
        self.env["GAMECTL_LIBRARY_DIR"] = str(library)
        result = self.run_shell('scan_installed_games --formatted --refresh')
        self.assertEqual(result.returncode, 0, result.stderr)
        rows = result.stdout.splitlines()
        self.assertEqual(len(rows), 1, result.stdout)
        fields = rows[0].split("\t")
        self.assertEqual(len(fields), 6, fields)
        self.assertEqual(fields[3], str(valid))
        self.assertIn("\\t", fields[1])
        self.assertEqual(fields[5], "STANDALONE")
        self.assertIn("[ERROR]", result.stderr)

    def test_scanner_rejects_multiline_titles_executables_and_legacy_cache(self):
        library = self.base / "library"
        for name in ("Metadata", "Executable"):
            (library / name).mkdir(parents=True)
        (library / "Metadata/game.exe").touch()
        (library / "Metadata/.gamectl_title").write_text("bad\nmetadata\n")
        executable = library / "Executable/game.exe\n"
        executable.touch()
        executable.chmod(0o755)
        self.env["GAMECTL_LIBRARY_DIR"] = str(library)
        runtime = Path(self.env["XDG_RUNTIME_DIR"])
        runtime.mkdir()
        (runtime / "scancache.tab").write_text("1\tForged\tSTANDALONE\t/wrong/path\tgame.exe\n")
        result = self.run_shell('scan_installed_games --formatted')
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stdout, "")
        self.assertIn("[ERROR]", result.stderr)
        self.assertNotIn("/wrong/path", (runtime / "scancache.tab").read_text())

    def test_rust_scanner_parity_and_speed(self):
        env = dict(
            self.env,
            XDG_CONFIG_HOME=str(self.base / "config"),
            XDG_DATA_HOME=str(self.base / "data"),
            STEAM_ROOT="",
        )
        steam_main = self.base / ".local/share/Steam/steamapps"
        steam_extra = self.base / "extra_steam"
        steam_extra_apps = steam_extra / "steamapps"
        (steam_main / "common/Terraria").mkdir(parents=True)
        (steam_main / "common/Proton 9.0").mkdir(parents=True)
        (steam_extra_apps / "common/Celeste").mkdir(parents=True)
        (steam_main / "common/Terraria/Terraria.exe").write_bytes(b"MZ")
        proton_bin = steam_main / "common/Proton 9.0/proton"
        proton_bin.write_text("#!/bin/sh\n")
        proton_bin.chmod(0o755)
        (steam_extra_apps / "common/Celeste/Celeste.exe").write_bytes(b"MZ")
        (steam_main / "libraryfolders.vdf").write_text(
            f'"libraryfolders"\n{{\n\t"1"\n\t{{\n\t\t"path"\t\t"{steam_extra}"\n\t}}\n}}\n'
        )
        (steam_main / "appmanifest_105600.acf").write_text(
            '"AppState"\n{\n\t"appid"\t"105600"\n\t"name"\t"Terraria"\n\t"installdir"\t"Terraria"\n}\n'
        )
        (steam_main / "appmanifest_1493710.acf").write_text(
            '"AppState"\n{\n\t"appid"\t"1493710"\n\t"name"\t"Proton 9.0"\n\t"installdir"\t"Proton 9.0"\n}\n'
        )
        (steam_extra_apps / "appmanifest_504230.acf").write_text(
            '"AppState"\n{\n\t"appid"\t"504230"\n\t"name"\t"Celeste"\n\t"installdir"\t"Celeste"\n}\n'
        )

        games = self.base / "Games"
        games.mkdir(parents=True)
        (games / "TerrariaLink").symlink_to(steam_main / "common/Terraria")
        dup_celeste = games / "CelesteDup"
        dup_celeste.mkdir()
        (dup_celeste / "Celeste.exe").write_bytes(b"MZ")
        (dup_celeste / "steam_appid.txt").write_text("504230\n")

        standalone = games / "Player's 測試 \\t game"
        (standalone / "steam_settings").mkdir(parents=True)
        (standalone / "game.exe").write_bytes(b"MZ")
        (games / "bad\ttab").mkdir()
        (games / "bad\ttab/game.exe").write_bytes(b"MZ")
        bad_meta = games / "BadMeta"
        bad_meta.mkdir()
        (bad_meta / "game.exe").write_bytes(b"MZ")
        (bad_meta / ".gamectl_title").write_text("bad\nmetadata\n")

        gog_dir = self.base / "GOG Games/HollowKnight"
        gog_dir.mkdir(parents=True)
        (gog_dir / "hollow.exe").write_bytes(b"MZ")
        (gog_dir / "goggame-142050.info").write_text(
            json.dumps({"gameId": "142050", "name": "Hollow Knight"})
        )

        epic_dir = self.base / "epic_hades"
        epic_dir.mkdir()
        (epic_dir / "Hades.exe").write_bytes(b"MZ")
        epic_json = self.base / "epic_installed.json"
        epic_json.write_text(json.dumps({
            "Hades": {
                "app_name": "Hades",
                "title": "Hades",
                "install_path": str(epic_dir),
                "executable": "Hades.exe",
            }
        }))
        env["GAMECTL_EPIC_INSTALLED_FILE"] = str(epic_json)

        nile_dir = self.base / "nile_cfg"
        nile_dir.mkdir()
        amazon_dir = self.base / "amazon_test"
        amazon_dir.mkdir()
        (amazon_dir / "game.exe").write_bytes(b"MZ")
        (nile_dir / "installed.json").write_text(json.dumps([{
            "id": "amzn_1",
            "path": str(amazon_dir),
            "product": {"title": "Amazon Test"},
        }]))
        env["NILE_CONFIG_PATH"] = str(nile_dir)

        core_bin = ROOT / "bin/gamectl-core"
        t0 = time.monotonic()
        rust_res = subprocess.run(
            [str(core_bin), "scan", "--tsv"],
            env=env,
            capture_output=True,
            text=True,
            timeout=5,
        )
        rust_elapsed = time.monotonic() - t0
        self.assertEqual(rust_res.returncode, 0, rust_res.stderr)
        self.assertLess(rust_elapsed, 0.5, f"Rust cold scan too slow: {rust_elapsed:.3f}s")
        self.assertIn("[ERROR]", rust_res.stderr)

        bash_res = subprocess.run(
            ["bash", "-c", 'source "$TEST_ROOT/bin/gamectl"\nscan_installed_games --refresh'],
            env=env,
            capture_output=True,
            text=True,
            timeout=15,
        )
        self.assertEqual(bash_res.returncode, 0, bash_res.stderr)

        def normalize_rows(raw):
            rows = set()
            for line in raw.splitlines():
                if not line.strip():
                    continue
                cols = line.split("\t")
                self.assertEqual(len(cols), 6, cols)
                rows.add((
                    cols[0].strip(),
                    cols[1].strip(),
                    cols[2].strip().strip("[] "),
                    cols[3].strip(),
                    cols[4].strip(),
                    cols[5].strip(),
                ))
            return rows

        rust_rows = normalize_rows(rust_res.stdout)
        bash_rows = normalize_rows(bash_res.stdout)
        self.assertEqual(len(rust_rows), 6, rust_rows)
        self.assertEqual(rust_rows, bash_rows)

        json_res = subprocess.run(
            [str(core_bin), "scan", "--json"],
            env=env,
            capture_output=True,
            text=True,
            timeout=5,
        )
        self.assertEqual(json_res.returncode, 0, json_res.stderr)
        json_items = json.loads(json_res.stdout)
        self.assertEqual(len(json_items), 6)
        json_rows = {
            (i["appid"], i["title"], i["status"], i["dir"], i["bin"], i["store"])
            for i in json_items
        }
        self.assertEqual(json_rows, rust_rows)

        steam_res = subprocess.run(
            [str(core_bin), "scan", "--store", "STEAM", "--tsv"],
            env=env,
            capture_output=True,
            text=True,
            timeout=5,
        )
        self.assertEqual(steam_res.returncode, 0, steam_res.stderr)
        steam_rows = normalize_rows(steam_res.stdout)
        self.assertEqual({r[0] for r in steam_rows}, {"105600", "504230"})
        self.assertTrue(all(r[5] == "STEAM" for r in steam_rows))

    def test_nested_fzf_failure_reaches_dashboard(self):
        self.scripted_fzf([(0, "\n5\tSettings\n"), (2, "")])
        rc, output = self.run_pty([ROOT / "bin/gamectl", "--legacy-tui"])
        self.assertEqual(rc, 2, output.decode(errors="replace")[-2000:])

    def test_default_entrypoint_prefers_gamectl_tui_and_falls_back_to_fzf(self):
        stub_dir = self.base / "tui-stubs"
        stub_dir.mkdir()
        tui_stub = stub_dir / "gamectl-tui"
        tui_stub.write_text("#!/bin/sh\nprintf 'TUI_OK:%s\\n' \"$GAMECTL_BIN\"\nexit 0\n")
        tui_stub.chmod(0o755)
        with patch.dict(self.env, {"GAMECTL_TUI_BIN": str(tui_stub)}):
            rc, output = self.run_pty([ROOT / "bin/gamectl"])
        self.assertEqual(rc, 0, output.decode(errors="replace"))
        self.assertIn(b"TUI_OK:", output)

        self.scripted_fzf([(130, "")])
        with patch.dict(self.env, {"GAMECTL_TUI_BIN": ""}):
            rc, output = self.run_pty([ROOT / "bin/gamectl"])
        self.assertEqual(rc, 0, output.decode(errors="replace"))
        self.assertEqual((self.base / "fzf-counter").read_text(), "1")

    def test_all_nested_selection_failures_preserve_error_status(self):
        self.game.joinpath(".save_snapshots/slot1").mkdir(parents=True)
        self.game.joinpath(".save_snapshots/slot2").mkdir()
        row = f"105600\tTest\tSTANDALONE\t{self.game}\tgame.exe\n"
        self.env["TEST_INSTALLED_ROW"] = row
        steamapps = self.base / "steamapps"
        steamapps.mkdir()
        acf = steamapps / "appmanifest_105600.acf"
        acf.write_text('"appid" "105600"\n"name" "Test"\n"StateFlags" "1024"\n')
        self.env["TEST_STEAMAPPS"] = str(steamapps)
        log = self.base / "process's log"
        log.write_text("Test process log\n")
        self.env["TEST_LOG"] = str(log)
        (self.base / "cache/gamectl/luatools_fixes_105600.json").write_text(json.dumps({
            "fixes": [{"id": 51, "title": "Fix", "fixFilename": "fix.zip", "hasFix": True}]}))
        setup = '''
source "$TEST_ROOT/bin/gamectl"
clean_stale_locks() { :; }
scan_installed_games() { :; }
fetch_cached_json() { printf '%s' '{"105600":{"data":{"name":"Test"}}}'; }
curl() { printf '%s' '{"items":[{"id":105600,"name":"Test"}]}'; }
resolve_target_library_dir() { printf '%s' "$HOME/library"; }
detect_app_platform_os() { echo linux; }
doctor_audit() { echo diagnostics; }
get_steam_primary_apps() { printf '%s' "$TEST_STEAMAPPS"; }
'''
        hud = '''sleep 30 & test_pid=$!
trap 'rc=$?; kill "$test_pid"; wait "$test_pid" 2>/dev/null; exit "$rc"' EXIT
game_controller_hud "$test_pid" Test "$TEST_LOG" "$TEST_GAME" game.exe "$TEST_GAME/info" native'''
        cases = [
            ('configure_global', []),
            ('configure_global', ["1\tPersona\n"]),
            ('configure_global', ["1\tPersona\n", "Name\n"]),
            ('configure_global', ["2\tWrappers\n"]),
            ('configure_global', ["3\tLibraries\n"]),
            ('configure_global', ["3\tLibraries\n", "add\tAdd\n"]),
            ('configure_global', ["4\tRemote\n"]),
            ('configure_wrappers "$TEST_GAME"', []),
            ('set_id_interactive "$TEST_GAME"', []),
            ('set_id_interactive "$TEST_GAME"', ["Name\n"]),
            ('set_id_interactive "$TEST_GAME"', ["Name\n", "76561198000000001\n"]),
            ('set_id_interactive "$TEST_GAME"', ["Name\n", "76561198000000001\n", "\n"]),
            ('search_steam Test', ["\n105600\tTest\t[NOT INSTALLED]\n"]),
            ('scan_installed_games() { printf "%s" "$TEST_INSTALLED_ROW"; }; search_steam Test',
             ["\n105600\tTest\t[INSTALLED]\n"]),
            ('unlock_interactive', ["105600\n"]),
            ('library_menu', ["ctrl-r\n" + row]),
            ('dashboard_menu', ["\n6\tDiagnostics\n"]),
            ('manage_game_fixes_interactive 105600 Test "$TEST_GAME"', ["[RESTORE]\tRestore\n"]),
            ('manage_game_fixes_interactive 105600 Test "$TEST_GAME"', ["51\tFix\t[READY]\tfix.zip\n"]),
            ('manage_prefix "$TEST_GAME"', []),
            ('tui_modal_notice Test Message', []),
            ('list_downloads_interactive', [f"\n105600\tSteam\t[DOWNLOADING]\t0%\tTest\t{acf}\n"]),
            (hud, []),
            (hud, ["3\tLogs\n"]),
        ]
        cases += [('dashboard_menu', [f"\n{number}\tMenu\n"]) for number in (1, 2, 3, 4, 5, 7)]
        for code in (2, 127):
            for command, choices in cases:
                with self.subTest(code=code, command=command, depth=len(choices)):
                    self.scripted_fzf([(0, text) for text in choices] + [(code, "")])
                    rc, output = self.run_pty(["bash", "-c", setup + command])
                    self.assertEqual(rc, code, output.decode(errors="replace")[-2000:])
                    self.assertIn(b"[ERROR]", output)
                    self.assertEqual(int((self.base / "fzf-counter").read_text()), len(choices) + 1)
                    self.assertFalse((self.game / "steam_settings/configs.user.ini").exists())

    def test_catalog_separators_are_rejected_before_selection(self):
        setup = '''source "$TEST_ROOT/bin/gamectl"
curl() { printf '%s' "$TEST_CATALOG"; }
'''
        for separator in ("\t", "\n", "\r"):
            self.env["TEST_CATALOG"] = json.dumps({"items": [{"id": 1, "name": "bad" + separator + "title"}]})
            for command, steps in (("search_steam Test", []), ("unlock_interactive", [(0, "Test\n")])):
                with self.subTest(separator=repr(separator), command=command):
                    self.scripted_fzf(steps)
                    rc, output = self.run_pty(["bash", "-c", setup + command])
                    self.assertEqual(rc, 1, output.decode(errors="replace"))
                    self.assertIn(b"[ERROR]", output)
                    count = self.base / "fzf-counter"
                    self.assertEqual(int(count.read_text()) if count.exists() else 0, len(steps))

    def test_acf_parser_remains_standalone_and_rejects_separators(self):
        acf = self.base / "game's manifest.acf"
        self.env["TEST_ACF"] = str(acf)
        for title in ("Test \\t literal", "bad\ttitle", "bad\rtitle"):
            acf.write_text(f'"appid" "105600"\n"name" "{title}"\n"StateFlags" "4"\n')
            result = subprocess.run(["bash", "-c", '''
source "$TEST_ROOT/src/steam/30_downloader.sh"
parse_acf_download_state "$TEST_ACF"
'''], env=self.env, capture_output=True, text=True, timeout=5)
            if "\\t" in title:
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(result.stdout.split("\t")[1], title)
            else:
                self.assertEqual(result.returncode, 1, result.stderr)
                self.assertEqual(result.stdout, "")
                self.assertIn("[ERROR]", result.stderr)

    def test_fix_catalog_preserves_backslashes_and_rejects_separators(self):
        cache = self.base / "cache/gamectl/luatools_fixes_105600.json"
        for title in ("Fix \\t literal", "bad\ttitle", "bad\ntitle"):
            cache.write_text(json.dumps({"fixes": [{"id": 51, "title": title,
                                                    "fixFilename": "fix.zip", "hasFix": True}]}))
            self.scripted_fzf([(130, "")])
            rc, output = self.run_pty([ROOT / "bin/gamectl", "fixes", "105600", "Test", self.game])
            if "\\t" in title:
                self.assertEqual(rc, 0, output.decode(errors="replace"))
                self.assertIn("51\t" + title + "\t", (self.base / "fzf-input").read_text())
            else:
                self.assertEqual(rc, 1, output.decode(errors="replace"))
                self.assertIn(b"[ERROR]", output)
                self.assertFalse((self.base / "fzf-counter").exists())

    def test_no_match_and_cancel_remain_normal_menu_results(self):
        for command in ('dashboard_menu', 'library_menu', 'configure_global'):
            self.scripted_fzf([(1, ""), (130, "")])
            rc, output = self.run_pty(["bash", "-c", 'source "$TEST_ROOT/bin/gamectl"\n' + command])
            self.assertEqual(rc, 0, output.decode(errors="replace"))
            self.assertEqual((self.base / "fzf-counter").read_text(), "2")

    def test_real_prefix_and_hud_previews_preserve_shell_characters(self):
        log = self.base / "worker's $HOME log"
        log.write_text("HudLogPreviewReached\n")
        self.env["TEST_LOG"] = str(log)
        setup = 'source "$TEST_ROOT/bin/gamectl"\n'
        rc, output = self.run_pty(["bash", "-c", setup + 'manage_prefix "$TEST_GAME"'],
                                  b"WINE PREFIX OVERVIEW")
        self.assertEqual(rc, 0, output.decode(errors="replace")[-1000:])
        hud = '''sleep 30 & test_pid=$!
trap 'rc=$?; kill "$test_pid"; wait "$test_pid" 2>/dev/null; exit "$rc"' EXIT
game_controller_hud "$test_pid" "Player's 測試 $HOME" "$TEST_LOG" "$TEST_GAME" game.exe "$TEST_GAME/info" native'''
        rc, output = self.run_pty(["bash", "-c", setup + hud], b"HudLogPreviewReached")
        self.assertEqual(rc, 0, output.decode(errors="replace")[-1000:])
        self.assertFalse(self.marker.exists())

    def test_missing_fzf_and_non_terminal_entrypoints_fail_promptly(self):
        commands = ('configure_global', 'configure_wrappers "$TEST_GAME"',
                    'set_id_interactive "$TEST_GAME"', 'manage_prefix "$TEST_GAME"')
        for command in commands:
            result = self.run_shell(command)
            self.assertEqual(result.returncode, 1, result.stderr)
            self.assertIn("TTY", result.stderr)
        path = self.base / "without-fzf"
        path.mkdir()
        for executable in ("bash", "readlink"):
            (path / executable).symlink_to(shutil.which(executable))
        self.env["PATH"] = str(path)
        for command in (*commands, "dashboard_menu", "library_menu", "search_steam Test", "unlock_interactive"):
            rc, output = self.run_pty(["bash", "-c", 'source "$TEST_ROOT/bin/gamectl"\n' + command])
            self.assertEqual(rc, 127, output.decode(errors="replace"))
            self.assertIn(b"[ERROR]", output)

    def test_pty_keeps_output_written_just_before_exit(self):
        original_select = select.select
        calls = 0

        def delayed_select(*args):
            nonlocal calls
            calls += 1
            if calls == 1:
                time.sleep(0.1)
                return [], [], []
            return original_select(*args)

        with patch.object(select, "select", side_effect=delayed_select):
            rc, output = self.run_pty(["bash", "-c", "printf '[ERROR] finished\\n'; exit 127"])
        self.assertEqual(rc, 127)
        self.assertIn(b"[ERROR] finished", output)

    def run_pty(self, argv, preview_text=None):
        pid, fd = pty.fork()
        if pid == 0:
            fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", 45, 220, 0, 0))
            os.execvpe(str(argv[0]), [str(arg) for arg in argv], self.env)
        output = bytearray()
        status = None
        dismissed = False
        try:
            deadline = time.monotonic() + 8
            while time.monotonic() < deadline:
                if select.select([fd], [], [], 0.01)[0]:
                    try:
                        chunk = os.read(fd, 65536)
                    except OSError as error:
                        if error.errno != errno.EIO:
                            raise
                        chunk = b""
                    output.extend(chunk)
                    if b"\x1b[6n" in chunk:
                        os.write(fd, b"\x1b[1;1R")
                if preview_text and preview_text in output and not dismissed:
                    os.write(fd, b"\x1b")
                    dismissed = True
                done, status_now = os.waitpid(pid, os.WNOHANG)
                if done:
                    status = status_now
                    while select.select([fd], [], [], 0)[0]:
                        try:
                            chunk = os.read(fd, 65536)
                        except OSError as error:
                            if error.errno != errno.EIO:
                                raise
                            break
                        if not chunk:
                            break
                        output.extend(chunk)
                    break
            self.assertIsNotNone(status, bytes(output).decode(errors="replace")[-2000:])
            if preview_text:
                self.assertTrue(dismissed, "Menu exited without rendering the real preview")
            return os.waitstatus_to_exitcode(status), bytes(output)
        finally:
            if status is None:
                os.killpg(pid, signal.SIGKILL)
                os.waitpid(pid, 0)
            os.close(fd)

    def test_real_fzf_renders_preview_with_shell_characters_and_escaped_binary_path(self):
        self.assertIsNotNone(shutil.which("fzf"), "Real fzf is required for this test")
        binary = self.base / "tool's $HOME; `false`" / "game ctl"
        binary.parent.mkdir()
        shutil.copy2(ROOT / "bin/gamectl", binary)
        rc, output = self.run_pty([binary, "fixes", "105600", "Player's 測試", self.game],
                                  b"SafeFixPreviewReached")
        self.assertEqual(rc, 0, output.decode(errors="replace")[-2000:])
        self.assertFalse(self.marker.exists())

    def test_fzf_errors_leave_menus_with_original_status(self):
        stub_dir = self.base / "stubs"
        stub_dir.mkdir()
        stub = stub_dir / "fzf"
        self.env["PATH"] = str(stub_dir) + os.pathsep + os.environ["PATH"]
        for code in (2, 127):
            stub.write_text(f"#!/bin/sh\nexit {code}\n")
            stub.chmod(0o755)
            for args in (["fixes", "105600", "Test", self.game], ["logs"], ["library"], ["--legacy-tui"]):
                with self.subTest(code=code, menu=args[:1]):
                    rc, output = self.run_pty([ROOT / "bin/gamectl", *args])
                    self.assertEqual(rc, code, output.decode(errors="replace")[-2000:])
                    self.assertIn(b"[ERROR]", output)

    def test_gamectl_tui_native_downloads_tab_gauge_pause_and_cancel(self):
        runtime_dir = self.base / "runtime"
        steamapps = self.base / ".local/share/Steam/steamapps"
        runtime_dir.mkdir(parents=True, exist_ok=True)
        steamapps.mkdir(parents=True, exist_ok=True)

        child = subprocess.Popen(["sleep", "30"])
        self.addCleanup(lambda: child.poll() is None and (child.kill(), child.wait()))

        stage_dir = runtime_dir / f"depot_dl_105600_{child.pid}"
        stage_dir.mkdir(parents=True)
        log_file = stage_dir / "download.log"
        log_lines = [
            "[DEPOT_START] Depot 105601 (100.0 MB)",
            "[PROGRESS] Transferred: 42.5 MB",
        ] + [f"line-{i:02d}" for i in range(1, 13)]
        log_file.write_text("\n".join(log_lines) + "\n")
        (stage_dir / "status.info").write_text(
            f"APPID=105600\nTITLE=Terraria Standalone\nTARGET_DIR={self.base / 'Games/Terraria'}\n"
            f"PID={child.pid}\nLOG_FILE={log_file}\nSTATUS=DOWNLOADING\n"
        )
        (steamapps / "appmanifest_413150.acf").write_text(
            '"AppState"\n{\n'
            '\t"appid"\t\t"413150"\n'
            '\t"name"\t\t"Stardew Valley"\n'
            '\t"StateFlags"\t\t"1024"\n'
            '\t"BytesDownloaded"\t\t"524288000"\n'
            '\t"BytesToDownload"\t\t"1048576000"\n'
            '\t"installdir"\t\t"Stardew Valley"\n'
            '}\n'
        )

        env = {k: v for k, v in self.env.items() if not k.startswith("GAMECTL_")}
        master, slave = pty.openpty()
        proc = None
        output = bytearray()
        try:
            fcntl.ioctl(master, termios.TIOCSWINSZ, struct.pack("HHHH", 30, 100, 0, 0))
            proc = subprocess.Popen(
                [str(ROOT / "bin/gamectl-tui"), "--tab", "downloads"],
                stdin=slave,
                stdout=slave,
                stderr=slave,
                env=env,
                close_fds=True,
                start_new_session=True,
            )
            os.close(slave)

            def read_until(needle: bytes, timeout: float = 4.0) -> bytes:
                deadline = time.monotonic() + timeout
                while time.monotonic() < deadline:
                    if needle in output:
                        return bytes(output)
                    r, _, _ = select.select([master], [], [], 0.05)
                    if r:
                        try:
                            chunk = os.read(master, 65536)
                            if chunk:
                                output.extend(chunk)
                        except OSError:
                            break
                return bytes(output)

            def proc_state(pid: int) -> str:
                try:
                    stat = Path(f"/proc/{pid}/stat").read_text()
                except FileNotFoundError:
                    return ""
                idx = stat.rfind(") ")
                return stat[idx + 2] if idx != -1 and idx + 2 < len(stat) else ""

            rendered = read_until(b"line-12")
            clean_rendered = re.sub(rb"\x1b\[[0-9;]*m", b"", rendered)
            for expected in (
                b"Terraria Standalone",
                b"42%  42.50 MB / 100.00 MB  [RUNNING]",
                b"line-12",
                b"Stardew",
                b"50%",
            ):
                self.assertIn(expected, clean_rendered, rendered.decode(errors="replace")[-3000:])
            self.assertNotIn(b"line-01", clean_rendered, "Expected last 10 log lines only")

            # Pause standalone download via 'p' -> SIGSTOP
            output.clear()
            os.write(master, b"p")
            paused_ok = False
            for _ in range(40):
                if proc_state(child.pid) in ("T", "t"):
                    paused_ok = True
                    break
                time.sleep(0.05)
            self.assertTrue(paused_ok, f"Expected SIGSTOP state T, got {proc_state(child.pid)!r}")
            paused_ui = read_until(b"PAUSED")
            self.assertIn(b"PAUSED", paused_ui, paused_ui.decode(errors="replace")[-2000:])

            # Resume via 'p' -> SIGCONT
            os.write(master, b"p")
            resumed_ok = False
            for _ in range(40):
                st = proc_state(child.pid)
                if st and st not in ("T", "t"):
                    resumed_ok = True
                    break
                time.sleep(0.05)
            self.assertTrue(resumed_ok, f"Expected SIGCONT resume, got {proc_state(child.pid)!r}")

            # Cancel & cleanup via 'x' -> SIGTERM + staging dir removed
            os.write(master, b"x")
            child.wait(timeout=3.0)
            cleaned = False
            for _ in range(40):
                if not stage_dir.exists():
                    cleaned = True
                    break
                time.sleep(0.05)
            self.assertTrue(cleaned, f"Expected staging dir {stage_dir} to be removed")

            os.write(master, b"q")
            rc = proc.wait(timeout=3.0)
            self.assertEqual(rc, 0, bytes(output).decode(errors="replace")[-2000:])
        finally:
            if proc is not None and proc.poll() is None:
                os.killpg(proc.pid, signal.SIGKILL)
                proc.wait()
            os.close(master)

    def _run_native_tui_pty(self, args, env, script_fn, cols=110, rows=32):
        master, slave = pty.openpty()
        proc = None
        output = bytearray()
        try:
            fcntl.ioctl(master, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
            proc = subprocess.Popen(
                [str(ROOT / "bin/gamectl-tui"), *args],
                stdin=slave,
                stdout=slave,
                stderr=slave,
                env=env,
                close_fds=True,
                start_new_session=True,
            )
            os.close(slave)

            def read_until(needle: bytes, timeout: float = 4.0) -> bytes:
                deadline = time.monotonic() + timeout
                while time.monotonic() < deadline:
                    clean = re.sub(rb"\x1b\[[0-9;]*m", b"", bytes(output))
                    if needle in clean:
                        return clean
                    r, _, _ = select.select([master], [], [], 0.03)
                    if r:
                        try:
                            chunk = os.read(master, 65536)
                            if chunk:
                                output.extend(chunk)
                        except OSError:
                            break
                return re.sub(rb"\x1b\[[0-9;]*m", b"", bytes(output))

            script_fn(master, output, read_until)
            os.write(master, b"q")
            rc = proc.wait(timeout=3.0)
            while True:
                r, _, _ = select.select([master], [], [], 0.05)
                if not r:
                    break
                try:
                    chunk = os.read(master, 65536)
                except OSError:
                    break
                if not chunk:
                    break
                output.extend(chunk)
            self.assertEqual(rc, 0, bytes(output).decode(errors="replace")[-2500:])
            return bytes(output)
        finally:
            if proc is not None and proc.poll() is None:
                os.killpg(proc.pid, signal.SIGKILL)
                proc.wait()
            os.close(master)

    def test_gamectl_tui_native_store_tab_search_freebies_owned_and_install(self):
        runtime_dir = self.base / "runtime"
        runtime_dir.mkdir(parents=True, exist_ok=True)
        install_log = self.base / "mock_install.log"
        mock_bin = self.base / "mock_gamectl"
        mock_bin.write_text(
            "#!/usr/bin/env bash\n"
            "set -euo pipefail\n"
            "case \"${1:-}\" in\n"
            "  --list) exit 0 ;;\n"
            "  search-stores)\n"
            "    printf 'STEAM\\t367520\\tHollow Knight\\tlinux,windows\\tAVAILABLE\\tGAME\\t\\n'\n"
            "    printf 'STEAM\\t916000\\tHollow Knight Soundtrack\\twindows\\tAVAILABLE\\tDLC\\t367520\\n'\n"
            "    ;;\n"
            "  epic)\n"
            "    case \"${2:-}\" in\n"
            "      free) printf 'ACTIVE\\tCeleste\\t2026-12-01..2026-12-08\\tceleste\\thttps://store.epicgames.com/p/celeste\\n' ;;\n"
            "      list) printf 'EPIC\\tcodename1\\tOwned Epic Title\\twindows\\tAVAILABLE\\n' ;;\n"
            "    esac ;;\n"
            "  gog)\n"
            "    case \"${2:-}\" in\n"
            "      free) printf 'GIVEAWAY\\t1438660754\\tJotun\\twindows,linux\\thttps://www.gog.com/giveaway\\n' ;;\n"
            "      list) printf 'GOG\\t1207658924\\tOwned GOG Title\\tlinux\\tINSTALLED\\n' ;;\n"
            "    esac ;;\n"
            "  download)\n"
            f"    printf '%s\\n' \"$*\" >> {str(install_log)!r}\n"
            "    ;;\n"
            "esac\n"
        )
        mock_bin.chmod(0o755)
        env = {k: v for k, v in self.env.items() if not k.startswith("GAMECTL_")}
        env["GAMECTL_BIN"] = str(mock_bin)

        def drive(master, output, read_until):
            screen = read_until(b"2 Store")
            self.assertIn(b"2 Store", screen)

            # Inline search -> results render with GAME/DLC badges
            os.write(master, b"/")
            read_until(b"Search Store Catalog")
            os.write(master, b"hollow\r")
            found = read_until(b"Hollow Knight Soundtrack")
            self.assertIn(b"Hollow Knight", found)
            self.assertIn(b"[GAME]", found)
            self.assertIn(b"[DLC]", found)

            # Background install via 'i' spawns download and jumps to Tab 3 Downloads
            output.clear()
            os.write(master, b"i")
            dl_screen = read_until(b"install for Hollow Knight [STEAM]")
            self.assertIn(b"3 Downloads", dl_screen)
            self.assertIn(b"install for Hollow Knight [STEAM]", dl_screen)
            for _ in range(40):
                if install_log.exists() and "367520" in install_log.read_text():
                    break
                time.sleep(0.05)
            self.assertIn("367520 --yes", install_log.read_text())

            # Return to Store, switch to Freebies and Owned tabs natively
            output.clear()
            os.write(master, b"2")
            read_until(b"Store Item Details")
            os.write(master, b"\t")
            freebies = read_until(b"Jotun")
            self.assertIn(b"Celeste", freebies)
            self.assertIn(b"[FREEBIE]", freebies)

            output.clear()
            os.write(master, b"\t")
            owned = read_until(b"Owned GOG Title")
            self.assertIn(b"Owned Epic Title", owned)

        self._run_native_tui_pty(["--tab", "store"], env, drive)

    def test_gamectl_tui_native_settings_system_and_mouse_capture(self):
        runtime_dir = self.base / "runtime"
        runtime_dir.mkdir(parents=True, exist_ok=True)
        (runtime_dir / "gamectl.log").write_text(
            "[2026-12-03 10:00:00] [INFO ] [CORE] boot_ok_marker\n"
            "[2026-12-03 10:00:01] [WARN ] [RUNNER] warn_marker_seen\n"
            "[2026-12-03 10:00:02] [ERROR] [INJECT] err_marker_seen\n"
        )
        mock_bin = self.base / "mock_gamectl_sys"
        mock_bin.write_text(
            "#!/usr/bin/env bash\n"
            "case \"${1:-}\" in\n"
            "  --list) exit 0 ;;\n"
            "  doctor) printf 'Layer 1 OK: doctor_probe_verified\\n' ;;\n"
            "esac\n"
        )
        mock_bin.chmod(0o755)
        env = {k: v for k, v in self.env.items() if not k.startswith("GAMECTL_")}
        env["GAMECTL_BIN"] = str(mock_bin)

        def drive(master, output, read_until):
            screen = read_until(b"ONBOARDING")
            self.assertIn(b"Setup GBE Fork Templates", screen)

            # Row 5 is ToggleWrapper(GameMode): press 'j' 5 times + Enter
            os.write(master, b"jjjjj\r")
            wrappers_file = self.base / ".config/gamectl/wrappers"
            for _ in range(40):
                if wrappers_file.exists() and "gamemode=1" in wrappers_file.read_text():
                    break
                time.sleep(0.05)
            self.assertIn("gamemode=1", wrappers_file.read_text())

            # Press 'a' -> add custom library path natively
            os.write(master, b"a")
            read_until(b"Register Custom Game Library")
            os.write(master, b"/tmp/my-games\r")
            libs_file = self.base / ".config/gamectl/libraries"
            for _ in range(40):
                if libs_file.exists() and "/tmp/my-games" in libs_file.read_text():
                    break
                time.sleep(0.05)
            self.assertIn("/tmp/my-games", libs_file.read_text())

            # Switch to Tab 6 System: auto-tail log + level filter + Doctor sub-view
            output.clear()
            os.write(master, b"6")
            logs = read_until(b"err_marker_seen")
            self.assertIn(b"boot_ok_marker", logs)
            output.clear()
            os.write(master, b"ff")  # ALL -> INFO -> WARN
            warn_screen = read_until(b"Filter: [WARN]")
            self.assertIn(b"warn_marker_seen", warn_screen)
            os.write(master, b"\t")  # Logs -> Doctor
            doc_screen = read_until(b"doctor_probe_verified")
            self.assertIn(b"doctor_probe_verified", doc_screen)

            # SGR mouse left click on Tab 1 ('1 Library') -> x=6, y=2
            output.clear()
            os.write(master, b"\x1b[<0;6;2M\x1b[<0;6;2m")
            lib_screen = read_until(b"Library [ALL]")
            self.assertIn(b"Library [ALL]", lib_screen)

        raw = self._run_native_tui_pty(["--tab", "settings"], env, drive)
        self.assertIn(b"\x1b[?1000l", raw, "Expected MouseCapture disable on clean exit")


if __name__ == "__main__":
    unittest.main()
