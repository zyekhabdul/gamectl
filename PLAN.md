# ACTIVE PLAN: STRANGLER-FIG RUST CORE & TUI EVOLUTION (WP46 - WP49)

- **Governed By**: `docs/SOVEREIGN_ORIGINAL_PURPOSE.md`, `docs/IDEAS.md`
- **Arsitektur Keputusan**: **Strangler Fig Hybrid (Rust Core + Ratatui TUI, Bash sebagai Linux Runtime Driver)**
  - **Mengapa tidak 100% Bash**: 4 modul inti sudah mendekati batas `600 LOC` (`50_launcher.sh` 597, `14_saves.sh` 592, `70_dashboard.sh` 590, `55_live_control.sh` 580); fitur `docs/IDEAS.md` (Windows shared core, `/proc/<pid>/mem` scanner, live `Gauge`/TUI, `gamectl remote` HTTP/WS, `save-diff`) tidak layak dibangun di Bash + `fzf`.
  - **Mengapa tidak Big-Bang Rewrite 100%**: 259 tes regresi (`test_cli.sh` 148, `test_remediation.sh` 68, `unittest` 43) menjaga stabilitas orkestrasi Linux (`umu-run`, `proton`, `bwrap`, `systemd-run`, `wineserver`, `innoextract`). Logic berat, UX, dan fitur lintas-OS dimigrasikan bertahap ke Rust sementara Bash tetap mengurus eksekusi runner Linux hingga fase Windows.
- **Baseline Terpasang Saat Ini (Pre-WP46)**:
  - `crates/gamectl-tui` (`bin/gamectl-tui`, `scripts/build-tui.sh`, `Makefile` `build-tui`, `install.sh`, routing `src/main.sh`, tab `4 Live HUD` auto-tail `250ms` + bypass `fzf` HUD via `50_launcher.sh` `--no-hud`) sudah aktif dan lulus verifikasi penuh.
  - Item Tier 1 `docs/IDEAS.md` yang sudah selesai di WP sebelumnya: `WP44A` (Store-Aware Action Palette, Epic/GOG Freebies Radar) & `WP44B` (`Real Child-PID`, `SIGSTOP/SIGCONT`, `gamectl trainer`, `scanmem/PINCE/ceserver` bridge, `ptrace_scope` probe).
- **Kendala Toolchain Lokal**: Kompilasi Rust di host `thinkpad-arch` (`rustc 1.100.0` / `libLLVM.so.23.1`) wajib memakai `CARGO_BUILD_JOBS=1` dan `CARGO_PROFILE_DEV_DEBUG=0` (sudah di-enforce di `scripts/build-core.sh` dan `scripts/build-tui.sh`).

---

## URUTAN PRIORITAS WORK PACKET AKTIF

1. **WP46 — Native Ratatui Cockpit Completion, Fast Rust Library Scanner & Packaging Parity** *(Prioritas #1 — Dampak Tertinggi UX & Performa)*
2. **WP47 — Modern Linux Runtime Pipeline, Multi-Channel Proton & Sovereign Profile** *(Prioritas #2 — Sisa Tier 1 `docs/IDEAS.md`)*
3. **WP48 — Native Memory Engine (`crates/gamectl-mem`), Cheat Wizard & Save Time-Machine** *(Prioritas #3 — Tier 2 `docs/IDEAS.md`)*
4. **WP49 — Windows Shared Core (`x86_64-pc-windows-msvc`), Phone Mini-Deck & Ephemeral CoW** *(Prioritas #4 — Tier 2/3 Cross-Platform)*

---

# WORK PACKET 46: NATIVE RATATUI COCKPIT COMPLETION & FAST RUST SCANNER

- **Track**: UX / Performance / Distribution Parity (WP46)
- **Status**: DONE [6/6 PACKETS DONE]
- **Target Files**:
  - **Rust (`crates/gamectl-core/`, `crates/gamectl-tui/`)**: scanner JSON/TSV di `gamectl-core`, native tabs (`Store`, `Downloads`, `System`, `Settings`) + mouse capture di `gamectl-tui`.
  - **Bash, Packaging & CI**: `src/steam/20_discovery.sh`, `completions/gamectl.bash`, `packaging/arch/PKGBUILD`, `packaging/aur-git/PKGBUILD`, `packaging/debian/build-deb.sh`, `flake.nix`, `.github/workflows/ci.yml`, `.github/workflows/release.yml`, `tests/test_cli.sh`.

### [x] Packet 46-0 (Baseline): Multi-Pane Ratatui Prototype, Entrypoint Routing & Auto-Tail Live HUD
- **Status**: DONE — Terverifikasi (`cargo test 4/4`, `clippy 0 warnings`, E2E PTY `Launch -> 4 Live HUD`, `test_cli.sh 148/148`, `test_remediation.sh 68/68`, `unittest 43/43`).

### [x] Packet 46-1: Native Fast Library Scanner (`gamectl-core scan`) & Sub-50ms TUI Startup
- **Status**: DONE — `gamectl-core` CLI dipecah modular ke `src/bin/cli/{mod,common,epic,gog,scan}.rs` + `crates/gamectl-core/src/scan.rs`; `gamectl-tui/src/data.rs` memprioritaskan `gamectl-core scan --tsv` dan `crates/gamectl-tui/src/{app.rs,main.rs}` direfaktor ke unified `AppEvent` bus + `InputReader` guard. Cold scan turun dari `625–671 ms` menjadi `64.31 ms` cold / `6.22–7.05 ms` warm, dan render list game real-PTY di `gamectl-tui` turun dari `252 ms` menjadi `7.44–8.76 ms` (vs `604.47 ms` fallback Bash). Terverifikasi: `cargo test` (`43` core + `6` tui), `unittest 44/44`, `test_cli.sh 148/148`, `test_remediation.sh 68/68`.
- **Masalah**: `gamectl-tui` saat ini memanggil subprocess `bin/gamectl --list` (`src/steam/20_discovery.sh`, 453 LOC) yang memakan `1.5s–5s` pada cold cache karena banyak fork subshell Bash.
- **Langkah Teknis**:
  1. Tambahkan modul scanner lintas-library (`~/Games`, `~/.config/gamectl/libraries`, Steam `libraryfolders.vdf` + `appmanifest_*.acf`, `goggame-*.info` / `gog_installed.json`, Epic/Amazon manifests) di `crates/gamectl-core` (`gamectl-core scan --json|--tsv`) dengan kontrak deduplikasi symlink & validasi kontrol karakter identik dengan `20_discovery.sh`.
  2. Gunakan `gamectl-core scan --tsv` langsung di `crates/gamectl-tui/src/data.rs` (fallback ke `gamectl --list` bila `gamectl-core` belum tersedia).
  3. Tambahkan parity test di `tests/test_tui_safety.py` / `cargo test` membandingkan hasil scan Rust vs `20_discovery.sh`.
- **Definition of Done (DoD)**:
  - Cold scan library turun dari `>1.5s` menjadi `<100ms` dan seluruh test scanner (`test_tui_safety.py`, `test_cli.sh`) lulus Exit 0.

### [x] Packet 46-2: Native Tab `3 Downloads` (Live `Gauge` Progress + Controls)
- **Status**: DONE — `crates/gamectl-tui/src/downloads.rs` membaca langsung `$XDG_RUNTIME_DIR/{depot_dl_*,staging/*}` (`status.info` + tail 10 baris `download.log` + deteksi `PAUSED`/`STALLED`) dan Steam `appmanifest_*.acf`; `ui.rs` merender split-pane daftar download + Ratatui `Gauge` real-time; `app.rs`/`main.rs` menambahkan kontrol native `p` (`SIGSTOP`/`SIGCONT`) dan `x` (`SIGTERM` + cleanup aman dalam `runtime_dir`). Terverifikasi: `cargo test` (`10/10` tui), `unittest 45/45` (termasuk real-PTY `test_gamectl_tui_native_downloads_tab_gauge_pause_and_cancel`), `test_remediation.sh 68/68`, `test_cli.sh 148/148`, `check_loc_budget.sh`.
- **Masalah**: Tab `3 Downloads` saat ini masih memanggil `gamectl downloads` (keluar ke `fzf`).
- **Langkah Teknis**:
  1. Baca langsung `$XDG_RUNTIME_DIR/staging/*/{status.info,download.log}` dan Steam `appmanifest_*.acf` (`StateFlags`, `BytesDownloaded`, `BytesToDownload`) di `crates/gamectl-tui/src/data.rs` tiap tick `250ms`.
  2. Render list download aktif + Ratatui `Gauge` (persen, MB/GB, status `RUNNING`/`PAUSED`/`STALLED`, tail 10 baris `download.log`) di tab `3 Downloads`.
  3. Tambahkan kontrol langsung: `p` Pause/Resume (`SIGSTOP`/`SIGCONT` ke PID downloader), `x` Cancel/Cleanup staging.
- **Definition of Done (DoD)**:
  - Download progress ter-render real-time di tab `3 Downloads` tanpa keluar ke `fzf`, terverifikasi lewat PTY & unit test parser staging/ACF.

### [x] Packet 46-3: Native Tab `2 Store` (Search, Freebies Radar, Owned Epic/GOG & Install)
- **Status**: DONE — `crates/gamectl-tui/src/store.rs` + `ui_tabs::render_store` menyediakan `[Search] [Freebies] [Owned]` async (`StoreLoaded`), badge `[INSTALLED]`/`[AVAILABLE]` & `[GAME]`/`[DLC]`/`[FREEBIE]`, serta spawner install background (`i`/`Enter`) dengan lompat otomatis ke tab `3 Downloads` tanpa `fzf`. Terverifikasi unit test `store::tests` + real-PTY `test_gamectl_tui_native_store_tab_search_freebies_owned_and_install`.
- **Masalah**: Tab `2 Store` masih keluar dari Ratatui ke `fzf` (`search`, `store-hub`, `epic free`, `gog free`).
- **Langkah Teknis**:
  1. Pindahkan state input pencarian + fetch async (`background thread`) untuk Steam Store API + ProtonDB, Epic/GOG Freebies (`gamectl epic free --json`, `gamectl gog free --json`), dan Owned Libraries (`gamectl epic list --json`, `gamectl gog list --json`) ke dalam tab `2 Store`.
  2. Sediakan sub-view switchable (`[Search] [Freebies] [Owned]`) + badge `[INSTALLED]` / `[AVAILABLE]` + tipe `GAME`/`DLC`, serta tombol `[i] Install` yang langsung men-spawn `gamectl download` / `store download` lalu memindahkan fokus ke tab `3 Downloads`.
- **Definition of Done (DoD)**:
  - Pencarian game, cek freebies, dan trigger install berjalan penuh di dalam Ratatui tanpa fallback `fzf`.

### [x] Packet 46-4: Native Tab `5 Settings` & `6 System` (Logs Viewer, Doctor Audit & Guided Setup)
- **Status**: DONE — `crates/gamectl-tui/src/system.rs` + `ui_tabs::{render_settings, render_system}` menghadirkan onboarding readiness banner (`GBE`/`Win Runner`/`ScreamAPI`), tombol 1-tekan setup, edit `persona`/`wrappers`/`libraries` atomik langsung di Ratatui, auto-tail `$XDG_RUNTIME_DIR/gamectl.log` + filter `ALL|INFO|WARN|ERROR`, audit `gamectl doctor` scrollable, serta `EnableMouseCapture`/`DisableMouseCapture` (klik tab `1..6`, klik baris, scroll wheel). Terverifikasi `cargo test` (`15/15` tui), `unittest 47/47`, `test_remediation.sh 68/68`, `test_cli.sh 148/148`, `check_loc_budget.sh`.
- **Masalah**: Pemula yang melihat `GBE:PARTIAL` atau `Win Runner: MISSING` belum dipandu satu layar dengan tombol aksi langsung; viewer `logs` & `doctor` masih keluar ke terminal/fzf.
- **Langkah Teknis**:
  1. Render `$XDG_RUNTIME_DIR/gamectl.log` secara auto-tail + filter level (`INFO`/`WARN`/`ERROR`) dan hasil `gamectl doctor` dalam panel scrollable di tab `6 System`.
  2. Di tab `5 Settings` (dan banner onboarding saat komponen kurang), tampilkan status interaktif + tombol 1-tekan untuk `Install GE-Proton`, `Setup GBE Fork`, `Setup ScreamAPI`, edit `Global LAN Persona`, `Wrappers`, dan `Custom Library Paths` langsung di Ratatui.
  3. Aktifkan `EnableMouseCapture` di `crossterm` untuk klik tab `1-6`, pilih baris list, dan scroll wheel di Live HUD & Logs.
- **Definition of Done (DoD)**:
  - Seluruh tab `1..6` di `gamectl-tui` beroperasi penuh secara native (mouse + keyboard) tanpa melompat ke `fzf`.

### [x] Packet 46-5: Packaging, Completions & CI/Release Parity untuk `gamectl-tui`
- **Status**: DONE — `gamectl-tui` integrated across CI, multi-arch release, Arch/AUR/Debian/Nix packaging, bash completions, and `tests/test_cli.sh` contracts.
- **Masalah**: `packaging/` (`PKGBUILD`, `build-deb.sh`, `flake.nix`), `completions/gamectl.bash`, dan `.github/workflows/` belum menyertakan `gamectl-tui` maupun subcommand baru (`store-hub`, `--legacy-tui`, `live stop|kill`).
- **Langkah Teknis**:
  1. Tambahkan build & install `gamectl-tui` pada `packaging/arch/PKGBUILD`, `packaging/aur-git/PKGBUILD`, `packaging/debian/build-deb.sh`, `flake.nix`, `.github/workflows/ci.yml`, dan `.github/workflows/release.yml` (asset `gamectl-tui-linux-x86_64` / `aarch64` + `SHA256SUMS`).
  2. Sinkronkan `completions/gamectl.bash` untuk `store-hub`, `--legacy-tui`, `tui`, dan `live <stop|kill>`.
  3. Perbarui `tests/test_cli.sh` (kontrak packaging + completion sync + `install.sh` asset parity untuk `gamectl-tui`).
- **Definition of Done (DoD)**:
  - `make lint`, `make test`, dan kontrak packaging/CI di `test_cli.sh` lulus Exit 0.

---

# WORK PACKET 47: MODERN LINUX RUNTIME PIPELINE & SOVEREIGN PROFILE (`IDEAS.md` TIER 1)

- **Track**: Runtime Pipeline & Steam-Replacement Retention (WP47)
- **Status**: PLANNED [BACKLOG]
- **Basis**: `docs/IDEAS.md` Domain G (Items 16-20) & Inovasi #5 (`Playtime` + `Achievements`), dengan disiplin `<600 LOC` di modul Bash (logic data baru diletakkan di `gamectl-core` / modul runner terpisah, tidak menumpuk ke `50_launcher.sh` yang sudah `597/600 LOC`).
- **Scope Paket**:
  1. **Packet 47-1 (Kernel & Display Stack)**: Probe `/dev/ntsync` di `60_doctor.sh`, tambah toggle `PROTON_USE_NTSYNC=1`, `PROTON_ENABLE_WAYLAND=1`, `PROTON_ENABLE_HDR=1`, dan `ENABLE_VKBASALT=1` di `40_wrappers.sh`, `45_wrapper_tui.sh`, dan `gamectl-tui` Settings/Wrappers.
  2. **Packet 47-2 (Upscaler & Frame-Gen Opt-in)**: Adapter opsional `lsfg-vk` (`--lsfg` / `lsfg=1`) dan proxy DLL `OptiScaler` di `41_proton_prefix.sh` — wajib melewati **Anti-Cheat Hard-Stop Guard** dan backup atomik `*.orig_gamectl`.
  3. **Packet 47-3 (Multi-Channel Proton Manager)**: Perluas `43_proton_manager.sh` (`555/600 LOC`, pecah helper bila perlu) untuk mendukung channel **`Proton-CachyOS`** di samping `GE-Proton`, dengan probe kapabilitas CPU `x86-64-v3/v4` dan verifikasi SHA checksum rilis.
  4. **Packet 47-4 (Offline Sovereign Profile di `gamectl-core`)**: Akumulasi durasi sesi ke `~/.local/share/gamectl/playtime.json` (dipanggil dari exit hook watchdog + ditampilkan di `gamectl-tui` Game Details) dan **Offline Achievement Watcher** membaca `achievements.json` GBE Fork + toast `notify-send`.

---

# WORK PACKET 48: NATIVE MEMORY ENGINE (`crates/gamectl-mem`), CHEAT WIZARD & SAVE TIME-MACHINE (`IDEAS.md` TIER 2)

- **Track**: In-Gameplay Memory Toolkit & Save Forensics (WP48)
- **Status**: PLANNED [BACKLOG]
- **Basis**: `docs/IDEAS.md` Domain A, Domain D, Inovasi #2/#4/#6, & Section 7.1.
- **Scope Paket**:
  1. **Packet 48-1 (`crates/gamectl-mem` Terpisah)**: Implementasi crate/binary opsional terpisah `gamectl-mem` (`/proc/<pid>/maps` + `/proc/<pid>/mem` untuk `i8..f64`, string, AOB wildcard `??`, multi-pass scan, write & freeze loop `50-250ms` terikat ke lifecycle `active_games/*.info`). Tetap jaga `unsafe_code = "deny"` di `gamectl-core`.
  2. **Packet 48-2 (Guided Cheat Wizard & `±256B` Struct Explorer di `gamectl-tui`)**: Wizard step-by-step + tabel live neighbor `i32`/`f32` berkedip di `gamectl-tui` + format portabel `$gdir/.cheats.json` (build-hash `AppID + SHA-256` verified) + importer subset `.CT` XML -> toggle `ON/OFF` ala `DeckyTrainers`.
  3. **Packet 48-3 (Save Time-Machine & `gamectl save-diff`)**: Named checkpoint (`pre-cheat`, `before-boss`), `--reflink=auto` branching (`14_saves.sh` atau subcommand Rust di `gamectl-core` karena `14_saves.sh` sudah `592/600 LOC`), serta offline diff tool (`JSON`/`INI`/`SQLite`/biner mentah) antar snapshot.

---

# WORK PACKET 49: WINDOWS SHARED CORE, PHONE MINI-DECK & EPHEMERAL COW (`IDEAS.md` TIER 2/3)

- **Track**: Cross-Platform Windows & Ecosystem Differentiators (WP49)
- **Status**: PLANNED [BACKLOG]
- **Basis**: `docs/IDEAS.md` Domain H, Inovasi #1/#3/#7/#8, dan superseding `docs/archive/RFC_WINDOWS_SUPPORT.md`.
- **Scope Paket**:
  1. **Packet 49-1 (Windows Shared Core & TUI)**: Build `gamectl-core` & `gamectl-tui` target `x86_64-pc-windows-msvc`, wrapper tipis `gamectl.cmd` / `gamectl.ps1`, Win32 Job Objects, `NtSuspendProcess`/`NtResumeProcess`, NTFS Directory Junction tanpa hak Admin, serta `gamectl-mem.exe` terisolasi untuk mencegah false-positive Windows Defender.
  2. **Packet 49-2 (Phone Companion Mini-Deck `gamectl remote`)**: Ephemeral HTTP/WebSocket micro-server di `gamectl-core` dengan QR code + PIN sekali pakai untuk control tanpa Alt-Tab (Pause/Resume, Freeze toggles, Quick Save, Live Log).
  3. **Packet 49-3 (Ephemeral CoW & Telemetry)**: Mode `launch --ephemeral` (`fuse-overlayfs` / Btrfs snapshot dengan prompt Commit/Discard saat exit), `cgroups v2` `MemoryHigh` anti-OOM guard + live RAM/CPU chart di `gamectl-tui` `4 Live HUD`, dan hook opsional `gpu-screen-recorder`.

---

# ARCHIVE: COMPLETED WORK PACKETS (WP45 & WP44A)

# WORK PACKET 45: NATIVE RUST GOG ENGINE (`gamectl-core gog`) & STANDALONE GOG ADAPTER

- **Track**: Feature / Sovereign Standalone Multi-Store Engine (WP45 — Opsi A Full Native GOG)
- **Status**: COMPLETED [5/5 PACKETS] — Terverifikasi Lokal (`cargo test 25/25`, `test_cli.sh 148/148`, `test_remediation.sh 59/59`, `unittest 42/42`, `STRICT_LINT=1 make lint`)
- **Urutan Kerja**: **WP45 (SELESAI)** -> **WP44A (Aktif berikutnya, agar TUI Hub `Ctrl-A` langsung mendukung Epic & GOG native sekaligus)**.
- **Prasyarat**: WP44B (`a290fd8`, terverifikasi `STRICT_LINT=1 make lint`, `test_remediation.sh 57/57`, `test_cli.sh 148/148`, `unittest 42/42`, `cargo test --locked 14/14` di `serv-001`).
- **Basis**: `docs/SOVEREIGN_ORIGINAL_PURPOSE.md` dan `DECISIONS.md` (`ADR-001..ADR-028`).
- **Target Files**:
  - **Rust (`crates/gamectl-core/`)**: `src/lib.rs`, `src/bin/gamectl-core.rs`, `src/gog/mod.rs`, `src/gog/md5.rs`, `src/gog/auth.rs`, `src/gog/api.rs`, `src/gog/manifest.rs`, `src/gog/download.rs` (zero perubahan `Cargo.toml`/`Cargo.lock` — zero third-party deps baru).
  - **Bash & Docs**: `src/stores/00_store_interface.sh`, `src/stores/20_store_gog.sh`, `src/stores/30_store_epic.sh`, `src/diagnostics/60_doctor.sh`, `src/core/05_cli_help.sh`, `completions/gamectl.bash`, `tests/test_remediation.sh`, `bin/gamectl`, `bin/gamectl-core`.

---

## 1. Arsitektur, Zero-Dependency & Batasan LOC (`scripts/check_loc_budget.sh`)

- **Zero Crate Baru**: `flate2`, `reqwest` (`rustls-tls`, `stream`), `tokio`, `futures`, `serde`, `serde_json`, `thiserror` sudah tersedia di `crates/gamectl-core/Cargo.toml`. MD5 untuk verifikasi chunk Galaxy v2 ditulis sebagai pure safe Rust RFC 1321 (`src/gog/md5.rs`, ~70 baris, `#![deny(unsafe_code)]`, diuji terhadap 7 official RFC 1321 test vectors).
- **Dual Delivery Path GOG (Realitas Protokol)**:
  - **Windows / macOS (`--platform windows|osx`)**: GOG Galaxy v2 Content System (`content-system.gog.com/products/{id}/os/{os}/builds?generation=2` -> build & depot manifest zlib -> `secure_link` -> parallel zlib chunk download + verifikasi `compressedMd5` & `md5` -> langsung tulis file ke `target_dir`, **tanpa `innoextract`**).
  - **Linux Native (`--platform linux`)**: GOG tidak menyediakan build `os/linux` di Galaxy v2 -> ambil link installer resmi terautentikasi dari `api.gog.com/products/{id}?expand=downloads` -> stream download installer `.sh` ke staging -> serahkan ke `install_gog_offline` (`src/stores/21_gog_installer.sh`) yang mengekstrak MojoSetup via `unzip`/`7z` + audit symlink.
- **Anggaran LOC Bash (`DEFAULT_MAX_LOC = 600`)**:
  - `src/stores/00_store_interface.sh`: `219 / 600` -> pindahkan `resolve_gamectl_core_bin()` dari `30_store_epic.sh` ke sini (karena `20_store_gog.sh` di-load sebelum `30_store_epic.sh` di `scripts/build.sh` dan `00_store_interface.sh`), target `~255 / 600`.
  - `src/stores/20_store_gog.sh`: `159 / 600` -> tambah engine routing `gamectl-core`, `gog list`, `gog free`, dan unlock public `gog search`, target `<= 350 / 600`.
  - `src/stores/30_store_epic.sh`: `288 / 600` -> hapus duplikat `resolve_gamectl_core_bin()` (sekarang di `00_store_interface.sh`, dengan guard kompatibilitas bila di-source standalone), target `<= 260 / 600`.
  - `src/diagnostics/60_doctor.sh`: `470 / 600` -> perluas probe `gamectl-core` untuk melaporkan dukungan `epic + gog`, target `<= 485 / 600`.
- **Kendala Build Node**: Kompilasi/test Rust + `STRICT_LINT=1 make lint` + `test_cli.sh` dieksekusi di `serv-001:~/jobs/gamectl-build/` (workaround `rustc`/`shellcheck`/`curl file://` segfault di `thinkpad-arch`) dengan `export RUSTC="$(rustup which rustc)"`, lalu binary `bin/gamectl-core` disalin ke lokal dan di-symlink ke `~/.local/bin/gamectl-core`.

---

## 2. Invarian Keamanan & Auth (Sensitive Surface)

1. **OAuth2 GOG Galaxy (`auth.gog.com`)**:
   - Browser login resmi (`https://auth.gog.com/auth?client_id=46899977096215655&redirect_uri=https%3A%2F%2Fembed.gog.com%2Fon_login_success%3Forigin%3Dclient&response_type=code&layout=client2`), user copy-paste authorization `code` (atau seluruh URL redirect `on_login_success?origin=client&code=...` -> parser otomatis ekstrak parameter `code=`). **Zero CAPTCHA / 2FA bypass**.
   - Token disimpan terisolasi di `${GAMECTL_GOG_AUTH_FILE:-${XDG_CONFIG_HOME:-$HOME/.config}/gamectl/gog_auth.json}` via atomic temp write + `chmod 0600` (identik dengan `epic_auth.json`), plus dukungan baca fallback read-only dari `~/.config/gogdl/auth.json` bila user sudah login `gogdl`.
   - Auto-refresh token (`grant_type=refresh_token`) saat `now + 300 >= expires_at_unix`. `access_token` dan `refresh_token` dilarang muncul di stdout, stderr, atau log.
2. **Path & Integrity Guards**:
   - Semua path file di manifest depot v2 wajib melewati `sanitize_relative_path` (tolak `..`, absolute path, Windows drive prefix, empty path).
   - Semua chunk diverifikasi MD5 (`compressedMd5` sebelum inflate, `md5` setelah inflate bila tersedia); mismatch atau HTTP 401/403 memicu refresh `secure_link` + retry terbatas (maks 3x, bukan infinite loop).
   - Cloud Save Sync (`gamectl gog sync`) tetap memerlukan `gogdl` dan melaporkan batasannya dengan jujur (tidak di-mock palsu).
3. **Scanner Metadata Continuity**:
   - Setelah `gamectl-core gog install` selesai, tulis `.gog_id` (jika depot belum menyertakan `goggame-<id>.info`) + `.gamectl_title` di `target_dir` serta catat entry di `${GAMECTL_GOG_INSTALLED_FILE:-~/.config/gamectl/gog_installed.json}` agar `scan_installed_games --store GOG` (`src/steam/20_discovery.sh`) langsung mengenali game tersebut.

---

## 3. Rencana Eksekusi Detail WP45 (Packet 45-1 .. 45-5)

### [x] Packet 45-1: Pure-Rust MD5 (`src/gog/md5.rs`) & GOG OAuth2 Auth (`src/gog/auth.rs`)
- **Target Files**: `crates/gamectl-core/src/gog/mod.rs`, `crates/gamectl-core/src/gog/md5.rs`, `crates/gamectl-core/src/gog/auth.rs`
- **Langkah Teknis**:
  1. Implementasikan `md5_hex(data: &[u8]) -> String` (pure safe Rust RFC 1321, `#![deny(unsafe_code)]`) beserta unit tests untuk 7 official RFC 1321 test vectors.
  2. Implementasikan di `src/gog/auth.rs`:
     - `GogSession`, `gog_auth_url()`, `extract_auth_code(raw: &str)` (terima raw code ATAU full redirect URL `on_login_success?...&code=...`),
     - `gog_session_file_path()`, `gogdl_auth_file_path()`, `load_gog_session_from_disk()`, `save_gog_session_to_path()` (atomic temp write + mode `0o600`),
     - `parse_gog_oauth_response()`, `exchange_gog_code()`, `refresh_gog_session()`, `ensure_valid_gog_session()`, `safe_gog_status_summary()`.
  3. Tambahkan unit tests offline: code/URL extraction, atomic `0o600` save/load, token response parsing & error redaction, serta fallback compatibility format `gogdl`.
- **Definition of Done (DoD)**:
  - 7 RFC 1321 MD5 vectors dan seluruh unit tests OAuth GOG lulus `cargo test --locked`.

### [x] Packet 45-2: GOG Library API & Galaxy v2 Manifest Parser (`src/gog/api.rs`, `src/gog/manifest.rs`)
- **Target Files**: `crates/gamectl-core/src/gog/api.rs`, `crates/gamectl-core/src/gog/manifest.rs`
- **Langkah Teknis**:
  1. Implementasikan di `src/gog/api.rs`:
     - `fetch_owned_game_ids` (`GET https://embed.gog.com/user/data/games` dengan Bearer token).
     - `fetch_owned_catalog` (`GET https://embed.gog.com/account/getFilteredProducts?mediaType=1&page=<n>` paginated + fallback `api.gog.com/products?ids=...` batch 50 ID) -> emit `Vec<GogCatalogItem>` (`id`, `title`, `platforms`, `slug`).
     - `fetch_product_builds` (`GET https://content-system.gog.com/products/{id}/os/{os}/builds?generation=2`).
     - `fetch_secure_link` (`GET https://content-system.gog.com/products/{id}/secure_link?_version=2&generation=2&path=/`) + `build_chunk_url(url_format, params, compressed_md5)` dengan format path `{AA}/{BB}/{compressedMd5}`.
     - `fetch_linux_installer_urls` (`GET https://api.gog.com/products/{id}?expand=downloads` -> pilih installer Linux `.sh` + resolve final redirect URL).
  2. Implementasikan di `src/gog/manifest.rs`:
     - `decompress_zlib_or_raw(bytes: &[u8]) -> Result<Vec<u8>>` untuk meta/depot manifest Galaxy v2.
     - `parse_v2_build_meta(bytes: &[u8], language: &str) -> Result<GogBuildMeta>` (ekstrak `baseProductId`, `installDirectory`, `depots[]` terfilter bahasa default `en-US` / `*` + `productId` + `manifest` hash + `size` + `compressedSize`).
     - `parse_v2_depot_manifest(bytes: &[u8]) -> Result<GogDepotManifest>` (ekstrak `depot.items[]` tipe `DepotFile` / `DepotDirectory` dengan `path`, `chunks[] { compressedMd5, md5, compressedSize, size }`, `flags`).
  3. Tambahkan unit tests offline dengan fixture JSON terkompresi zlib untuk build meta, depot manifest, `secure_link` URL templating, dan rejection path traversal.
- **Definition of Done (DoD)**:
  - Parser build meta & depot manifest Galaxy v2 mem-parse fixture zlib dengan benar dan menolak path traversal.

### [x] Packet 45-3: GOG Parallel Chunk Downloader, Linux Installer Fetcher & CLI Wiring (`src/gog/download.rs`, `src/lib.rs`, `src/bin/gamectl-core.rs`)
- **Target Files**: `crates/gamectl-core/src/gog/download.rs`, `crates/gamectl-core/src/lib.rs`, `crates/gamectl-core/src/bin/gamectl-core.rs`
- **Langkah Teknis**:
  1. Implementasikan di `src/gog/download.rs`:
     - `download_and_install_v2(...)`: buat direktori target, kumpulkan seluruh unique chunk (`compressedMd5`), download paralel (`Semaphore(8)`, cache `.gamectl_gog_chunks/` untuk resume, refresh `secure_link` + retry max 3x saat 401/403/network), verifikasi `md5_hex(&compressed) == chunk.compressed_md5`, inflate via `flate2::read::ZlibDecoder`, verifikasi `md5_hex(&raw) == chunk.md5` (bila non-empty), rakit seluruh file melewati `sanitize_relative_path`, bersihkan `.gamectl_gog_chunks/`, tulis `.gog_id` (jika belum ada `goggame-*.info`) + `.gamectl_title`, dan catat entry di `gog_installed.json`.
     - `download_linux_installer(...)`: stream installer `.sh` terautentikasi ke `<dest_file>` dengan progress ringkas & cleanup partial file jika gagal.
  2. Wire top-level subcommand `gog` di `src/lib.rs` dan `src/bin/gamectl-core.rs`:
     - `gamectl-core gog auth-url`
     - `gamectl-core gog auth [--code <code_or_url>] [--json <session_file>]`
     - `gamectl-core gog status`
     - `gamectl-core gog list [--json]`
     - `gamectl-core gog info <product_id> [--platform <windows|osx|linux>] [--json]`
     - `gamectl-core gog install <product_id> --dir <target_dir> [--platform <windows|osx|linux>] [--lang <en-US>] [--dry-run]`
     - `gamectl-core gog download-installer <product_id> --out <file> [--platform <linux|windows>]`
     - `gamectl-core gog manifest-inspect <file>`
  3. Tambahkan unit tests CLI arg parser (`parse_gog_auth_args`, `parse_gog_install_args`, `cmd_gog_manifest_inspect`).
- **Definition of Done (DoD)**:
  - Semua subcommand `gamectl-core gog ...` ter-wire penuh, `cargo clippy --locked --all-targets -- -D warnings` bersih, dan seluruh unit tests Rust lulus.

### [x] Packet 45-4: Bash Store Adapter Integration (`00_store_interface.sh`, `20_store_gog.sh`, `30_store_epic.sh`, `60_doctor.sh`, `05_cli_help.sh`, `gamectl.bash`)
- **Target Files**: `src/stores/00_store_interface.sh`, `src/stores/20_store_gog.sh`, `src/stores/30_store_epic.sh`, `src/diagnostics/60_doctor.sh`, `src/core/05_cli_help.sh`, `completions/gamectl.bash`
- **Langkah Teknis**:
  1. Pindahkan `resolve_gamectl_core_bin()` ke `src/stores/00_store_interface.sh` agar dapat dipakai bersama oleh `20_store_gog.sh` dan `30_store_epic.sh` (simpan guard kompatibilitas bila `30_store_epic.sh` di-source standalone).
  2. Perbarui `src/stores/20_store_gog.sh`:
     - `_gog_resolve_cli`: dukung `GAMECTL_GOG_ENGINE=auto|core` (`core` paksa `gamectl-core`; `auto` cek `gogdl -> lgogdownloader -> gamectl-core` selaras `_epic_resolve_cli` dan menjaga kompatibilitas test WP39).
     - `_gog_auth_session_present`: cek `${GAMECTL_GOG_AUTH_FILE:-$xdg_cfg/gamectl/gog_auth.json}` selain `gogdl`/`lgogdownloader`.
     - `store_gog_status`: tampilkan status `gamectl-core` dan output `gamectl-core gog status`.
     - `store_gog_search`: **unlock public search** -> jika `gogdl`/`lgogdownloader` tersedia bisa search, DAN bila memakai `gamectl-core` / tanpa CLI tetap query API publik `catalog.gog.com/v1/catalog` (dengan `validate_tui_fields` & tagging `INSTALLED`/`AVAILABLE`).
     - `gog_list_owned`: list seluruh library GOG milik user via `gamectl-core gog list --json` (atau `gogdl`/`lgogdownloader`) tanpa argumen query wajib.
     - `gog_free_games [--json] [--refresh]`: radar katalog game gratis publik GOG (`https://catalog.gog.com/v1/catalog?limit=48&price=between:0,0&productType=in:game,pack&order=desc:bestselling`, override `GAMECTL_GOG_FREE_URL`, cache `fetch_cached_json` TTL `1800s`, read-only + browser handoff `storeLink`, zero CAPTCHA bypass).
     - `store_gog_download`: untuk `gamectl-core`:
       - `--platform windows` (default): jalankan `gamectl-core gog install <id> --dir <target_dir> --platform windows`, lalu init `saves/` & prefix (jika Windows) + `invalidate_scan_cache`.
       - `--platform linux`: jalankan `gamectl-core gog download-installer <id> --out <tmp.sh> --platform linux`, lalu serahkan ke `install_gog_offline <tmp.sh> <target_dir>` + hapus temp installer.
     - Wire `gamectl gog <status|auth|auth-url|list|free|search|info|download|sync|install-offline>` di `gog_cli`, `05_cli_help.sh`, dan `completions/gamectl.bash`.
  3. Perbarui probe `gamectl-core` di `src/diagnostics/60_doctor.sh` agar melaporkan dukungan `epic + gog`.
- **Definition of Done (DoD)**:
  - `gamectl gog list|free|search|download|auth|status` berjalan tanpa `gogdl`/`lgogdownloader`, dan seluruh file tetap di bawah batas 600 LOC.

### [x] Packet 45-5: Remote Rust Build (`serv-001`), Contract Tests, Full Verification & ADR Recording
- **Target Files**: `tests/test_remediation.sh`, `bin/gamectl`, `bin/gamectl-core`, `PLAN.md`
- **Langkah Teknis**:
  1. Sinkronkan repo ke `serv-001:~/jobs/gamectl-build/`, jalankan `cargo fmt --check`, `cargo clippy --locked --all-targets -- -D warnings`, `cargo test --locked`, dan `./scripts/build-core.sh --force` (dengan `export RUSTC="$(rustup which rustc)"`).
  2. Tarik `bin/gamectl-core` ke lokal, verifikasi `file`/`ldd`/`./bin/gamectl-core --version`/`./bin/gamectl-core gog status`/`./scripts/build-core.sh --check`, dan pastikan symlink `~/.local/bin/gamectl-core`.
  3. Tambahkan contract tests WP45 di `tests/test_remediation.sh` (mock `gamectl-core` untuk `gog status|list|download`, public `gog search` tanpa CLI eksternal, `gog free` offline fixture + rejection kontrol karakter, serta verifikasi `resolve_gamectl_core_bin` bersama di `00_store_interface.sh`).
  4. Kompilasi ulang `bin/gamectl` (`./scripts/build.sh && ./scripts/build.sh --check`), verifikasi `STRICT_LINT=1 make lint` & `test_cli.sh` di `serv-001`, serta jalankan `test_remediation.sh`, `test_tui_ergonomics.sh`, `test_depot_filter.sh`, `test_hubcap.sh`, dan `python3 -m unittest discover -s tests -p "test_*.py" -v` di lokal.
  5. Catat ADR baru di Obsidian `DECISIONS.md` dan checkpoint di `STATE.md` via `agy-guard checkpoint`.
- **Definition of Done (DoD)**:
  - Seluruh unit tests Rust (`cargo test --locked`), contract tests WP45, dan seluruh suite regresi bash/python lulus Exit 0 tanpa melemahkan assertion lama.
  - `check_loc_budget.sh` dan `STRICT_LINT=1 make lint` lulus Exit 0, serta ADR & `agy-guard checkpoint` tercatat.

---

## WORK PACKET 44A: MULTI-STORE TUI HUB, EPIC & GOG FREEBIES RADAR & STORE-AWARE ACTION PALETTE

- **Track**: Feature / Sovereign Multi-Store & Library UX Unification (WP44A)
- **Status**: COMPLETED [4/4 PACKETS] — Terverifikasi Lokal & Live Radar (`test_cli.sh 148/148`, `test_remediation.sh 63/63`, `unittest 42/42`)
- **Prasyarat**: WP44B (`a290fd8`, Live Process Control, `tui_exec_interactive`, In-Prefix Trainer & External Tool Bridge) + **WP45 (Native Rust GOG Engine)**.
- **Riwayat Selesai**: WP33..WP41 (`597b73f`), WP42 (`05_cli_help.sh`, `21_gog_installer.sh`, `54_lan_mesh.sh`, `crates/gamectl-core/`), WP43 (`72_store_tui.sh`, `gamectl import`, `gamectl lan-share`, `31_epic_screamapi.sh`), `v1.6.0` (`3dcd341`), WP44B (`a290fd8`, `55_live_control.sh`, `tui_exec_interactive`).
- **Basis**: `docs/SOVEREIGN_ORIGINAL_PURPOSE.md` dan `docs/IDEAS.md` (Domain I & Section 6 Tier 1; Playtime Tracker ditunda ke WP terpisah agar `50_launcher.sh` tetap steril).
- **Target Files**: `src/stores/30_store_epic.sh`, `src/tui/72_store_tui.sh`, `src/tui/70_dashboard.sh`, `src/core/05_cli_help.sh`, `completions/gamectl.bash`, `tests/test_remediation.sh`, `bin/gamectl`

---

## 1. Batasan Arsitektur & Anggaran LOC (`scripts/check_loc_budget.sh`)

Audit LOC eksisting (`DEFAULT_MAX_LOC = 600`):
- `src/tui/70_dashboard.sh`: **592 / 600 LOC** (sisa 8 baris) -> **maksimal +5 baris**:
  - Tambah `ctrl-a` pada `--expect` di `dashboard_menu` (memanggil `store_hub_interactive` di `72_store_tui.sh`, tetap mempertahankan item menu `1-7` agar `test_tui_safety.py` tidak terganggu).
  - Tambah `ctrl-a` pada `--expect` di `library_menu` (baca `sel_store` kolom ke-6 lalu panggil `open_store_action_palette`).
- `src/tui/72_store_tui.sh`: **194 / 600 LOC** (sisa 406 baris) -> menampung `store_hub_interactive`, `epic_free_games_interactive`, `browse_epic_owned_interactive`, `build_store_action_palette`, dan `open_store_action_palette` (target akhir `<= 520` LOC).
- `src/stores/30_store_epic.sh`: **289 / 600 LOC** (sisa 311 baris) -> menampung `epic_free_games`, `_epic_parse_free_games_json`, `epic_list_owned`, dan subcommand `free|list` pada `epic_cli` (target akhir `<= 420` LOC).
- `src/runners/50_launcher.sh`: **599 / 600 LOC** -> **tidak disentuh** di WP44A.

---

## 2. Invarian Keamanan & Desain (Wajib)

1. **Zero CAPTCHA / Anti-Bot Bypass**:
   - `epic_free_games` hanya membaca katalog promosi publik `freeGamesPromotions` (tanpa login, tanpa auto-checkout). Klaim tetap melalui handoff browser resmi (`xdg-open`) agar stabil jangka panjang dan bebas pelanggaran anti-bot.
2. **Offline-Safe & Cache-Backed**:
   - `epic_free_games` memakai `fetch_cached_json` (TTL `1800s`, override endpoint `GAMECTL_EPIC_FREE_URL` untuk testing offline). Saat offline dengan cache lama, tampilkan data cache dengan catatan jelas; bila kosong, laporkan gagal bersih tanpa crash.
3. **TUI Stream & TTY Discipline**:
   - Aksi headless dari Action Palette (`ScreamAPI`, `backup_save`, `inject_game`, `store_dispatch ... sync`, `detect-steamstub`, `unpack-stub`, `fetch-art`, `add-to-steam`, `collect-saves`) wajib lewat `tui_run_engine`.
   - Aksi interaktif / TTY penuh (`manage_prefix`, `launch_game_trainer`, `auth_hub_cli epic|gog|amazon|luatools`, `lan_share`, `dev-profile`, `protondb`) wajib lewat `tui_exec_interactive` (WP44B) atau palette `fzf` langsung.
   - Zero arbitrary `--height` pada seluruh pemanggilan `fzf`, zero `eval`, dan wajib validasi semua field TSV via `validate_tui_fields`.

---

## 3. Rencana Eksekusi Detail (Packet 44A-1 - 44A-4)

### [x] Packet 44A-1: Epic Free Games Radar (`gamectl epic free`), Full Owned List (`gamectl epic list`) & GOG Giveaway/Free Non-Demo Radar (`gamectl gog free`)
- **Target Files**: `src/stores/30_store_epic.sh`, `src/core/05_cli_help.sh`, `completions/gamectl.bash`, `tests/test_remediation.sh`
- **Langkah Teknis**:
  1. Tambahkan `_epic_parse_free_games_json` di `src/stores/30_store_epic.sh`:
     - Parse JSON `data.Catalog.searchStore.elements[]` via `jq`:
       - Deteksi promosi aktif (`promotions.promotionalOffers[].promotionalOffers[]` dengan `discountSetting.discountPercentage == 0`) -> `ACTIVE`.
       - Deteksi promosi mendatang (`promotions.upcomingPromotionalOffers[].promotionalOffers[]` dengan `discountSetting.discountPercentage == 0`) -> `UPCOMING`.
     - Bangun `claim_url` dari `catalogNs.mappings[0].pageSlug` / `productSlug` / `urlSlug` (`https://store.epicgames.com/p/<slug>`, fallback `https://store.epicgames.com/free-games`).
     - Emit TSV 5-kolom tervalidasi `validate_tui_fields`: `STATE\tTITLE\tWINDOW\tSLUG\tCLAIM_URL`.
  2. Tambahkan `epic_free_games [--json] [--refresh]`:
     - Fetch via `fetch_cached_json "${GAMECTL_EPIC_FREE_URL:-https://store-site-backend-static.ak.epicgames.com/freeGamesPromotions?locale=en-US&country=US&allowCountries=US}" "epic_free_games" 1800` (hapus cache dulu saat `--refresh`).
     - Mode `--json`: cetak JSON mentah; default: cetak TSV terformat.
  3. Tambahkan `epic_list_owned` (tanpa query wajib): panggil `gamectl-core epic list --json` (atau `legendary list --json`) dan parse seluruh judul dengan `_epic_parse_catalog_json ""` + tag `[INSTALLED]` / `[AVAILABLE]`.
  4. Wire `free` dan `list` di `epic_cli()`, perbarui `05_cli_help.sh` dan `completions/gamectl.bash`.
- **Definition of Done (DoD)**:
  - `gamectl epic free` mem-parse fixture JSON `freeGamesPromotions` menjadi baris `ACTIVE` & `UPCOMING` dengan URL valid dan menolak karakter `\t`/`\r`/`\n`.
  - `gamectl epic list` menampilkan seluruh library Epic tanpa perlu argumen query.

### [x] Packet 44A-2: Multi-Store & Auth Hub TUI (`Ctrl-A` di Dashboard -> Auth, Freebies, Owned Epic & GOG, GOG Import)
- **Target Files**: `src/tui/72_store_tui.sh`, `src/tui/70_dashboard.sh`, `tests/test_remediation.sh`
- **Langkah Teknis**:
  1. Implementasikan di `src/tui/72_store_tui.sh`:
     - `epic_free_games_interactive`: tampilkan daftar `ACTIVE` / `UPCOMING` dari `epic_free_games` via `fzf` (tanpa `--height`); Enter membuka URL klaim via `xdg-open` (atau tampilkan URL di `tui_modal_notice` pada lingkungan headless/tanpa `xdg-open`).
     - `browse_epic_owned_interactive`: tampilkan seluruh library Epic dari `epic_list_owned` via `fzf` dengan badge `[INSTALLED]`/`[AVAILABLE]`; Enter pada `[AVAILABLE]` memicu download via `tui_exec_action ... store_dispatch epic download`, Enter pada `[INSTALLED]` memberi info siap diluncurkan di Library.
     - `store_hub_interactive`: palette TUI terpadu untuk:
       - `Auth Status` (`auth_hub_cli status` -> tampilkan via `tui_modal_notice`),
       - `Login Epic / GOG / Amazon / LuaTools` (via `tui_exec_interactive`),
       - `Epic Weekly Free Games` (`epic_free_games_interactive`),
       - `GOG Free Games` (`gog_free_games_interactive`),
       - `Browse Owned Epic Library` (`browse_epic_owned_interactive`),
       - `Browse Owned GOG Library` (`browse_gog_owned_interactive`),
       - `Import GOG Offline Installer` (prompt path `.exe`/`.sh` via `tui_prompt_input` -> `tui_exec_action ... install_gog_offline`).
  2. Hubungkan di `src/tui/70_dashboard.sh` (`dashboard_menu`, maks +2 baris):
     - Tambah `ctrl-a` pada `--expect=ctrl-l,ctrl-p,ctrl-a`, update header `Ctrl-A: Stores/Auth`, dan panggil `store_hub_interactive || return $?`.
- **Definition of Done (DoD)**:
  - User dapat login Epic/GOG/Amazon, melihat daftar game gratis Epic & GOG, browse & download seluruh game Epic & GOG miliknya, serta import installer GOG langsung dari Dashboard TUI (`Ctrl-A`).
  - Menu nomor `1-7` di `dashboard_menu` tetap identik (seluruh test `test_tui_safety.py` lulus tanpa perubahan).

### [x] Packet 44A-3: Store-Aware Action Palette (`Ctrl-A` di Library TUI)
- **Target Files**: `src/tui/72_store_tui.sh`, `src/tui/70_dashboard.sh`, `tests/test_remediation.sh`
- **Langkah Teknis**:
  1. Implementasikan `build_store_action_palette <store> <game_dir> <game_bin> <appid>` di `src/tui/72_store_tui.sh` (pure function, output TSV `ACTION_ID\tLABEL\tDESC`):
     - Deteksi `is_win` (berdasarkan ekstensi `.exe` / folder `pfx/`).
     - **Aksi khusus store**:
       - `EPIC`: `epic-screamapi` (Opt-in ScreamAPI DLC Unlock), `epic-screamapi-revert` (Revert ScreamAPI), `epic-sync` (Sync Epic Metadata/Saves).
       - `GOG`: `gog-sync` (Sync GOG Store).
       - `AMAZON`: `amazon-sync` (Sync Amazon Store).
       - `STEAM` / `STANDALONE`: `gbe-inject` (Inject Standalone GBE), `steamstub-audit` (Detect SteamStub DRM), `steamstub-unpack` (Unpack SteamStub Binary), `mod-overrides` (Mod / OnlineFix Overrides), `fixes` (Community Fixes), `persona` (LAN Persona / SteamID), `protondb` (ProtonDB Report, jika `appid` numerik).
     - **Aksi Windows (jika `is_win=1` atau `-d "$game_dir/pfx"`)**:
       - `pfx` (Wine Prefix Manager `winecfg`/`cmd`/`run`/`clean`), `prefix-saves-collect` (Collect Prefix Saves), `prefix-saves-restore` (Restore Prefix Saves).
     - **Aksi umum (semua store)**:
       - `trainer` (Launch Trainer `.trainers/`), `dev-profile` (Developer Profiler), `lan-share` (P2P LAN Share ke Peer), `wrappers` (Configure Wrappers), `remote-sync` (Remote Save Sync), `fetch-art` (Fetch Steam Artwork), `add-to-steam` (Add Non-Steam Shortcut), `desktop` (Create `.desktop` Shortcut).
  2. Implementasikan `open_store_action_palette <appid> <title> <status> <dir> <bin> <store>` di `src/tui/72_store_tui.sh`:
     - Tampilkan menu dari `build_store_action_palette` lewat `tui_action_palette` dan dispatch setiap `ACTION_ID` menggunakan `tui_run_engine` (headless) atau `tui_exec_interactive` (interaktif).
  3. Perbarui `_format_library_chrome` di `72_store_tui.sh` (tambahkan `Ctrl-A: Actions` di header) dan hubungkan `ctrl-a` di `library_menu` (`70_dashboard.sh`, baca `sel_store` kolom 6 + panggil `open_store_action_palette`, maks +3 baris -> total `70_dashboard.sh <= 598/600` LOC).
- **Definition of Done (DoD)**:
  - `build_store_action_palette` menampilkan aksi yang relevan per store (`EPIC` menampilkan ScreamAPI dan TIDAK menampilkan `gbe-inject`/`steamstub`; `STEAM`/`STANDALONE` menampilkan `gbe-inject`/`steamstub` dan TIDAK menampilkan `epic-screamapi`; game Native Linux tanpa `pfx/` menyembunyikan aksi `pfx`).
  - `70_dashboard.sh <= 600` LOC dan `72_store_tui.sh <= 600` LOC.

### [x] Packet 44A-4: Regression Contract Tests, Bundle Rebuild & Full Verification
- **Target Files**: `tests/test_remediation.sh`, `bin/gamectl`, `PLAN.md`
- **Langkah Teknis**:
  1. Tambahkan contract tests WP44A di `tests/test_remediation.sh`:
     - **Test 52**: Epic Free Games Radar (`_epic_parse_free_games_json` & `epic_free_games` dengan mock JSON `ACTIVE` + `UPCOMING` + penolakan kontrol karakter/tab + cache offline).
     - **Test 53**: Epic Full Owned List (`epic_list_owned` via mock `gamectl-core` tanpa query wajib + status `[INSTALLED]`/`[AVAILABLE]`).
     - **Test 54**: Store-Aware Action Palette (`build_store_action_palette` untuk `EPIC`, `GOG`, `STEAM` Windows, `STANDALONE` Native Linux -> verifikasi aksi kontekstual hadir & aksi tidak relevan tersembunyi).
     - **Test 55**: TUI Wiring & Guardrails (`70_dashboard.sh` `ctrl-a` bindings, zero `--height`, zero `eval`, `tui_exec_interactive` / `tui_run_engine` disiplin, `check_loc_budget.sh`).
  2. Kompilasi ulang `bin/gamectl` (`./scripts/build.sh && ./scripts/build.sh --check`), verifikasi `STRICT_LINT=1 make lint` di `serv-001`, dan jalankan seluruh suite regresi (`test_remediation.sh`, `test_cli.sh`, `test_tui_ergonomics.sh`, `test_depot_filter.sh`, `test_hubcap.sh`, `python3 -m unittest`).
- **Definition of Done (DoD)**:
  - Semua 4 test WP44A (Test 52-55) dan seluruh suite regresi lulus Exit 0 tanpa melemahkan assertion lama.
  - `check_loc_budget.sh` dan `STRICT_LINT=1 make lint` lulus Exit 0, serta `agy-guard checkpoint` tercatat.
