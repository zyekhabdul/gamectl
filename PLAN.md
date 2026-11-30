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
