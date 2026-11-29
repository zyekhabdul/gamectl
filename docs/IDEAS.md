# IDEAS: SOVEREIGN IN-GAMEPLAY, CROSS-PLATFORM WINDOWS & MULTI-STORE BACKLOG

- **Status**: `IDEATION / SINGLE MASTER HUB`
- **Target Scope**: Cross-Platform (`Linux Native / Proton / SteamOS` & `Windows 10/11 / Handhelds`) & Cross-Store (`Steam`, `GOG`, `Epic`, `Amazon`, `Standalone`)
- **Governing Charter**: [`docs/SOVEREIGN_ORIGINAL_PURPOSE.md`](SOVEREIGN_ORIGINAL_PURPOSE.md)
- **Consolidation Role**: Menyatukan backlog aktif yang belum dieksekusi dari in-gameplay Linux, pembaruan [`RFC_WINDOWS_SUPPORT.md`](archive/RFC_WINDOWS_SUPPORT.md) menuju **Shared Rust Core**, serta sisa backlog [`RFC_MULTISTORE_SUPPORT.md`](archive/RFC_MULTISTORE_SUPPORT.md) (`Store-Aware Action Palette`). Terpisah dari [`PLAN.md`](../PLAN.md) agar Work Packet aktif tetap terisolasi.

---

## 1. Executive Summary

Setelah WP43 (`43A-43D`) tuntas, `gamectl` sudah matang pada fase **pre-launch** (multi-store discovery, `gamectl-depot-dl` / `gamectl-core`, GOG offline `import`, LAN mesh `lan-pull`/`lan-share`, GBE Fork, opt-in ScreamAPI, SteamStub unpacker, Wine/Proton prefix isolation, wrapper, dan 3-slot save snapshot) serta **post-exit** (watchdog `wineserver -w`, governor restore, exit event sync, remote save sync). Tiga peluang pengembangan besar berikutnya disatukan di dokumen ini:
1. **In-Gameplay Toolkit & Modern Runtime Stack (Linux)**: Memory engine setara Cheat Engine, kontrol sesi hidup (`SIGSTOP`/`SIGCONT`, trainer in-prefix), serta stack modern `lsfg-vk`, `OptiScaler`, `vkBasalt`, `NTSync`, `Wine-Wayland`, `HDR`, dan `Proton-CachyOS`.
2. **Cross-Platform Windows Support (Shared Rust Core)**: Menggantikan rancangan lama [`RFC_WINDOWS_SUPPORT.md`](archive/RFC_WINDOWS_SUPPORT.md) (yang masih mengandalkan `DepotDownloader.exe` .NET dan logika berat PowerShell 5.1) dengan **Shared Rust Engine** (`crates/gamectl-core`) + frontend tipis, Win32 Job Objects, `gamectl-mem.exe` terisolasi dari Windows Defender, dan dukungan handheld Windows (ROG Ally / Legion Go / MSI Claw).
3. **Multi-Store UX Completion**: Menutup sisa item dari [`RFC_MULTISTORE_SUPPORT.md`](archive/RFC_MULTISTORE_SUPPORT.md) berupa **Store-Aware Action Palette** di Library TUI.

Seluruh ide tetap tunduk pada prinsip *"Zero Bloat, Maximum Sovereignty"* dan ruang lingkup **single-player / offline** dengan **Anti-Cheat Hard-Stop** serta **Auto Save-Snapshot**.

---

## 2. Analisis Fitur Lengkap (9 Domain — Linux, Windows & Multi-Store)

### Domain A — Memory Scanner & Live Value Control (Cheat Engine Core)

#### 1. Multi-Type Memory & Pattern Scanner
- **Deskripsi**: Pemindaian memori proses hidup mendukung mode `Exact Value`, `Unknown Initial Value`, `Increased / Decreased`, `Changed / Unchanged`, `Value Between / Range`, `String (UTF-8 / UTF-16)`, dan `Array of Bytes (AOB)` dengan wildcard `??` untuk tipe `i8`, `i16`, `i32`, `i64`, `u32`, `u64`, `f32`, dan `f64`.
- **Cakupan Platform**:
  - *Native Linux ELF*: Langsung membaca `/proc/<pid>/maps` (filter region `rw-p` / heap / anonymous / binary data) dan `/proc/<pid>/mem`.
  - *Windows via Proton/Wine*: Menargetkan PID Linux milik proses `.exe` target di dalam tree Wine/Proton.
- **Titik Integrasi `gamectl`**:
  - Implementasi native Rust ringan melalui `/proc/<pid>/maps` + `/proc/<pid>/mem` memungkinkan kode **100% safe Rust** (selaras dengan `unsafe_code = "deny"` pada [`crates/gamectl-core/Cargo.toml`](../crates/gamectl-core/Cargo.toml)), atau sebagai crate terpisah opsional bila membutuhkan syscall `process_vm_readv` / `process_vm_writev`.
- **Caveat Teknis**:
  - Membutuhkan resolusi PID proses game aktual (bukan PID wrapper `umu-run`/`proton`) dan pengecekan `kernel.yama.ptrace_scope`.

#### 2. Live Value Write & Background Freeze Loop
- **Deskripsi**: Mengubah nilai memori secara langsung (HP, ammo, currency, cooldown) serta mekanisme *value freeze* periodik (interval configurable, misal `50-250ms`) yang menulis ulang nilai target di background selama game aktif.
- **Cakupan Platform**: Native Linux ELF & Windows `.exe` (Proton/Wine).
- **Titik Integrasi `gamectl`**:
  - Terikat ke lifecycle `_run_launch_watchdog()` pada [`src/runners/50_launcher.sh`](../src/runners/50_launcher.sh) dan registry proses aktif di `$XDG_RUNTIME_DIR/gamectl-$UID/active_games/*.info` sehingga worker freeze otomatis berhenti bersih saat game exit atau di-`SIGTERM`/`SIGKILL`.
- **Caveat Teknis**:
  - Menulis ke alamat dinamis setelah object di-dealokasi game berisiko menyebabkan `SIGSEGV` pada game; harus dipadukan dengan pengecekan `is_pid_running()` dan deteksi region valid.

#### 3. Pointer / AOB Resolver & Portable Cheat Table (`$gdir/.cheats.json`)
- **Deskripsi**: Menyimpan definisi cheat portabel per game di `$gdir/.cheats.json` berbasis *base module + offset pointer chain* atau *AOB signature* agar tetap valid melewati ASLR dan restart game. Mendukung importer opsional subset file `.CT` (Cheat Engine XML untuk entry address/pointer/AOB sederhana) serta konversi ala **`DeckyTrainers`** menjadi baris toggle `ON/OFF` sederhana di Process HUD / Phone Mini-Deck agar pengguna tidak perlu berhadapan dengan UI Cheat Engine yang rumit.
- **Cakupan Platform**: Native Linux ELF & Windows `.exe` (resolusi nama modul PE seperti `GameAssembly.dll`, `UnityPlayer.dll`, atau `game.exe` via `/proc/<pid>/maps`).
- **Titik Integrasi `gamectl`**:
  - Berdampingan dengan artefak portabel per-game lain (`$gdir/saves/`, `$gdir/.wrappers`, `$gdir/.dll_overrides`), ikut portabel saat disinkronkan antar-node via `51_remote_sync.sh` / `54_lan_mesh.sh`.
- **Caveat Teknis**:
  - Importer `.CT` pada tahap awal dibatasi pada struktur address/pointer/AOB statis (menghindari eksekusi skrip Lua atau Auto-Assembler kompleks secara membabi buta).
  - Temuan lapangan komunitas (`r/SteamDeck` / `r/linux_gaming`): build Linux native Cheat Engine (`libQt5Pas`) sering memicu *access violation* atau error parsing skrip saat menargetkan game Windows di dalam prefix Proton. Fakta ini memvalidasi prioritas `gamectl` pada eksekusi trainer Windows in-prefix (`PROTON_REMOTE_DEBUG_CMD`) + engine memory scanner safe Linux + validasi build-hash (`AppID + SHA-256`).

#### 4. External Linux Memory Tool Bridge (`scanmem` / `PINCE` / `ceserver`)
- **Deskripsi**: Adapter opsional dari CLI/Process HUD untuk meneruskan target PID aktual langsung ke perkakas eksternal yang sudah terpasang di sistem pengguna: `scanmem` (CLI/TUI ringan), `PINCE` (GUI debugger/scanner Linux), atau `ceserver` (untuk remote attach Cheat Engine).
- **Cakupan Platform**: Native Linux ELF & Windows `.exe` (Proton/Wine).
- **Titik Integrasi `gamectl`**:
  - Dipicu dari `game_controller_hud()` pada [`src/runners/53_process_hud.sh`](../src/runners/53_process_hud.sh) atau subcommand CLI baru (misal `gamectl mem attach`).
- **Caveat Teknis**:
  - Harus berstatus opsional penuh (*Zero Mandatory Bloat*); ketiadaan `scanmem`/`PINCE`/`ceserver` tidak boleh memengaruhi alur utama `gamectl`.

---

### Domain B — In-Prefix Trainer & Companion Runner (Windows / Proton / Wine)

#### 5. In-Prefix Companion Launcher (`gamectl trainer` / `gamectl pfx run` / `PROTON_REMOTE_DEBUG_CMD`)
- **Deskripsi**: Meluncurkan trainer Windows (`Cheat Engine` portable, `Aurora`, `WeMod`, FLiNG trainer, mod configurator, save editor `.exe`) langsung ke dalam `WINEPREFIX="$gdir/pfx"` dan instance `wineserver` yang sama dengan game yang sedang berjalan.
- **Cakupan Platform**: Khusus Windows `.exe` (Proton/UMU/Wine); bekerja seragam untuk game Steam, GOG, Epic, Amazon, maupun Standalone.
- **Titik Integrasi `gamectl`**:
  - Jalur runtime aktif: memanfaatkan kontrak `prepare_windows_runner_env()` dan memperluas `manage_prefix()` pada [`src/runners/41_proton_prefix.sh`](../src/runners/41_proton_prefix.sh) (sejalan dengan subcommand `winecfg`/`regedit`/`cmd` yang sudah ada).
  - Jalur launch-time native Proton: menyuntikkan variabel resmi Proton **`PROTON_REMOTE_DEBUG_CMD="/path/to/trainer.exe"`** pada [`src/runners/50_launcher.sh`](../src/runners/50_launcher.sh) agar trainer langsung hidup di dalam container/prefix game sejak proses awal (pola yang telah terbukti pada `proton-trainer-launcher` dan `DeckCheatz`/`wemod-launcher`).
- **Caveat Teknis**:
  - Sebagian trainer Windows memakai API hotkey global Win32 atau .NET/VC++ redistributable tertentu di dalam prefix; juga harus menghormati status sandbox `--sandbox`.

#### 6. Per-Game Trainer Registry (`$gdir/.trainers/`)
- **Deskripsi**: Direktori lokal per game untuk menyimpan executable trainer/companion terverifikasi sehingga pengguna bisa langsung memilih dan menjalankannya dari menu Process HUD tanpa mengetik path panjang.
- **Cakupan Platform**: Windows `.exe` (via Proton/Wine) dan skrip/tool companion Linux native.
- **Titik Integrasi `gamectl`**:
  - Terbaca oleh [`src/runners/53_process_hud.sh`](../src/runners/53_process_hud.sh) saat status game `[RUNNING]` dan terintegrasi pada pratinjau game di `src/tui/71_previews.sh`.
- **Caveat Teknis**:
  - Trainer pihak ketiga rawan mengandung file tidak terpercaya; tidak boleh diunduh otomatis secara diam-diam dan wajib menjaga integritas save sebelum eksekusi.

---

### Domain C — Execution Flow & Time Control

#### 7. Instant Process Pause / Resume (`SIGSTOP` / `SIGCONT`)
- **Deskripsi**: Menjeda dan melanjutkan seluruh proses game seketika untuk game yang tidak memiliki pause menu sejati (cutscene, boss rush, real-time strategy, atau saat pengguna perlu mencari nilai memori tanpa berubah).
- **Ekstensi UX (Referensi `SDH-PauseGames`)**:
  - Opsi *Auto-Pause on Focus Loss* (menyerupai quick-suspend konsol saat Alt-Tab) dan *Pre-Sleep Auto-Pause* (otomatis `SIGSTOP` sebelum laptop/handheld masuk mode suspend agar tidak terjadi audio crackling atau freeze saat wake).
- **Cakupan Platform**: Native Linux ELF & Windows `.exe` (Proton/Wine).
- **Titik Integrasi `gamectl`**:
  - Menggunakan PID aktif atau seluruh unit cgroup `SCOPE_UNIT` (`systemctl --user freeze/thaw` atau sinyal `SIGSTOP`/`SIGCONT`) yang sudah dicatat oleh [`src/runners/50_launcher.sh`](../src/runners/50_launcher.sh).
- **Caveat Teknis**:
  - Mengirim `SIGSTOP` ke `wineserver` dapat menghentikan prefix; sinyal sebaiknya diarahkan tepat ke PID game `.exe` atau cgroup scope unit dengan cleanup guard agar proses tidak tertinggal dalam kondisi stopped saat keluar HUD.

#### 8. Dynamic Speedhack / Time-Scale (`0.25x` – `5.0x`)
- **Deskripsi**: Mempercepat atau memperlambat laju waktu permainan (skip grinding/dialog panjang atau slow-motion presisi).
- **Cakupan Platform**:
  - *Native Linux ELF*: Melalui `LD_PRELOAD` shared library ringan yang mencegat `clock_gettime`, `gettimeofday`, dan `SDL_GetTicks*` dengan faktor skala dinamis via shared memory / Unix socket.
  - *Windows via Proton/Wine*: Delegasi melalui `ceserver`/Cheat Engine speedhack atau proxy DLL override terisolasi.
- **Titik Integrasi `gamectl`**:
  - Di-inject kondisional pada blok wrapper/env di [`src/runners/50_launcher.sh`](../src/runners/50_launcher.sh) dan dikontrol secara live via [`src/runners/53_process_hud.sh`](../src/runners/53_process_hud.sh).
- **Caveat Teknis**:
  - Game dengan physics engine terikat wall-clock delta atau audio sync ketat dapat mengalami desync atau crash jika faktor percepatan terlalu ekstrem.

---

### Domain D — Save-State & Savegame Manipulation

#### 9. On-Demand Named Save Checkpoint
- **Deskripsi**: Memperluas rotasi otomatis 3-slot (`slot1..3`) di [`src/core/14_saves.sh`](../src/core/14_saves.sh) agar pengguna dapat membuat checkpoint manual bernama (misal `pre-cheat`, `before-boss`) kapan saja dari CLI atau Process HUD dan me-restore-nya dengan aman.
- **Cakupan Platform**: Native Linux ELF & Windows `.exe` (menggunakan `collect_prefix_saves` untuk menarik save dari `pfx` bila perlu).
- **Titik Integrasi `gamectl`**:
  - Ekstensi fungsi `backup_save()` dan `restore_save()` di [`src/core/14_saves.sh`](../src/core/14_saves.sh) + tombol cepat di Process HUD.
- **Caveat Teknis**:
  - Mengedit atau me-restore save saat game masih memegang file handle terbuka berisiko ditimpa ulang oleh game saat save berikutnya; perlu peringatan `[ WARN ]` jika proses game masih aktif.

#### 10. Offline Savegame Inspector & Diff (`gamectl save-diff`)
- **Deskripsi**: Membandingkan dua snapshot save (misal sebelum dan sesudah mengambil koin/EXP di dalam game) untuk menemukan offset atau key pada file JSON, INI, XML, SQLite, maupun biner mentah tanpa harus mengattach scanner ke memori proses.
- **Cakupan Platform**: Lintas seluruh platform & seluruh store.
- **Titik Integrasi `gamectl`**:
  - Memanfaatkan direktori `.save_snapshots/` yang dikelola [`src/core/14_saves.sh`](../src/core/14_saves.sh), dengan output ringkas di terminal / `fzf`.
- **Caveat Teknis**:
  - Save game terenkripsi/terkompresi (zlib/XOR/proprietary header) hanya akan memunculkan diff biner mentah kecuali didekompresi terlebih dahulu.

---

### Domain E — In-Gameplay Control Surface, Overlay & Live Tuning

#### 11. Real Child-PID Resolver
- **Deskripsi**: Menyelesaikan akar masalah arsitektural saat ini: `game_pid` yang tersimpan di `active_games/*.info` untuk game Windows adalah PID wrapper (`umu-run`/`proton`), bukan PID biner `.exe` aktual. Resolver akan menyisir `/proc` process tree atau PID list di cgroup `SCOPE_UNIT` untuk mengidentifikasi PID binary game utama.
- **Cakupan Platform**: Native Linux ELF (skrip wrapper -> ELF anak) & Windows `.exe` (Proton/UMU/Wine -> `<game>.exe`, mengabaikan `winedevice.exe`, `services.exe`, `explorer.exe`).
- **Titik Integrasi `gamectl`**:
  - Penambahan helper di [`src/core/18_process_runtime.sh`](../src/core/18_process_runtime.sh) yang memvalidasi nama proses (`comm` / `cmdline`) dan tetap kompatibel dengan `list_active_games()`.
- **Caveat Teknis**:
  - Beberapa game memakai launcher internal sebelum spawn `.exe` utama; resolusi perlu dijalankan dinamis saat attach, bukan hanya sekali saat startup.

#### 12. Process HUD In-Gameplay Actions
- **Deskripsi**: Mengembangkan `game_controller_hud()` pada [`src/runners/53_process_hud.sh`](../src/runners/53_process_hud.sh) dari sekadar *log viewer & kill switch* menjadi cockpit in-gameplay interaktif (`Attach Memory Scanner`, `Launch Trainer`, `Pause/Resume Game`, `Quick Save Checkpoint`, `Toggle Freeze/Cheats`).
- **Cakupan Platform**: Lintas seluruh platform & store.
- **Titik Integrasi `gamectl`**:
  - Langsung di [`src/runners/53_process_hud.sh`](../src/runners/53_process_hud.sh) dan diakses lewat `<ENTER>` pada item `[RUNNING]` di [`src/tui/70_dashboard.sh`](../src/tui/70_dashboard.sh).
- **Caveat Teknis**:
  - Tetap menjaga batasan `<600 LOC` per modul (`scripts/check_loc_budget.sh`) dengan memisahkan logika scanner/trainer ke modul tersendiri.

#### 13. Fullscreen & Handheld Hotkey / Overlay Trigger
- **Deskripsi**: Menjalankan aksi in-gameplay (toggle freeze, pause/resume, speedhack, quick snapshot) tanpa Alt-Tab paksa di lingkungan fullscreen Wayland, Gamescope, atau Steam Deck Game Mode.
- **Cakupan Platform**: Native Linux ELF & Windows `.exe`.
- **Titik Integrasi `gamectl`**:
  - Mekanisme IPC lokal berbasis Unix socket / FIFO di `$XDG_RUNTIME_DIR/gamectl-$UID/` (konsisten dengan pola `notify_tui_listeners()` di [`src/core/18_process_runtime.sh`](../src/core/18_process_runtime.sh)), dipicu oleh CLI cepat (misal `gamectl live toggle-pause`) yang dapat di-bind ke keybind compositor (Hyprland/Sway/Niri) atau controller chord, plus feedback status opsional via notifikasi desktop / MangoHud.
- **Caveat Teknis**:
  - Wayland membatasi global keylogger/hotkey sniffing lintas jendela demi keamanan; delegasi ke keybind compositor -> perintah CLI singkat jauh lebih stabil dan *zero-bloat* daripada daemon input global.

#### 14. Live Runtime Tuning (FPS Cap & Performance Profile)
- **Deskripsi**: Mengatur frame limiter atau profil wrapper secara dinamis saat game berjalan (atau menerapkan hot-reload konfigurasi MangoHud / Gamescope / governor bila didukung runner).
- **Cakupan Platform**: Native Linux ELF & Windows `.exe`.
- **Titik Integrasi `gamectl`**:
  - Bersinergi dengan [`src/runners/40_wrappers.sh`](../src/runners/40_wrappers.sh), [`src/runners/42_graphics_isolation.sh`](../src/runners/42_graphics_isolation.sh), dan manajemen CPU scaling governor pada [`src/runners/50_launcher.sh`](../src/runners/50_launcher.sh).
- **Caveat Teknis**:
  - Tidak semua env var (seperti `WINEDLLOVERRIDES` atau parameter `gamescope`) dapat diubah setelah proses launch tanpa mekanisme IPC khusus seperti `MANGOHUD_CONFIGFILE` hot-reload.

---

### Domain F — Modding & DLL Injection Profiles

#### 15. Per-Game Mod Profile Manager (Staging Directory + Deployer)
- **Deskripsi**: Meningkatkan `detect_dll_overrides()` pada [`src/runners/41_proton_prefix.sh`](../src/runners/41_proton_prefix.sh) (yang saat ini mendeteksi OnlineFix, BepInEx, UE4SS, REFramework, ReShade, dan `.dll_overrides`) menjadi sistem profil terstruktur (`Vanilla`, `Modded`, `Trainer-Debug`) dengan pola **Staging Directory + Deployer** (terinspirasi dari `Limo`, mod manager native Linux) serta backup/rollback aman.
- **Cakupan Platform**: Terutama Windows `.exe` (Wine/Proton DLL overrides) serta dukungan `.so` / `LD_PRELOAD` wrapper pada Native Linux ELF.
- **Titik Integrasi `gamectl`**:
  - Berbagi pola backup atomik dan `--revert` seperti pada `src/steam/35_fixes.sh` dan WP43D ScreamAPI (`*.orig_gamectl`), meniadakan kebutuhan menjalankan MO2/Vortex berat di dalam Wine.
- **Caveat Teknis**:
  - Konflik antar DLL hijacker dengan nama sama (misal `dxgi.dll` dipakai ReShade sekaligus UE4SS/Special K) perlu aturan prioritas atau chaining agar tidak crash saat startup.

---

### Domain G — Visual, Upscaling, Frame-Gen & Modern Linux Runtime Pipeline

#### 16. Upscaler Injector (`OptiScaler` Adapter)
- **Deskripsi**: Integrasi opt-in per game untuk menyuntikkan atau menukar layer upscaling (`DLSS` -> `FSR 2/3` / `XeSS`) melalui proxy DLL override (`OptiScaler`) guna mendongkrak framerate pada GPU AMD, Intel Arc, maupun handheld tanpa bergantung pada dukungan resmi game.
- **Cakupan Platform**: Windows `.exe` via Proton/UMU/Wine (DX11/DX12/Vulkan).
- **Titik Integrasi `gamectl`**:
  - Staging template serupa `19_gbe_templates.sh` + registrasi token otomatis di `detect_dll_overrides()` pada [`src/runners/41_proton_prefix.sh`](../src/runners/41_proton_prefix.sh).
- **Caveat Teknis**:
  - Wajib tetap diblokir secara default oleh Anti-Cheat Hard-Stop Guard pada game multiplayer karena memodifikasi proxy DLL render pipeline.

#### 17. Native Vulkan Post-Processing (`vkBasalt` Toggle)
- **Deskripsi**: Wrapper ringan untuk mengaktifkan sharpening (CAS), FXAA, dan color grading (termasuk kompatibilitas shader ReShade) secara native di layer Vulkan Linux tanpa overhead injeksi DLL ReShade Windows.
- **Cakupan Platform**: Native Linux Vulkan & Windows DXVK/VKD3D via Proton/Wine.
- **Titik Integrasi `gamectl`**:
  - Toggle flag di [`src/runners/40_wrappers.sh`](../src/runners/40_wrappers.sh) dan [`src/runners/45_wrapper_tui.sh`](../src/runners/45_wrapper_tui.sh) (`ENABLE_VKBASALT=1` + `VKBASALT_CONFIG_FILE`).
- **Caveat Teknis**:
  - Hanya aktif pada game berbasis Vulkan (atau DX9/10/11/12 yang diterjemahkan lewat DXVK/VKD3D); tidak berlaku pada mode WineD3D OpenGL.

#### 18. Universal Frame Generation (`lsfg-vk` Adapter — v2.0+)
- **Deskripsi**: Mengintegrasikan layer Vulkan **`lsfg-vk`** (Lossless Scaling Frame Generation native Linux) untuk menyisipkan frame interpolasi (`2x-3x` perceived FPS) ke hampir semua game Vulkan/Proton meskipun game tidak mendukung FSR 3 / DLSS 3 secara resmi. Versi `2.0+` membawa pipeline bindless dengan akselerasi `FP16` (`2x-3x` lebih cepat di GPU AMD/handheld) serta CLI `lsfg-vk-cli`, dan populer dipasangkan dengan `OptiScaler` + FPS cap ("AAA Salvage Stack").
- **Cakupan Platform**: Native Linux Vulkan & Windows DXVK/VKD3D via Proton/Wine.
- **Titik Integrasi `gamectl`**:
  - Toggle opt-in (`--lsfg` / `lsfg=1`) di [`src/runners/40_wrappers.sh`](../src/runners/40_wrappers.sh) dan [`src/runners/45_wrapper_tui.sh`](../src/runners/45_wrapper_tui.sh).
- **Caveat Teknis**:
  - Membutuhkan aset *Lossless Scaling* milik pengguna sendiri yang terpasang lokal serta disarankan memakai frame limiter agar frame pacing dan input latency tetap terjaga.

#### 19. Kernel `NTSync`, Native `Wine-Wayland` & `Auto-HDR` Toggles
- **Deskripsi**: Menyediakan sakelar cepat per-game/global untuk stack kernel dan display Linux modern:
  - `PROTON_USE_NTSYNC=1`: memanfaatkan primitif sinkronisasi kernel `/dev/ntsync` sebagai pengganti workaround userspace `esync`/`fsync` untuk memangkas CPU overhead dan micro-stutter.
  - `PROTON_ENABLE_WAYLAND=1`: mengaktifkan driver `Wine-Wayland` native (melewati XWayland) untuk menurunkan input latency dan merapikan scaling multi-monitor pada compositor Wayland (Niri, Hyprland, Sway, KDE).
  - `PROTON_ENABLE_HDR=1`: meneruskan container HDR DX11/DXVK dan DX12/VKD3D-Proton pada display yang mendukung HDR.
- **Cakupan Platform**: Windows `.exe` via Proton/Wine modern (kernel mendukung `ntsync` & compositor Wayland).
- **Titik Integrasi `gamectl`**:
  - Probe ketersediaan `/dev/ntsync` di [`src/diagnostics/60_doctor.sh`](../src/diagnostics/60_doctor.sh) + toggle opt-in di [`src/runners/40_wrappers.sh`](../src/runners/40_wrappers.sh), [`src/runners/41_proton_prefix.sh`](../src/runners/41_proton_prefix.sh), dan [`src/runners/45_wrapper_tui.sh`](../src/runners/45_wrapper_tui.sh).
- **Caveat Teknis**:
  - `Wine-Wayland` pada beberapa game lama atau overlay tertentu masih bisa memerlukan fallback XWayland; wajib bersifat toggle opt-in per-game.

#### 20. Multi-Channel Custom Proton Manager (`GE-Proton` + `Proton-CachyOS`)
- **Deskripsi**: Memperluas [`src/runners/43_proton_manager.sh`](../src/runners/43_proton_manager.sh) dari yang saat ini hanya mengelola `GE-Proton` menjadi multi-channel release manager yang juga mendukung **`Proton-CachyOS`** (build Proton teroptimasi `x86-64-v3/v4` dengan patch `ntsync`, `Wine-Wayland`, dan `HDR`).
- **Cakupan Platform**: Windows `.exe` via Proton.
- **Titik Integrasi `gamectl`**:
  - Ekstensi `gamectl proton-list` / `gamectl proton-install` pada [`src/runners/43_proton_manager.sh`](../src/runners/43_proton_manager.sh) dengan verifikasi checksum SHA dari GitHub Releases.
- **Caveat Teknis**:
  - Build `x86-64-v3/v4` tidak berjalan di CPU x86_64 lama tanpa AVX2; perlu deteksi `lscpu` / flags CPU sebelum menyarankan channel CachyOS.

---

### Domain H — Cross-Platform Windows Native Support (Shared Rust Core + Thin Frontend)

#### 21. Shared Rust Cross-Platform Engine (`crates/gamectl-core`) + Thin Frontend
- **Deskripsi**: Memperbarui rancangan awal [`RFC_WINDOWS_SUPPORT.md`](archive/RFC_WINDOWS_SUPPORT.md) (yang ditulis sebelum [`crates/gamectl-core/`](../crates/gamectl-core/) ada dan masih bergantung pada `DepotDownloader.exe` .NET serta logika berat PowerShell 5.1). Dengan **Shared Rust Engine** target `x86_64-pc-windows-msvc`, satu codebase Rust melayani downloader, Epic/GOG/Steam adapter, playtime tracker, Phone Mini-Deck (`gamectl remote`), serta paritas 100% layout data portabel (`steam_appid.txt`, `steam_settings/`, `./saves/`, dan **NTFS Directory Junction** tanpa hak Administrator) untuk dual-boot atau drive eksternal Linux/Windows.
- **Cakupan Platform**: Windows 10 & Windows 11 (`x64`) berdampingan penuh dengan Linux.
- **Titik Integrasi `gamectl`**:
  - [`crates/gamectl-core/`](../crates/gamectl-core/) + [`scripts/build-core.sh`](../scripts/build-core.sh) (sudah mendukung `--target` cross-compile) + wrapper tipis `gamectl.cmd` / `gamectl.ps1` (kompatibel PowerShell 5.1 + `fzf.exe`).
- **Caveat Teknis**:
  - Menghindari ketergantungan .NET runtime, Git Bash/MSYS2 (`fork()` penalty), maupun kompilasi C# `Add-Type` saat runtime yang rawan memicu latensi dan alert SmartScreen.

#### 22. Win32 Native Process Control (`Job Objects`, `NtSuspendProcess`, Direct PE)
- **Deskripsi**: Menghadirkan paritas fitur runtime Linux di lingkungan Win32 native:
  - **Win32 Job Objects** (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`): paritas `cgroups v2` untuk memutus bersih seluruh tree child process (crash reporter, launcher pembantu) saat game ditutup.
  - **Instant Pause / Resume**: `NtSuspendProcess` / `NtResumeProcess` (`ntdll.dll`) sebagai padanan `SIGSTOP`/`SIGCONT`.
  - **Memory Trait Backend (`MemoryBackend`)**: `OpenProcess` + `VirtualQueryEx` + `ReadProcessMemory` / `WriteProcessMemory` di binary opsional terpisah `gamectl-mem.exe` (pola `game-cheetah` / `CrySearch`).
  - **Zero-Friction Trainers**: Karena seluruh proses berjalan dalam 1 OS namespace tanpa container Wine prefix, trainer native (`FLiNG`, `Cheat Engine`, `Aurora`, `WeMod`) dapat langsung attach atau diluncurkan bersama game.
- **Cakupan Platform**: Windows Native (`Win32 PE`).
- **Titik Integrasi `gamectl`**:
  - Abstraksi trait lintas OS di engine Rust agar perilaku CLI/TUI (`launch`, `ps`, `pause`, `mem`) seragam antara Linux dan Windows.
- **Caveat Teknis**:
  - Wajib mengisolasi kode `WriteProcessMemory`/`NtSuspendProcess` ke binary opsional terpisah (`gamectl-mem.exe`) agar binary launcher utama tidak terkena false-positive Windows Defender.

#### 23. Windows Handheld & Performance Stack (`G-Helper`/TDP, `Lossless Scaling`, `Special K`, `OptiScaler`, `RTSS`)
- **Deskripsi**: Integrasi ringan untuk pengguna desktop Windows dan handheld Windows (ROG Ally, Lenovo Legion Go, MSI Claw):
  - **Per-Game Power Plan / TDP Hook**: mengubah profil daya / TDP saat launch dan mengembalikannya saat game exit (paritas penuh CPU scaling governor switching di [`src/runners/50_launcher.sh`](../src/runners/50_launcher.sh)), meniru filosofi zero-bloat `G-Helper`.
  - **Drop-In DLL Staging & Revert**: di Windows, loader DLL otomatis memuat `dxgi.dll`/`dinput8.dll`/`winhttp.dll`/`EOSSDK-Win*-Shipping.dll` di folder game tanpa perlu `WINEDLLOVERRIDES`, menyederhanakan staging + `--revert` untuk `OptiScaler`, `Special K`, `GBE Fork`, dan `ScreamAPI`.
  - **Hub & Frame-Gen Hooks**: shortcut dan CLI launch yang bersih untuk **Windows 11 Xbox Full Screen Experience (FSE)**, **Playnite**, **Lossless Scaling**, dan profil **RTSS** frame-cap.
- **Cakupan Platform**: Windows 10/11 Desktop & Handheld.
- **Titik Integrasi `gamectl`**:
  - Staging template bersama dan profil per-game portabel (`$gdir/.wrappers` / `$gdir/.cheats.json`).
- **Caveat Teknis**:
  - Kontrol TDP tingkat hardware spesifik vendor (ASUS/Lenovo) sebaiknya berstatus hook opsional ke CLI/API lokal yang ada (`G-Helper` / `Handheld Companion` / `powercfg`) agar inti `gamectl` tetap portabel.

---

### Domain I — Multi-Store TUI UX Backlog (Sisa `RFC_MULTISTORE_SUPPORT.md`)

#### 24. Store-Aware Action Palette di Library TUI (`src/tui/70_dashboard.sh`)
- **Deskripsi**: Menutup satu item UX yang tersisa dari [`RFC_MULTISTORE_SUPPORT.md`](archive/RFC_MULTISTORE_SUPPORT.md#L110-L112) setelah WP38-WP43 selesai: menyediakan action palette kontekstual berdasarkan store game yang dipilih di `library_menu` (`Ctrl-A` atau menu aksi item), selain aksi umum (`Launch`, `Save Snapshots`, `Wrappers`):
  - **GOG**: `Verify Files`, `Sync GOG Cloud Saves`, `Launch Standalone`.
  - **Epic**: `Sync Epic Cloud Saves`, `Opt-in ScreamAPI (DLC Unlock / Revert)`, `Launch via Proton`.
  - **Steam / Standalone**: `GBE Inject`, `SteamStub Audit/Unpack`, `Prefix Tools (pfx)`, `Dev Profiler`.
- **Cakupan Platform**: Lintas semua store (`STEAM`, `GOG`, `EPIC`, `AMAZON`, `STANDALONE`).
- **Titik Integrasi `gamectl`**:
  - [`src/tui/70_dashboard.sh`](../src/tui/70_dashboard.sh) + [`src/stores/00_store_interface.sh`](../src/stores/00_store_interface.sh) + [`src/stores/31_epic_screamapi.sh`](../src/stores/31_epic_screamapi.sh).
- **Caveat Teknis**:
  - Tetap menjaga batasan `<600 LOC` di `70_dashboard.sh` (saat ini 592 LOC -> tempatkan helper palette di `72_store_tui.sh` yang masih 194 LOC).

---

## 3. Inovasi Lanjutan / Differentiators (Keunggulan Unik gamectl)

Delapan inovasi berikut memanfaatkan fondasi arsitektur `gamectl` (`cgroups v2`, `gamectl-core` Rust, `14_saves.sh`, GBE Fork, dan `54_lan_mesh.sh`) untuk memecahkan masalah nyata gamer Linux tanpa membebani core runtime:

1. **Phone Companion Mini-Deck (`gamectl remote`)**
   - *Masalah*: Di Wayland, Gamescope, atau Steam Deck fullscreen, Alt-Tab untuk membuka Cheat Engine/TUI sering merusak fokus jendela atau membuat Wine crash.
   - *Mekanisme*: Subcommand on-demand di [`crates/gamectl-core/`](../crates/gamectl-core/) yang menyalakan micro-server HTTP/WebSocket sementara (mati total saat tidak dipakai -> zero background daemon) disertai QR code + PIN sekali pakai di terminal.
   - *Titik Integrasi*: Kontrol langsung dari browser HP via LAN/Tailscale untuk toggle Freeze value, Speedhack, Pause/Resume (`SIGSTOP`/`SIGCONT`), Quick Save Checkpoint, dan pantau telemetri/log live tanpa Alt-Tab.

2. **Guided "Zero-Skill" Cheat Wizard + Live Struct Neighbor Explorer**
   - *Masalah*: Cheat Engine klasik mengintimidasi gamer kasual dengan tabel hex dan pointer mentah.
   - *Mekanisme*: Wizard TUI bertahap (`fzf`) berbasis pertanyaan sederhana (*"Nilai HP sekarang?" -> kena damage -> "Nilai sekarang?"*) hingga tersisa 1-3 kandidat alamat. Begitu 1 alamat ditemukan (misal HP di offset `0x...100`), tampilkan otomatis area `+-256 byte` di sekitarnya sebagai tabel live `i32`/`f32` yang berkedip saat berubah (terinspirasi dissector `CheatTurbine`), sehingga Mana, Stamina, Gold, dan koordinat XYZ pada struct yang sama langsung terbongkar dari 1 kali scan.
   - *Titik Integrasi*: [`src/runners/53_process_hud.sh`](../src/runners/53_process_hud.sh) + native scanner engine.

3. **Ephemeral CoW "Dirty-Run" Mode (`gamectl launch --ephemeral`)**
   - *Masalah*: Pengguna ragu menguji mod baru, trainer tidak dikenal, atau eksperimen cheat ekstrem karena takut mengotori instalasi game, prefix Wine (`pfx/`), atau save.
   - *Mekanisme*: Membungkus direktori game/prefix dengan layer Copy-on-Write sementara via `fuse-overlayfs` (atau `btrfs` snapshot jika filesystem mendukung). Saat game ditutup, `gamectl` menawarkan `[Commit perubahan]` atau `[Discard total]` agar direktori asli kembali bersih tanpa residu.
   - *Titik Integrasi*: [`src/runners/50_launcher.sh`](../src/runners/50_launcher.sh) dan [`src/runners/42_graphics_isolation.sh`](../src/runners/42_graphics_isolation.sh).

4. **Save Time-Machine Branching (Git-Style Savegame Tree)**
   - *Masalah*: Slot save linear (`slot1..3`) cepat tertimpa saat eksperimen ending berbeda, boss practice, atau uji coba memory edit.
   - *Mekanisme*: Memanfaatkan `cp --reflink=auto` (instan & zero-copy di Btrfs/XFS, fallback copy standar di ext4) untuk membuat timeline bercabang (`main` -> `before-boss`, `evil-route`, `cheat-test`). Dipadukan dengan `SIGSTOP` -> snapshot -> `SIGCONT`, pengguna bisa membuat save checkpoint di tengah sesi dalam hitungan milidetik.
   - *Titik Integrasi*: Ekstensi [`src/core/14_saves.sh`](../src/core/14_saves.sh).

5. **Offline Sovereign Profile (Playtime Tracker + Live Achievement Toasts)**
   - *Masalah*: Ketergantungan psikologis terhadap Steam Client sering muncul karena pelacakan jam main (*playtime*) dan notifikasi *achievement*.
   - *Mekanisme*:
     - *Playtime Tracker* (referensi `PlayTime`): [`src/runners/50_launcher.sh`](../src/runners/50_launcher.sh) sudah mencatat `START=$(date +%s)` dan memiliki exit watchdog; durasi sesi tinggal diakumulasi lokal ke `~/.local/share/gamectl/playtime.json` lintas semua store.
     - *Offline Achievement Watcher* (referensi `Achievement Watcher` / `Sentinel`): memantau file `achievements.json` yang ditulis oleh GBE Fork secara lokal lalu memicu toast popup (`notify-send` / Phone Mini-Deck) saat achievement baru terbuka tanpa Steam Client.
   - *Titik Integrasi*: [`src/runners/50_launcher.sh`](../src/runners/50_launcher.sh) + `src/tui/71_previews.sh`.

6. **Build-Hash Verified Cheat & Fix Sharing (Ekstensi LAN Mesh `54_lan_mesh.sh`)**
   - *Masalah*: Cheat table dari internet sering menyebabkan game crash diam-diam karena versi patch/build executable berbeda.
   - *Mekanisme*: Mengikat setiap `$gdir/.cheats.json` dan profil mod dengan `AppID + SHA-256 prefix binary game`. Saat game dibuka atau dibagikan antar-peer via [`src/runners/54_lan_mesh.sh`](../src/runners/54_lan_mesh.sh), `gamectl` otomatis memvalidasi `[ HASH_MATCH ]` atau menampilkan peringatan `[ BUILD_MISMATCH ]` sebelum mengizinkan patch/freeze memori.
   - *Titik Integrasi*: [`src/runners/54_lan_mesh.sh`](../src/runners/54_lan_mesh.sh) + [`src/core/18_process_runtime.sh`](../src/core/18_process_runtime.sh).

7. **Macro & Virtual Gamepad Recorder (`$gdir/.macros.json`)**
   - *Masalah*: Grinding repetitif (crafting, farming RPG, atau latihan timing) melelahkan baik di desktop maupun handheld.
   - *Mekanisme*: Merekam dan memutar ulang urutan input deterministik (keyboard/gamepad via `uinput` opsional) per game, dapat dipicu melalui hotkey atau Phone Companion Mini-Deck.
   - *Titik Integrasi*: Subcommand opsional terpisah, profil tersimpan portabel di `$gdir/.macros.json`.

8. **cgroups v2 Live Telemetry, Anti-OOM Guard & Instant Clip Capture**
   - *Masalah*: Game dengan memory leak di Linux dapat membekukan seluruh desktop (OOM freeze), dan gamer tidak memiliki mekanisme *instant replay* ringan tanpa client Steam.
   - *Mekanisme*:
     - Memanfaatkan `SCOPE_UNIT` (`cgroups v2`) di [`src/runners/50_launcher.sh`](../src/runners/50_launcher.sh) untuk membaca konsumsi RAM/CPU real-time di [`src/runners/53_process_hud.sh`](../src/runners/53_process_hud.sh) serta menetapkan batas lunak `MemoryHigh` guna mencegah OS freeze.
     - Hook opsional ke `gpu-screen-recorder` (hardware NVENC/VAAPI, overhead <1%) untuk menyimpan klip 30 detik terakhir langsung ke `$gdir/media/`.

---

## 4. Referensi Ekosistem & Benchmark Tooling (Beyond Cheat Engine)

Cheat Engine bukan satu-satunya rujukan; berikut peta proyek open-source dan tooling ekosistem Linux/SteamOS yang menjadi referensi arsitektur maupun adapter opsional:

| Tool / Referensi | Kategori & Stack | Pola / Fitur Kunci yang Diadopsi | Status di `gamectl` |
| :--- | :--- | :--- | :--- |
| **Cheat Engine** | Windows Trainer / Debugger | Scanner multi-pass, `.CT` XML, pointer/AOB, speedhack | Referensi konsep + runner in-prefix + importer subset `.CT` |
| **`game-cheetah`** | Rust Memory Scanner | Arsitektur memory scanner & freezer native Rust lintas platform | Referensi kuat implementasi engine Tier 2 di Rust |
| **`wleeaf/cheat-engine-linux`** | C++/Qt6 Linux CE | Implementasi native kernel (`process_vm_readv`/`ptrace`/`/proc`), `.CT`, pointer rescan | Referensi teknis parser `.CT` & scan multi-threaded |
| **`PINCE`** | Python / GDB Backend | Debugging mendalam, breakpoint, *"what writes to this address"* | Adapter eksternal opsional (Tier 1) |
| **`scanmem` / `GameConqueror`** | C CLI + GTK | Scanner CLI ringan & table freezer klasik | Adapter eksternal opsional (Tier 1) |
| **`CheatTurbine`** | C++ / ImGui | Structure dissector & BFS pointer scanner ringan | Referensi fitur Live Struct Neighbor Explorer |
| **`MemSed`** | C Single-Binary | UX scanner minimalis zero-dependency | Referensi ergonomi TUI/CLI ringan |
| **`libmem`** & **`Frida`** | C/Rust Lib & JS Instrumentation | Pattern/AOB scanning library (`libmem`) & dynamic function hooking lintas Linux/Wine | Referensi developer/advanced instrumentation |
| **`PROTON_REMOTE_DEBUG_CMD`** | Proton Built-in Env | Menjalankan `Aurora.exe`/`WeMod`/trainer dalam container prefix yang sama | Mekanisme native langsung di `50_launcher.sh` |
| **`proton-trainer-launcher`** / **`DeckCheatz`** | Rust / Python Launcher | Otomatisasi pairing trainer Windows dengan prefix Proton aktif | Referensi alur `gamectl trainer` |
| **`SDH-PauseGames`** | Decky Plugin (`SIGSTOP`) | Freeze game via sinyal POSIX, auto-pause focus loss & pre-sleep | Pola langsung untuk Domain C (Item 7) |
| **`DeckyTrainers`** | Decky Plugin (`.CT` Toggles) | Mengubah file `.CT` menjadi baris toggle `ON/OFF` instan tanpa UI CE penuh | Referensi UX toggle cepat di HUD & Phone Mini-Deck |
| **`CheatDeck`** & **`MemoryDeck`** | Decky Plugins | Kontrol cheat & tuning memori cepat di handheld/fullscreen | Referensi ergonomi kontrol cepat handheld |
| **`PlayTime`** | Decky Plugin | Pelacakan durasi main non-Steam lintas store | Referensi Offline Playtime Tracker |
| **`Achievement Watcher`** / **`Sentinel`** | Electron / Local Watcher | Membaca progress achievement lokal emulator (GBE/RUNE) + popup toast | Referensi Offline Achievement Watcher (tanpa Electron) |
| **`lsfg-vk` (v2.0+)** | Vulkan Frame-Gen Layer | Frame generation universal (`2x-3x` FPS), bindless FP16, `lsfg-vk-cli` | Adapter wrapper opsional Domain G (Item 18) |
| **`NTSync` + `Wine-Wayland` + `HDR`** | Linux Kernel & Proton Stack | `/dev/ntsync` sync kernel, driver Wayland native, auto-HDR (`PROTON_ENABLE_*`) | Probe `60_doctor.sh` + wrapper toggles Domain G (Item 19) |
| **`Proton-CachyOS`** | Custom Proton (`x86-64-v3/v4`) | Runner teroptimasi + patch `ntsync`, Wayland, dan HDR | Channel tambahan di `43_proton_manager.sh` (Item 20) |
| **`OptiScaler`** | Proxy DLL Upscaler | Swap/inject DLSS -> FSR 2/3 / XeSS di game Proton/Wine | Adapter opsional Domain G (Item 16) |
| **`vkBasalt`** | Vulkan Layer | Post-processing sharpening & shader ringan tanpa ReShade Windows | Wrapper toggle opsional Domain G (Item 17) |
| **`Special K`** | Windows Engine Tweaker | Frame pacing, borderless force, HDR & mitigasi stutter | Referensi tuning runtime tingkat lanjut |
| **`Faugus Launcher`** | GTK4 + `umu-launcher` | Launcher ringan non-Steam berbasis `umu` + SteamGridDB | Benchmark UX & validasi positioning `gamectl` (lebih ringan, TUI/Rust + multi-store) |
| **`SteamTinkerLaunch` (STL)** | Bash Wrapper Hub | Orkestrasi per-game pre/post launch hooks & companion tools | Referensi pola orkestrasi (dibuat jauh lebih ramping) |
| **`Limo`** | C++/Qt Linux Mod Manager | Pola Staging Directory + Deployer native tanpa Wine MO2/Vortex | Referensi arsitektur Domain F (Item 15) |
| **`Ludusavi`** | Rust Save Backup | Basis data & heuristik path savegame lintas store & Wine prefix | Sudah diadopsi sebagian di `14_saves.sh`, diperluas `save-diff` |
| **`MangoHud`** & **`gpu-screen-recorder`** | Native Overlay & Capture | OSD telemetri performa & instant replay NVENC/VAAPI ber-overhead rendah | Integrasi wrapper & hook opsional klip 30 detik |
| **`Playnite`** & **`Xbox FSE`** | Windows Hub / OS Mode | Fullscreen controller hub & pengurangan background bloat di handheld Win11 | Benchmark UX & target integrasi shortcut Windows (Domain H) |
| **`G-Helper`** & **`Handheld Companion`** | Windows Handheld Utilities | Kontrol TDP, fan curve, virtual controller & radial overlay zero-bloat | Referensi Per-Game Power/TDP Hook di Windows (Item 23) |
| **`Lossless Scaling`** & **`RTSS`** | Windows Frame-Gen & Limiter | Universal frame generation native + frame-pacing limiter standar emas | Adapter/profil opsional Windows stack (Item 23) |
| **`CrySearch`** & **`ReClass.NET`** | Open-Source Win32 RE | Memory scanner/debugger modern & pemetaan struct memori live Win32 | Referensi Win32 `MemoryBackend` & Struct Neighbor Explorer |
| **`WeMod` / `PLITCH` / `Aurora` / `FLiNG`** | Windows Trainer Hubs | UX one-click toggle & mobile companion app berbayar (`WeMod`/`PLITCH`) | Validasi `gamectl remote` (lokal & gratis) + zero-friction Win32 launch |

> **Prinsip Adopsi** ([`docs/SOVEREIGN_ORIGINAL_PURPOSE.md`](SOVEREIGN_ORIGINAL_PURPOSE.md)): Mengadopsi *pola kerja* dan menyediakan *adapter opsional* tidak berarti mewajibkan pemasangan GUI berat (Qt/GTK/Electron) ke dalam runtime inti `gamectl`.

---

## 5. Matriks Komparasi & Kendala Teknis (Linux & Windows)

### 5.1 Perbandingan Mekanisme Native Linux ELF vs Proton/Wine vs Windows Native

| Kapabilitas | Native Linux (ELF) | Windows via Proton / UMU / Wine | Windows Native (`Win32 PE`) | Catatan Arsitektur `gamectl` |
| :--- | :--- | :--- | :--- | :--- |
| **Target PID & Isolasi** | Child resolver + `cgroups v2` scope | Child `.exe` tree + `cgroups v2` scope | `CreateProcess` + **Win32 Job Objects** | Paritas teardown bersih tree proses |
| **Memory Scan & Freeze** | `/proc/<pid>/maps` + `/proc/<pid>/mem` | `/proc/<pid>/maps` + `/proc/<pid>/mem` ke PID `.exe` | `OpenProcess` + `VirtualQueryEx` + `Read/WriteProcessMemory` | Trait `MemoryBackend` lintas OS (binary opsional) |
| **Trainer Eksternal (`.exe`)** | Tidak berlaku (`scanmem`/native) | `PROTON_REMOTE_DEBUG_CMD` / in-prefix `pfx` | Langsung native dalam 1 OS namespace | Tanpa friksi container/prefix di Windows |
| **Pause / Resume** | `SIGSTOP` / `SIGCONT` (PID / cgroup) | `SIGSTOP` / `SIGCONT` (PID `.exe` / cgroup) | `NtSuspendProcess` / `NtResumeProcess` | Setara quick-suspend konsol |
| **Speedhack** | `LD_PRELOAD` clock hook | `ceserver` / CE atau proxy DLL | Proxy DLL / Win32 hook | Berbeda mekanisme antara ELF dan PE |
| **Upscaling, Frame-Gen & Sync** | `vkBasalt` + `lsfg-vk` (Vulkan) | `OptiScaler` + `lsfg-vk` + `NTSync` + `Wayland` + `HDR` | **Lossless Scaling** + `OptiScaler` + `Special K` + `RTSS` | Opt-in wrapper & anti-cheat guarded |
| **DLL / Lib Override** | `LD_PRELOAD` / `LD_LIBRARY_PATH` | `WINEDLLOVERRIDES` (`detect_dll_overrides`) | Drop-in DLL native (loader otomatis) | Pola backup/revert atomik sebelum mutasi |
| **Save, Ephemeral & Linking** | `$gdir/saves/` + `fuse-overlayfs` / `--reflink=auto` | `$gdir/saves/` + `pfx` + `fuse-overlayfs` | `$gdir/saves/` + **NTFS Junction** (tanpa Admin) | Layout `./saves/` & `steam_settings/` identik |

### 5.2 Tujuh Invarian Keamanan & Stabilitas (Guardrails Wajib Linux & Windows)

1. **Anti-Cheat Hard-Stop Guard (Single-Player Only)**
   - Mengikuti pola WP43D pada [`PLAN.md`](../PLAN.md), seluruh fitur memory attach, trainer launcher, speedhack, dan DLL injection (`OptiScaler`/mod/ScreamAPI) **wajib** menjalankan deteksi keras terhadap signature anti-cheat (`EasyAntiCheat`, `BattlEye`, `EOSAntiCheat`, `VAC`, `Vanguard`, `nProtect`, `Denuvo Anti-Cheat`).
   - Jika terdeteksi, `gamectl` melakukan **Hard-Stop default** untuk melindungi akun pengguna dari risiko ban permanen. Ruang lingkup fitur dibatasi tegas pada game **single-player / offline**.
2. **Auto Save-Snapshot Gate**
   - Sebelum operasi write memori pertama, aktivasi freeze, peluncuran trainer `.exe`, atau modifikasi file save, `gamectl` wajib memicu backup snapshot via [`src/core/14_saves.sh`](../src/core/14_saves.sh) (`backup_save`) agar kerusakan progres dapat di-rollback instan.
3. **Bubblewrap (`--sandbox`) Namespace Boundary (Linux)**
   - Mode `--sandbox` pada [`src/runners/42_graphics_isolation.sh`](../src/runners/42_graphics_isolation.sh#L373-L375) menggunakan `--unshare-user --unshare-ipc --unshare-pid`. Proses scanner dari host tidak dapat mengakses `/proc/<pid>/mem` lintas PID/user namespace terisolasi.
   - Solusi desain: tampilkan peringatan jelas saat game berjalan dengan `--sandbox`, sediakan opsi men-spawn tool di dalam namespace sandbox yang sama, atau anjurkan non-sandbox scope (`--scope`) untuk sesi modding/trainer.
4. **Yama `ptrace_scope` & Diagnostic Probe (Linux)**
   - Banyak distro Linux mengaktifkan `kernel.yama.ptrace_scope=1`, yang hanya mengizinkan proses parent/ancestor melakukan attach ke proses target.
   - Posisi `gamectl` sebagai parent/launcher merupakan **keunggulan arsitektural**: jika engine scanner di-spawn sebagai proses anak/sibling terkontrol atau diberikan capability terukur, attach berjalan mulus tanpa harus melemahkan keamanan sistem secara global. Tambahkan probe `ptrace_scope` dan izin `/proc/<pid>/mem` di [`src/diagnostics/60_doctor.sh`](../src/diagnostics/60_doctor.sh).
5. **Zero-Bloat & Budget Compliance**
   - Setiap modul Bash baru wajib menjaga batas `<600 LOC` ([`scripts/check_loc_budget.sh`](../scripts/check_loc_budget.sh)).
   - Seluruh tool eksternal (`scanmem`, `PINCE`, `ceserver`, `OptiScaler`, `vkBasalt`, `lsfg-vk`, `gpu-screen-recorder`, `Lossless Scaling`, `Special K`, `RTSS`, trainer pihak ketiga) berstatus **opsional penuh**.
   - Penambahan komponen Rust inti harus mempertahankan `unsafe_code = "deny"` di [`crates/gamectl-core/Cargo.toml`](../crates/gamectl-core/Cargo.toml) (isolasi Win32/memory syscall pada binary/crate opsional terpisah).
6. **Windows Defender / SmartScreen False-Positive Isolation (Windows)**
   - Binary unsigned di Windows yang mengimpor `WriteProcessMemory` atau `NtSuspendProcess` hampir pasti ditandai Windows Defender sebagai `HackTool:Win32/GameHack`.
   - Solusi arsitektural mutlak: **jangan pernah** menggabungkan kode memory-write ke dalam `gamectl.exe` / `gamectl-core.exe` utama; isolasikan ke binary opsional terpisah (`gamectl-mem.exe`) agar launcher utama tetap bersih 100%.
7. **Windows Kernel Anti-Cheat Service Audit (Windows)**
   - Pada Windows, anti-cheat ring-0 (`vgk.sys` Vanguard, `BEDaisy.sys` BattlEye, `EasyAntiCheat`, `Ricochet`, `Javelin`) berjalan sebagai kernel driver dan dapat memonitor panggilan `OpenProcess` bahkan hanya untuk membaca memori.
   - Sebelum attach memori atau DLL injection di Windows, engine wajib memeriksa **baik artefak di direktori game maupun status driver/service kernel aktif** (`sc query` / service enumeration).

---

## 6. Roadmap Bertahap (Tier 1 -> Tier 2 -> Tier 3)

### Tier 1 — Foundation, Bridge & Multi-Store UX Polish (Quick Win, Zero Bloat di Core)
Fokus membuka akses in-gameplay & menyempurnakan UX multi-store dengan memanfaatkan komponen `gamectl` yang sudah ada:
- [ ] **Store-Aware Action Palette** (`src/tui/72_store_tui.sh` + `70_dashboard.sh`): menu aksi kontekstual per store (`GOG`, `Epic` termasuk ScreamAPI, `Steam/Standalone`).
- [ ] **Real Child-PID Resolver** di `18_process_runtime.sh` (petakan PID wrapper Proton/UMU ke PID `.exe` / ELF aktual).
- [ ] **Instant Pause / Resume** (`SIGSTOP` / `SIGCONT`) dari `53_process_hud.sh` dan CLI, termasuk opsi auto-pause focus/pre-sleep.
- [ ] **In-Prefix Trainer Launcher** (`gamectl trainer` / `gamectl pfx run` + `PROTON_REMOTE_DEBUG_CMD`) menggunakan `prepare_windows_runner_env()`.
- [ ] **Optional External Tool Bridge** (`scanmem`, `PINCE`, `ceserver`) dari Process HUD.
- [ ] **Modern Pipeline Toggles & Probe**: probe `/dev/ntsync` di `60_doctor.sh`, toggle `PROTON_USE_NTSYNC=1`, `PROTON_ENABLE_WAYLAND=1`, `PROTON_ENABLE_HDR=1`, serta `lsfg-vk` / `vkBasalt` / `OptiScaler` di `40_wrappers.sh` & `45_wrapper_tui.sh`.
- [ ] **Multi-Channel Proton Manager** di `43_proton_manager.sh` (`GE-Proton` + `Proton-CachyOS`) dan **Playtime Tracker Dasar** (`START` + exit watchdog `50_launcher.sh` ke `playtime.json`).
- [ ] **Anti-Cheat Hard-Stop Guard** + **Auto Save-Snapshot Gate** + probe `ptrace_scope` di `60_doctor.sh`.

### Tier 2 — Native Sovereign TUI Memory Engine & Windows Shared Core
Fokus menyediakan engine memory scanner ringan bawaan `gamectl` serta fondasi Windows berbasis Shared Rust Core:
- [ ] Engine Rust ringan berbasis `/proc/<pid>/maps` + `/proc/<pid>/mem` (exact, unknown initial, increased/decreased, changed/unchanged, range, multi-type `i32/i64/f32/f64`, pola `game-cheetah`).
- [ ] **Guided "Zero-Skill" Cheat Wizard**, **Live Struct Neighbor Explorer** (`+-256 byte` live table), dan **ON/OFF Cheat Toggles ala `DeckyTrainers`** di antarmuka `fzf` `53_process_hud.sh`.
- [ ] Live value write & background freeze loop yang terhubung ke watchdog exit di `50_launcher.sh`.
- [ ] **Build-Hash Verified `.cheats.json`** (`AppID + SHA-256 prefix binary`) dan **Offline Achievement Watcher** (membaca `achievements.json` GBE Fork).
- [ ] **Windows Shared Core Bootstrap (`RFC_WINDOWS_SUPPORT` v2)**: kompilasi `crates/gamectl-core` target `x86_64-pc-windows-msvc`, wrapper tipis `gamectl.cmd`/`gamectl.ps1` (PS 5.1), Win32 Job Objects, dan paritas layout `./saves/` + NTFS Directory Junction.

### Tier 3 — Full Cross-Platform In-Gameplay Ecosystem
Fokus menyempurnakan kedalaman fitur dan diferensiasi unik lintas Linux & Windows:
- [ ] **Pointer Chain & AOB Signature Scanner** + importer subset `.CT` (Cheat Engine XML) -> toggle ON/OFF di HUD & Phone Mini-Deck.
- [ ] **Windows Memory & Handheld Parity (`gamectl-mem.exe` terpisah)**: Win32 `MemoryBackend` (`OpenProcess`/`Read/WriteProcessMemory`), `NtSuspendProcess`/`NtResumeProcess`, Kernel Anti-Cheat service audit, drop-in DLL staging (`OptiScaler`/`Special K`/`ScreamAPI`), dan Per-Game Power Plan / TDP Hook.
- [ ] **Phone Companion Mini-Deck (`gamectl remote`)**: ephemeral HTTP/WebSocket micro-server + QR/PIN untuk kontrol tanpa Alt-Tab (Linux & Windows).
- [ ] **Ephemeral CoW "Dirty-Run" Mode (`--ephemeral`)** via `fuse-overlayfs`/`btrfs` + **Save Time-Machine Branching** (`--reflink=auto`) + `gamectl save-diff`.
- [ ] **Dynamic Speedhack** (`LD_PRELOAD` time-scale untuk ELF native & bridge Wine) + **Fullscreen / Handheld Hotkey IPC**.
- [ ] **cgroups v2 Live Telemetry & `MemoryHigh` Anti-OOM Guard** + hook opsional **`gpu-screen-recorder`** klip 30 detik + **Macro/uinput Recorder**.
- [ ] **Staging/Deployer Mod Profile Manager** ala `Limo` (`Vanilla` / `Modded` / `Trainer-Debug`) di atas `detect_dll_overrides()`.

---

## 7. Keputusan Desain Terbuka (Sebelum Promosi ke RFC / `PLAN.md`)

Hal-hal berikut perlu diputuskan sebelum diangkat menjadi RFC implementasi resmi:
1. **Penempatan Engine Memori Rust (`gamectl-mem` vs `gamectl-core`)**: Memisahkan binary/crate `gamectl-mem` (Linux `/proc/<pid>/mem` + Windows `gamectl-mem.exe`) hampir pasti lebih unggul dibanding menggabung ke `gamectl-core` karena menjaga `unsafe_code = "deny"` di core sekaligus mencegah false-positive Windows Defender pada launcher utama.
2. **Kompatibilitas Format Cheat Table**: Sejauh mana dukungan importer `.CT` diperlukan (hanya subset address/pointer/AOB statis ke `.cheats.json`, atau mendukung fitur lanjutan).
3. **Mekanisme Hotkey Wayland / Gamescope**: Memilih pendekatan murni *compositor-delegated* (keybind desktop memanggil CLI IPC `gamectl live ...`) atau menyertakan listener opsional untuk gamepad chord di handheld (Steam Deck / ROG Ally).
4. **Strategi CoW Filesystem (`--ephemeral` & Save Time-Machine)**: Menetapkan perilaku default pada filesystem non-Btrfs (`fuse-overlayfs` + `cp --reflink=auto` fallback) dan batas ukuran snapshot agar tidak memenuhi disk user.
5. **Batas Keamanan `gamectl remote`**: Menjamin binding hanya ke interface lokal/LAN/Tailscale dengan ephemeral token/PIN sekali pakai dan auto-shutdown segera saat game exit.
6. **Revisi Resmi `RFC_WINDOWS_SUPPORT.md`**: Apakah `docs/RFC_WINDOWS_SUPPORT.md` akan di-supersede langsung oleh kontrak baru berbasis Shared Rust Core (tanpa `DepotDownloader.exe` .NET) saat masuk fase implementasi Windows.
