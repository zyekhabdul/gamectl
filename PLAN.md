# WORK PACKET 44B: LIVE PROCESS CONTROL, IN-PREFIX TRAINER & EXTERNAL TOOL BRIDGE

- **Track**: Feature / Sovereign In-Gameplay Tier 1 (WP44B)
- **Status**: COMPLETED [4/4 PACKETS]
- **Prasyarat**: `v1.6.0` (`3dcd341`, WP42-WP43 + `gamectl-core` hardening) — terverifikasi `STRICT_LINT=1 make lint`, `test_remediation.sh` (53/53), `test_cli.sh` (148/148), `unittest` (42/42), `cargo test` (14/14).
- **Riwayat Selesai**: WP33..WP41 (`597b73f`), WP42 (`05_cli_help.sh`, `21_gog_installer.sh`, `54_lan_mesh.sh`, `crates/gamectl-core/`), WP43 (`72_store_tui.sh`, `gamectl import`, `gamectl lan-share`, `31_epic_screamapi.sh`), `v1.6.0` (`3dcd341`).
- **Basis**: `docs/SOVEREIGN_ORIGINAL_PURPOSE.md` dan `docs/IDEAS.md` (Domain B, C, E, Section 5.2 Guardrails & Section 6 Tier 1).
- **Target Files**: `src/runners/55_live_control.sh` (NEW), `src/runners/50_launcher.sh`, `src/runners/53_process_hud.sh`, `src/runners/41_proton_prefix.sh`, `src/diagnostics/60_doctor.sh`, `src/core/05_cli_help.sh`, `src/main.sh`, `scripts/build.sh`, `completions/gamectl.bash`, `tests/test_remediation.sh`, `DEVELOPMENT.md`, `bin/gamectl`

---

## 1. Batasan Arsitektur & Anggaran LOC (`scripts/check_loc_budget.sh`)

Audit LOC eksisting menetapkan batas keras `<= 600 LOC` per modul:
- `src/core/18_process_runtime.sh`: **593 / 600 LOC** (sisa 7 baris) -> **jangan** menambah logika baru di sini; pertahankan kontrak `list_active_games()` & `is_pid_running()`.
- `src/runners/50_launcher.sh`: **597 / 600 LOC** (sisa 3 baris) -> **maksimal +2 baris**:
  1. Tambah field `SANDBOXED=$([ ${#sandbox_cmd[@]} -gt 0 ] && echo 1 || echo 0)` di `active_games/${game_pid}.info` (+1 baris).
  2. Tambah 1 panggilan hook `prepare_launch_trainer_env "$gdir"` saat `GAMECTL_TRAINER_EXE` diset (+1 baris).
  3. Tambahkan `55_live_control.sh` pada loop auto-loader baris 590 dan bersihkan `${info_file%.info}.paused` pada baris `rm -f "$info_file"` yang sudah ada (**+0 baris**).
- **Modul Baru (`src/runners/55_live_control.sh`, target <= 450 LOC)**:
  - Menampung seluruh engine WP44B (Anti-Cheat Hard-Stop, Auto Save-Snapshot Gate, Real Child-PID Resolver, Pause/Resume Engine, `.trainers/` Registry, Trainer Launcher, External Tool Bridge).
  - Didaftarkan pada `scripts/build.sh` tepat sebelum `src/runners/53_process_hud.sh`.
- **Headroom Modul Lain**:
  - `src/runners/53_process_hud.sh`: 202 / 600 LOC (sisa 398 baris).
  - `src/runners/41_proton_prefix.sh`: 445 / 600 LOC (sisa 155 baris).
  - `src/diagnostics/60_doctor.sh`: 440 / 600 LOC (sisa 160 baris).
  - `src/core/05_cli_help.sh`: 123 / 600 LOC (sisa 477 baris).
  - `src/main.sh`: 512 / 600 LOC (sisa 88 baris).

---

## 2. Invarian Keamanan & Kontrak Runtime (Wajib)

1. **Anti-Cheat Hard-Stop Guard (`detect_game_anticheat`)**:
   - Mendeteksi artefak `EasyAntiCheat*`, `start_protected_game.exe`, `BattlEye*`, `BEService*`, `BEDaisy*`, `EOSAntiCheat*`, `vgk.sys`, `vgc.exe`, `nProtect*`, `GameGuard*`, `Denuvo*AntiCheat*`, `denuvo-anti-cheat*` (dengan `-prune` pada `pfx`, `.git`, `saves`, `.save_snapshots`).
   - Hard-stop default (return non-zero) sebelum launch trainer atau attach external tool. Bypass hanya lewat flag eksplisit `--force` dengan `[WARN]` risiko ban permanen.
2. **Auto Save-Snapshot Gate (`_live_ensure_save_snapshot`)**:
   - Wajib memicu `backup_save "$game_dir" true` (`src/core/14_saves.sh`) bila `$game_dir/saves` ada sebelum meluncurkan trainer atau attach external tool.
   - Jika `backup_save` gagal, **batalkan** aksi (abort) agar savegame tetap aman. Pada `--dry-run`, hanya cetak simulasi tanpa menulis disk.
3. **Bubblewrap (`--sandbox`) & Yama `ptrace_scope` Awareness**:
   - Jika `SANDBOXED=1` di `active_games/*.info`, tampilkan `[WARN]` eksplisit bahwa `--sandbox` mengisolasi PID/user namespace (`--unshare-pid --unshare-user`) sehingga `/proc/<pid>/mem` tidak dapat diakses dari host; sarankan `--scope --no-sandbox` untuk sesi modding/attach.
   - Jika `ptrace_scope >= 1`, tampilkan peringatan diagnostik saat attach eksternal; tidak boleh memodifikasi `sysctl` host secara otomatis.
4. **Pause/Resume Safety Invariant**:
   - **Dilarang** mengirim `SIGSTOP` langsung ke `wineserver` pada mode non-scoped.
   - Aksi Stop (`SIGTERM`) dan Force Kill (`SIGKILL`) pada `53_process_hud.sh` wajib memanggil `resume_game_process` / thaw lebih dulu sebelum mengirim sinyal terminasi agar proses yang ter-pause tidak mengabaikan `SIGTERM`.
5. **Zero-Bloat & Offline Testability**:
   - Seluruh tool eksternal (`scanmem`, `PINCE`, `ceserver`) berstatus `[OPT]` penuh (tidak pernah menambah `warn_cnt`/`miss_cnt` di `doctor`).
   - Fungsi resolver & probe mendukung override `GAMECTL_PROC_ROOT`, `GAMECTL_CGROUP_ROOT`, dan `GAMECTL_PTRACE_SCOPE_FILE` untuk uji deterministik offline tanpa Wine/systemd asli.

---

## 3. Rencana Eksekusi Detail (Packet 44B-1 - 44B-4)

### [x] Packet 44B-1: Safety Guardrails & Real Child-PID Resolver (`src/runners/55_live_control.sh`)
- **Target Files**: `src/runners/55_live_control.sh` (NEW), `src/runners/50_launcher.sh`, `scripts/build.sh`, `tests/test_remediation.sh`
- **Langkah Teknis**:
  1. Buat `src/runners/55_live_control.sh`:
     - `detect_game_anticheat <game_dir>`: SSoT deteksi signature anti-cheat (`EasyAntiCheat`, `BattlEye`, `EOSAntiCheat`, `Vanguard`, `nProtect`/`GameGuard`, `DenuvoAntiCheat`).
     - `_live_ensure_save_snapshot <game_dir> [dry_run]`: panggil `backup_save "$game_dir" true` sebelum mutasi/trainer/attach; abort jika backup gagal.
     - `read_ptrace_scope()`: baca `${GAMECTL_PTRACE_SCOPE_FILE:-/proc/sys/kernel/yama/ptrace_scope}` (fallback `unknown`).
     - `_live_is_boilerplate_proc <comm_or_cmdline>`: filter wrapper & layanan Wine (`umu-run`, `proton`, `python*`, `pressure-vessel*`, `bwrap`, `srt-bwrap`, `systemd-run`, `sh`, `bash`, `wineserver`, `winedevice.exe`, `services.exe`, `plugplay.exe`, `svchost.exe`, `rpcss.exe`, `explorer.exe`, `tabtip.exe`, `conhost.exe`, `start.exe`, `steam.exe`, `steamwebhelper*`, `crashpad_handler`, `UnityCrashHandler*`).
     - `resolve_game_target_pid <wrapper_pid> [scope_unit] [game_bin]`:
       - Sumber 1: cgroup `cgroup.procs` jika `scope_unit` aktif (mendukung `GAMECTL_CGROUP_ROOT`).
       - Sumber 2: traversal `/proc` descendant tree dari `wrapper_pid` (maks depth 8, mendukung `GAMECTL_PROC_ROOT`).
       - Ranking: (1) cocok basename `game_bin`, (2) child non-boilerplate terdalam (`.exe` untuk Windows / ELF untuk Linux), (3) fallback `wrapper_pid`.
     - `resolve_active_game_selector <pid|game_dir|title>`: petakan input CLI ke baris `list_active_games()` + baca `SANDBOXED` dari `info_file`.
  2. Pembaruan minimal `src/runners/50_launcher.sh` (<= 599/600 LOC):
     - Tulis `SANDBOXED=0|1` ke `active_games/${game_pid}.info`.
     - Hapus `${info_file%.info}.paused` bersamaan dengan `rm -f "$info_file"` di watchdog.
     - Tambahkan `55_live_control.sh` ke loop auto-loader baris 590.
  3. Daftarkan `src/runners/55_live_control.sh` di `scripts/build.sh` tepat sebelum `src/runners/53_process_hud.sh`.
- **Definition of Done (DoD)**:
  - `resolve_game_target_pid` mengembalikan PID `.exe` / ELF aktual pada tree sintetis `GAMECTL_PROC_ROOT` dan melewati proses boilerplate Wine (`wineserver`, `winedevice.exe`, `services.exe`).
  - `detect_game_anticheat` dan `_live_ensure_save_snapshot` lulus kontrak hard-stop & abort-on-backup-failure; `check_loc_budget.sh` lulus Exit 0 (`50_launcher.sh <= 600`).

### [x] Packet 44B-2: Instant Pause / Resume (`SIGSTOP`/`SIGCONT` & cgroups v2) + HUD & CLI
- **Target Files**: `src/runners/55_live_control.sh`, `src/runners/53_process_hud.sh`, `src/core/05_cli_help.sh`, `src/main.sh`, `completions/gamectl.bash`, `tests/test_remediation.sh`
- **Langkah Teknis**:
  1. Implementasikan di `src/runners/55_live_control.sh`:
     - `is_game_paused <wrapper_pid> [scope_unit] [target_pid]`: cek marker `${run_dir}/active_games/${wrapper_pid}.paused`, cgroup `cgroup.freeze == 1`, atau `/proc/<target_pid>/stat` state `T`/`t`.
     - `pause_game_process <selector> [--dry-run]`: jika `SCOPE_UNIT` aktif gunakan `systemctl --user freeze "${scope_unit}.scope"`; jika tidak, kirim `kill -STOP "$target_pid"` ke PID hasil `resolve_game_target_pid` (bukan `wineserver`). Tulis marker `.paused` & panggil `notify_tui_listeners`.
     - `resume_game_process <selector> [--dry-run]`: `systemctl --user thaw "${scope_unit}.scope"` atau `kill -CONT "$target_pid"`, hapus marker `.paused`, panggil `notify_tui_listeners`.
     - `toggle_game_pause <selector> [--dry-run]` dan `live_cli <pause|resume|toggle-pause|status> [args...]`.
  2. Perbarui `src/runners/53_process_hud.sh`:
     - Tampilkan `Target PID` (hasil `resolve_game_target_pid`), status `Sandbox` (`SANDBOXED=1`), dan badge `[PAUSED]` (amber) vs `[RUNNING]` (hijau) di preview HUD.
     - Tambah opsi menu HUD dinamis: `Pause Game (SIGSTOP/Freeze)` atau `Resume Game (SIGCONT/Thaw)`.
     - Pada opsi `Stop Game (SIGTERM)` dan `Force Kill (SIGKILL)`, panggil `resume_game_process` dulu sebelum terminasi dan hapus marker `.paused`.
  3. Wire CLI di `src/main.sh`, `src/core/05_cli_help.sh`, dan `completions/gamectl.bash`:
     - `gamectl pause <pid|dir|title>`, `gamectl resume <pid|dir|title>`, `gamectl toggle-pause <pid|dir|title>`, dan `gamectl live <pause|resume|toggle-pause|status|attach> ...` (siap untuk keybind Wayland/Gamescope).
- **Definition of Done (DoD)**:
  - Proses sintetis (`sleep`) berhasil di-pause (state `T` + marker `.paused`), di-resume (kembali running + marker terhapus), dan di-terminate bersih meski sedang dalam state paused.
  - Jalur cgroup v2 `freeze`/`thaw` terverifikasi via mock `systemctl`.

### [x] Packet 44B-3: In-Prefix Trainer Launcher (`pfx run`, `.trainers/`, `gamectl trainer`, `PROTON_REMOTE_DEBUG_CMD`)
- **Target Files**: `src/runners/41_proton_prefix.sh`, `src/runners/55_live_control.sh`, `src/runners/50_launcher.sh`, `src/runners/53_process_hud.sh`, `src/core/05_cli_help.sh`, `src/main.sh`, `completions/gamectl.bash`, `tests/test_remediation.sh`
- **Langkah Teknis**:
  1. Perluas `manage_prefix()` di `src/runners/41_proton_prefix.sh`:
     - Tambah aksi `run`: `gamectl pfx <game_dir> run <exe_path> [args...]`.
     - Validasi `[ -f "$exe_path" ]`, tolak kontrol karakter/empty path, gunakan `prepare_windows_runner_env()` dengan `WINEPREFIX="$GAMECTL_WIN_PFX_DIR"` dan dispatch `umu` / `proton run` / `wine` (identik dengan kontrak `winecfg|regedit|cmd`).
     - Perbarui pesan `Usage:` & daftar supported actions.
  2. Tambahkan di `src/runners/55_live_control.sh`:
     - `list_game_trainers <game_dir>`: pindai `$game_dir/.trainers/` (maks depth 2) untuk `.exe` / executable reguler, validasi `validate_tui_fields` dan audit symlink traversal.
     - `launch_game_trainer <game_dir> [trainer_path] [--force] [--dry-run]`:
       - Enforce `detect_game_anticheat` (hard-stop kecuali `--force`) dan `_live_ensure_save_snapshot`.
       - Jika game aktif dengan `SANDBOXED=1`, tampilkan peringatan namespace sandbox.
       - Jika `trainer_path` kosong di TTY, buka pemilih `fzf` atas `list_game_trainers "$game_dir"`.
       - Jika target `.exe`/PE -> panggil `manage_prefix "$game_dir" run "$trainer_path"`; jika Linux native executable -> jalankan dengan `cd "$game_dir"`.
     - `prepare_launch_trainer_env <game_dir>`: jika `GAMECTL_TRAINER_EXE` diset, validasi file + Anti-Cheat Hard-Stop + Auto Save-Snapshot Gate lalu ekspor `PROTON_REMOTE_DEBUG_CMD="$GAMECTL_TRAINER_EXE"`.
  3. Hubungkan 1 baris `prepare_launch_trainer_env "$gdir"` di `src/runners/50_launcher.sh` (hanya aktif jika `[ -n "${GAMECTL_TRAINER_EXE:-}" ]`, menjaga `50_launcher.sh <= 600 LOC`).
  4. Tambah opsi `Launch Trainer (.trainers/ / In-Prefix)` di `src/runners/53_process_hud.sh` dan wire `gamectl trainer <game_dir> [trainer_path] [--force] [--dry-run]` di `src/main.sh`, `src/core/05_cli_help.sh`, dan `completions/gamectl.bash`.
- **Definition of Done (DoD)**:
  - `gamectl pfx <dir> run <trainer.exe>` mengeksekusi biner di dalam `WINEPREFIX="$dir/pfx"` dengan runner yang sama.
  - `gamectl trainer` menolak game ber-Anti-Cheat secara default, membuat save snapshot sebelum run, mendukung `--dry-run`, dan `GAMECTL_TRAINER_EXE` menyuntikkan `PROTON_REMOTE_DEBUG_CMD` pada launch Proton.

### [x] Packet 44B-4: External Tool Bridge (`scanmem`/`PINCE`/`ceserver`), `doctor` Layer 8 Probe & Full Verification
- **Target Files**: `src/runners/55_live_control.sh`, `src/runners/53_process_hud.sh`, `src/diagnostics/60_doctor.sh`, `tests/test_remediation.sh`, `DEVELOPMENT.md`, `bin/gamectl`
- **Langkah Teknis**:
  1. Implementasikan `attach_external_tool <selector> <scanmem|pince|ceserver> [--force] [--dry-run]` di `src/runners/55_live_control.sh`:
     - Validasi tool (`scanmem`, `PINCE`/`pince`, `ceserver`); jika tidak terpasang di `PATH`, tampilkan pesan `[OPT]` + instruksi instalasi dan return non-zero bersih.
     - Enforce `detect_game_anticheat` (hard-stop kecuali `--force`), `_live_ensure_save_snapshot`, peringatan `SANDBOXED=1`, dan peringatan `ptrace_scope` jika `>= 1`.
     - Resolve target PID via `resolve_game_target_pid`, lalu jalankan `scanmem -p "$target_pid"`, `PINCE`, atau `ceserver` (atau simulasi penuh pada `--dry-run`).
  2. Tambah opsi `Attach External Tool (scanmem / PINCE / ceserver)` di `src/runners/53_process_hud.sh` (picker `fzf` menampilkan status `[READY]`/`[OPT]` tiap tool).
  3. Perbarui Layer 8 di `src/diagnostics/60_doctor.sh`:
     - Tambahkan probe `Yama ptrace_scope` via `read_ptrace_scope()`: `0` -> `[READY]` (`pass_cnt`), `1` -> `[INFO]` (parent/child attach supported, tidak menambah `warn_cnt`), `2`/`3` -> `[WARN]` (`warn_cnt`).
     - Tambahkan baris opsional `Live Tools` (`scanmem`, `PINCE`, `ceserver`): `[READY]` jika ada atau `[OPT]` jika belum terpasang (tidak menambah `warn_cnt`/`miss_cnt`).
  4. Tambahkan contract tests WP44B di `tests/test_remediation.sh`:
     - Test 48: Real Child-PID Resolver (`GAMECTL_PROC_ROOT` + cgroup mock) & Boilerplate Wine Filter.
     - Test 49: Instant Pause/Resume (`SIGSTOP`/`SIGCONT` proses nyata + cgroup `freeze`/`thaw` mock + auto-resume on stop/kill).
     - Test 50: In-Prefix Trainer (`pfx run`, `.trainers/` registry, `PROTON_REMOTE_DEBUG_CMD`, Anti-Cheat Hard-Stop & Auto Save-Snapshot Gate).
     - Test 51: External Tool Bridge (`scanmem`/`PINCE`/`ceserver` mock, sandbox & `ptrace_scope` warnings) + `doctor` Layer 8 `ptrace_scope` probe.
  5. Perbarui peta modul di `DEVELOPMENT.md`, kompilasi ulang `bin/gamectl` (`./scripts/build.sh`), dan verifikasi penuh:
     - `STRICT_LINT=1 make lint` (termasuk `scripts/check_loc_budget.sh`) — Exit 0.
     - `./scripts/build.sh --check` — `[PASS]`.
     - `./tests/test_remediation.sh`, `./tests/test_cli.sh < /dev/null`, `./tests/test_tui_ergonomics.sh`, `./tests/test_depot_filter.sh`, `./tests/test_hubcap.sh`, `python3 -m unittest discover -s tests -p "test_*.py" -v` — seluruhnya Exit 0.
- **Definition of Done (DoD)**:
  - Semua 4 test kontrak WP44B (Test 48-51) dan seluruh suite regresi lulus Exit 0 tanpa melemahkan assertion lama.
  - Seluruh modul tetap memenuhi anggaran `<= 600 LOC` dan `doctor` tidak memunculkan false-warning ketika tool opsional tidak terpasang.
