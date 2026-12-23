# QTV Hub — Tài liệu kỹ thuật reverse engineering

Đối tượng: `C:\Users\Admin\AppData\Local\QTV Hub\profmanag-desktop.exe` v0.4.11, `uninstall.exe`, Android pack `F:\qtv hud\android-vip` v2.4.1.
Nguồn dữ liệu: REA 7.2.0 (inspect_artifact, PE imports/exports/resources/load-config, hardening, release-exposure audit, rust-binary), đọc bundle frontend Tauri (giải nén Brotli), quan sát runtime máy đang chạy ngày 23/12/2026 (process/cmdline, TCP, ADB, file workspace). Không decompile native (không có Ghidra/IDA/Hopper/Kuna trên máy phân tích).

---

## 1. Định danh artifact

| Trường | `profmanag-desktop.exe` | `uninstall.exe` |
|---|---|---|
| Kích thước | 36.611.584 bytes | 83.237 bytes |
| SHA-256 | `6F00EB2309C97EDDFE86AC857369EA68FC24A74D143DECA222FCEDC28D793E59` | `1624FD1CBFFD7DAE64C165B6AF144A32AB3BCC848A5C5C415D212F62F010120E` |
| Định dạng | PE32+ x64 GUI, machine `0x8664`, image base `0x140000000` | PE NSIS 3.11 (`Nullsoft.NSIS.exehead`) |
| Version | File/Product 0.4.11, ProductName/CompanyName `QTV Hub` | 0.4.11 |
| Chữ ký số | Không (Authenticode directory = 0) | Không |
| Khác | PDB `profmanag_desktop.pdb`; debug directory có; 0 export; 39 DLL / 601 import; impHash `73017213e818e33e55d3c76d56f015f7` | Script nén LZMA, không trích xuất |

Section của `profmanag-desktop.exe`:

| Section | VA | VSize | RawOff | RawSize |
|---|---|---|---|---|
| `.text` | `0x1000` | `0x018EC250` | `0x400` | `0x018EC400` |
| `.rdata` | `0x18EE000` | `0x0087F372` | `0x18EC800` | `0x0087F400` |
| `.data` | `0x216E000` | `0x0000A850` | `0x216BC00` | `0x00007A00` |
| `.pdata` | `0x2179000` | `0x001528BC` | `0x2173600` | `0x00152A00` |
| `.rsrc` | `0x22CC000` | `0x00011390` | `0x22C6000` | `0x00011400` |
| `.reloc` | `0x22DE000` | `0x0001317C` | `0x22D7400` | `0x00013200` |

Hardening (PE header): `DYNAMIC_BASE`, `HIGH_ENTROPY_VA`, `NX_COMPAT` bật; `FORCE_INTEGRITY`, `NO_SEH`, `GUARD_CF` tắt; `GuardFlags=0x100` (`IMAGE_GUARD_CF_INSTRUMENTED`, không có bảng GuardCF function); `GuardXFGCheckFunctionPointer`/`GuardXFGStart`? có `GuardXFGCheckFunctionPointer` tại `0x1418ef408`; security cookie `0x142175800`; TLS directory có nhưng `callbacks=[]`; không Authenticode.

Bằng chứng build:
- `D:\profmanag\apps\desktop\src-tauri\src\main.rs`, `crates\profmanag-manager\src\*.rs`, `phone_layout.rs`, `phone_splash.rs`, `phone_sim.rs`, `phone_host.rs`.
- Cargo registry: `C:\Users\OS\.cargo\registry\src\index.crates.io-1949cf8c6b5b557f\...`; rustc commit `/rustc/48a229ceaefd4985c50990b14116b6d856af0985/`.
- Chuỗi còn sót: `D:\QTV Hub`, `D:\profmanag\apps\desktop\src-tauri`, `apps\desktop\src-tauri\src\main.rs`.

---

## 2. Công nghệ & thành phần

### 2.1 Desktop app

| Thành phần | Chi tiết |
|---|---|
| Shell | Tauri 2.12.0 (Rust), WebView2 runtime `159.0.4402.72` |
| WebView data | `C:\Users\Admin\AppData\Local\org.profmanag.manager\EBWebView` |
| UI | React 19 (`react.transitional.element`) + Vite, tiếng Việt mặc định, chuyển `en` |
| CSP | `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src ipc: http://ipc.localhost; object-src 'none'; frame-src https://www.google.com; base-uri 'self'` |
| Frontend đã trích xuất | `/assets/index-BGE5NgQL.js` (3.463 bytes), `/assets/main-CL5MA2hE.js` (1.258.491 bytes), `/assets/index-Cevw2NZh.css`, `index.html`; font Inter 7 file woff2; logo `logo-manager-DdBAqmlc.png`, `logo-tbrowser-C7SjpDk6.png`, `logo-android-BSEHpOmS.png`, `antigravity-color-DgAQAdn3.svg` |
| Frontend gọi | 150 lệnh Tauri (`k(cmd,args)`, 261 call), plugin `dialog`, `image`, `event`, `window`, `resources` |
| Rust crates thấy trong binary | `rusqlite 0.40.2`, `serde_json 1.0.151`, `http 1.5.0`, `urlpattern 0.6.0`, `minisign-verify 0.2.5`, `tauri-plugin-updater 2.13.1`, `tauri-plugin-dialog`, `tauri-plugin-image`, `serialize-to-javascript 0.1.2`, `libphonenumber` |
| App data | `%LOCALAPPDATA%\ProfManag\` (tạo lúc chạy): `manager.sqlite3`, `manager.sqlite3-wal/-shm`, `manager.lock`, `profiles/`, `browsers/`, `sessions/`, `backups/`, `extensions/`, `fonts/`, `logs/`, `phone-host/`, `phone-apps/`, `cloud-sync/`, `locks/`, `phone-ports.json`, `window-layout.json`, `android-location.json` |
| Local API | `http://127.0.0.1:51789` (quan sát runtime; 401 khi thiếu token) |
| Kết nối cloud | `api.qtvhub.net` → Cloudflare `104.21.84.118:443`, `172.67.191.149:443` |

DLL import chính (601 hàm): `kernel32.dll`(135), `user32.dll`(168), `gdiplus.dll`(41), `ws2_32.dll`(26), `advapi32.dll`(11), `ntdll.dll`(11), `shell32.dll`(11), `crypt32.dll`(10), `ole32.dll`(10), `comctl32.dll`(5), `ADVAPI32.dll`(5), `KERNEL32.dll`(65), `dwmapi`, `virtdisk`, `iphlpapi`, `bcrypt`, `bcryptprimitives`, `userenv`?… Hàm đáng chú ý: `CredReadW/CredWriteW/CredDeleteW`, `RegOpenKeyExW/RegQueryValueExW/RegCreateKeyExW/RegGetValueW`, `CreateNamedPipeW/CreateFileW/CreateProcessW/ShellExecuteExW`, `SetWindowsHookExW/SendInput/keybd_event/GetAsyncKeyState/RegisterRawInputDevices/FindWindowW/EnumWindows`, `WSASocketW/WSASend/WSARecv/WSAIoctl`, `CertOpenStore/CertGetCertificateChain/CertVerifyCertificateChainPolicy`, `BCryptGenRandom`, `DeviceIoControl`, `NtDeviceIoControlFile/NtCreateNamedPipeFile`, `GlobalMemoryStatusEx`, `GetVolumeInformationW`.

### 2.2 Dữ liệu cục bộ (SQLite / file)

- `manager.sqlite3` (WAL, `PRAGMA user_version=12`, `foreign_keys=ON`, transaction `BEGIN IMMEDIATE … COMMIT`):
  - `settings(key, value)`: `'api'` = token Local API, `'app'` = cấu hình JSON (ngôn ngữ, IP channel `profmanag.ipChannel`: auto/ip2location/ip-api/ipwho/ipinfo/ipapi-co…).
  - `proxy_secrets(account, value)`: `SELECT/INSERT…ON CONFLICT/UPDATE/DELETE` (mật khẩu proxy).
  - `profiles`: `id, name, folder, tags, notes, color, muted, cloud, proxy, proxy_password, has_password, saved_proxy, proxy_rotation_count/next/label, hardware/fingerprint, draft, revision, deleted, data_version, browser_version, last_opened_at, created_at, updated_at, state, progress, recovered, window_hidden, error, plaintext_cookies`.
  - `backups`, `logs`.
- Windows Credential Manager: tiền tố `org.profmanag.proxy/` (mật khẩu proxy); lỗi chuỗi có ghi chú *Windows Credential Manager (Control Panel > Credential Manager)*.
- Tệp: `root-access.json`, `auth.json`, `recover.json`, `profile.json`, `phone-pack.json`, `phone-ports.json`, `pack.json`, `.qtvhub-backup`, `.qtvhub-tmp`, `.profmanag-cookie-storage.json`, `profmanag-cookie-migration.json`, `backup.zip`, `*.pdb`? không có.
- Cookie browser: named pipe `\\.\pipe\profmanag-cookies-<pid>`; Chromium args `--profmanag-cookie-pipe=`, `--profmanag-cookie-storage=plaintext_local_v1`, `--profmanag-rendering=portable_lab_v1`; đọc `Local State`, `Default/Network/Cookies` (`PRAGMA integrity_check`, `SELECT COUNT(*) FROM cookies WHERE length(encrypted_value)>0`), copy cookie, Google cookie domains (`googleusercontent.com`, `accounts.google.com`, `clients2.google.com`).

---

## 3. Kiến trúc & danh mục lệnh

### 3.1 Sơ đồ tầng

```
Người dùng UI (React trong Tauri WebView2) ──IPC invoke(cmd,args)──► Rust profmanag-manager
AI tool ngoài (Claude Code, Codex, Cursor, Antigravity, Playwright, script)
   ├─ HTTP 127.0.0.1:<port> + Authorization: Bearer / x-api-key ──► Local API server (Rust)
   └─ MCP stdio/HTTP ──► (dùng token như trên)
Rust backend
   ├─ SQLite manager.sqlite3  ├─ Windows Credential Manager  ├─ %LOCALAPPDATA%\ProfManag files
   ├─ Browser: TBrowser/Chromium/Chrome riêng từng profile + CDP/Playwright + cookie pipe
   ├─ Android: phone-host (Go) ─► phone-vm (QEMU) + phone-proxy + phone-decoder + phone-frame + python modem + adb/scrcpy
   └─ HTTPS api.qtvhub.net (account/sync/packs/fonts/extensions/updates)
```

### 3.2 Module Rust (`crates\profmanag-manager\src\`)

`lib.rs, api.rs, mcp.rs, ai.rs, ai_cli.rs, ai_tools.rs, automation.rs, server_profiles.rs, proxies.rs, proxy_rotation.rs, portable_cookies.rs, browser_input.rs, browser_download.rs, cdp.rs, human_touch.rs, human_input.rs, profile_window.rs, backups.rs, phones.rs, phone_api.rs, phone_control.rs, phone_apps.rs, phone_env.rs, phone_sms.rs, phone_mic_relay.rs, phone_shots.rs, android_pack.rs, android_tidy.rs, wsl_setup.rs, cloud.rs, cloud_data.rs, font_sync.rs, extensions.rs, diagnostics.rs`; desktop: `main.rs, phone_host.rs, phone_layout.rs, phone_sim.rs, phone_splash.rs, config.rs`.

### 3.3 Nhóm lệnh Tauri (150 lệnh frontend gọi; backend còn nhiều lệnh trong chuỗi)

| Nhóm | Lệnh |
|---|---|
| Hồ sơ / manager | `manager` (action start/stop/etc.), `manager_batch`, `profiles_meta`, `profiles_window`, `profiles_clear_cache`, `copy_profile_cookies`, `backup_profile`, `restore_backup`, `delete_backup`, `list_backups`, `backups_open` |
| Proxy | `proxies_list/add/update/delete/sync`, `proxy_rotation_get/set/select`, `proxies_rotate`, `check_proxy`, `check_ip` |
| Điện thoại | `phones_list/presets/create/update/set_deleted`, `phone_start/stop/recover/view/arrange`, `phone_env`, `phone_follow_network`, `phone_new_identity`, `phone_storage/disk/purge/purge_many/clear_caches`, `storage_*` (info/target/open/move_data/move_phones/move_all/compact_phones/split_plan/split_phones/state/reclaimable), `phone_settings_get/open/reopen`, `phone_graphics_set`, `phone_boost_set`, `phone_volume_set`, `phone_mic_set`, `phone_gps_get/set/list`, `phone_sim_get/set/list/identify`, `phone_root_access/list/set`, `phone_game_list/set`, `keymap_get/save/edit/set_enabled/set_labels`, `phone_set_meta/muted/rest_mode/deleted`, `phone_device_ids/stored_ids/muted`, `phone_pack_status/state/set`, `phone_resources`, `phone_environment_stop`, `phone_ps`? |
| Android env | `android_status`, `android_install`, `android_uninstall`, `android_install_state`, `hypervisor_fix`, `wsl_setup_start/state/cancel`, `wsl_restart_pc` |
| Ứng dụng phone | `phone_apps_list/add_catalog/add_apk/delete` |
| AI | `ai_key_status/set/delete`, `ai_run/running/cancel`, `ai_cli_models/run`, `ai_tools_status`, `ai_tool_connect/disconnect` |
| Cloud / tiện ích | `cloud_status/login/logout/change_password`, `app_update_check/install`, `announcements`, `extensions_list`, `extension_add_folder/add_webstore/update/set_enabled/delete`, `font_catalog`, `diagnostics`, `support_log`, `api_settings/save_api_settings/regenerateToken/open_api_docs`, `set_language`, `open_link`, `clipboard_text` |
| Sync cửa sổ | `sync_window`, `sync_arrange`, `sync_monitor`, `sync_show`, `sync_start/stop`, `sync_fill_run/set/stop`, `sync_save_layout`, `sync_layout_cells`, `sync_plan_windows`, `sync_windows`, `sync_running`, `sync_monitors` |

### 3.4 Biến môi trường & tham số

`PROFMANAG_SERVER_URL`, `PROFMANAG_LOCAL_API_PORT`, `PROFMANAG_DATA_ROOT`, `PROFMANAG_MANAGER_CONFIG`, `PROFMANAG_IPINFO_TOKEN`, `PROFMANAG_ANDROID_RUNTIME` (`wsl`/…), `PROFMANAG_ANDROID_CAMERA`, `PROFMANAG_VM_DIRECT`, `PROFMANAG_VM_OVERLAY_PRESET`, `PROFMANAG_VM_TOOLS_DISTRO`, `PROFMANAG_PHONE_*` (START/WORKSPACE/SLOTS/BOOT/BOOT_SLOT/BOOT_SETTLE/FPS/VIDEO_BUFFER/SLOW_AFTER/DISKS/INSTALL_SLOTS/LIVE_TOUCH/TOUCH_DEBUG/BAR_DEBUG), `PROFMANAG_TICKET_KEY_FILE`, `PROFMANAG_CAMERA_RELAY_URL`, `QTV_HUB_TOKEN`, `WSLENV`, `RUST_MIN_STACK`, `CAMERA_RELAY_TOKEN`, `QTVPACK1` (magic pack?).

---

## 4. Local API, MCP & bảo mật

- Bind loopback; từ chối `Host` lạ (`forbidden_host`), `Origin` lạ (`forbidden_origin`), thiếu/sai token (`unauthorized`); nhận `Authorization: Bearer <token>` hoặc `x-api-key`; so sánh token kiểu `timingSafeEqual` phía app; header `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`.
- Token lưu `settings.key='api'`; truyền cho AI CLI qua env `QTV_HUB_TOKEN`; UI hướng dẫn:
  - Claude Code: `claude mcp add …` / chạy terminal;
  - Cursor: thêm vào `~/.cursor/mcp.json`;
  - Antigravity: `mcp_config.json`;
  - cảnh báo UI: *Copy includes the real API key. Configuration files store the key in plain text; do not share. claude.ai and Claude Desktop cannot call 127.0.0.1.*
- AI providers hỗ trợ: Claude/Claude Code, Gemini, Cursor, OpenAI, Windsurf, OpenRouter, Antigravity, custom OpenAI-compatible (`baseUrl`); Anthropic dùng `x-api-key`, `anthropic-version`, `/v1/messages`.
- Endpoint Local API:

| Nhóm | Method + path | Ghi chú |
|---|---|---|
| Trạng thái | `GET /v1/status` | version, số browser profile, số đang chạy |
| Hồ sơ | `GET /v1/profiles`; `GET /v1/profiles/{id}` (UUID); `POST /v1/profiles/{id}/start` body `automation`, `hidden`, `slot`, `of`; `POST /v1/profiles/{id}/stop`; `POST /v1/profiles/{id}/window` (`visible`); `GET /v1/operations/{id}` (pending/succeeded/failed) | `start` trả operation; `automation=true` mở endpoint automation |
| Automation | `GET /v1/profiles/{id}/automation` → `ws_endpoint`, `human_ws_endpoint` (Playwright/Puppeteer `connectOverCDP`); `POST /v1/profiles/{id}/browser/{navigate,text,evaluate,click,type,scroll}` | `human_*` mô phỏng chuột phím người; text cắt 100000 ký tự; scroll ≤10000 px; type ~8 ký tự/s, ≤500 |
| Backup | `GET /v1/profiles/{id}/backups`; `POST …/backup`; `POST …/restore` | ZIP |
| Proxy | `GET /v1/proxies`; `POST /v1/proxies/check` | trả exit IP/country/timezone |
| Phone | `GET /v1/phone-presets`; `GET /v1/phones`; `GET /v1/phones/{id}`; `POST /v1/phones/{id}/start|stop|recover`; `POST /v1/phones/{id}/new-identity`; `POST /v1/phones/{id}/region/follow-network`; `POST /v1/phones/{id}/proxy`; `GET/POST /v1/phones/{id}/proxy-rotation`; `POST /v1/phones/{id}/proxy-rotation/select` (`index`); `GET/PATCH /v1/phones/{id}/settings`; `GET /v1/sim-carriers`; `POST /v1/phones/{id}/adb/{tap,swipe,text,key,open-app,open-url,force-stop,clear-data}`; `POST /v1/phones/{id}/sms`; `POST /v1/phones/{id}/files`; `GET /v1/phones/{id}/screenshot` (png_base64) | text giới hạn ASCII ≤300; key enum back/home/recents/enter/delete/tab/escape/up/down/left/right/page_up/page_down; swipe `duration_ms` 50–5000 |
| AI | `POST /v1/messages` | Anthropic-compatible |

- Tauri frontend nhúng trang “Tài liệu API” (`apiDocs.tsx`) render toàn bộ reference Local API (quickstart, human, browser, playwright, window, profile-create, phone-create, phone-flow…).

---

## 5. Cloud API, updater & tài nguyên ngoài

- Base `https://api.qtvhub.net` (Cloudflare). Endpooint quan sát trong binary:

| Nhóm | Endpoint |
|---|---|
| Auth | `/v1/auth/login`, `/v1/auth/logout`, `/v1/auth/nonce` |
| Account | `/v1/me`, `/v1/me/password`, `/v1/me/usage`, `/v1/me/maintenance`, `/v1/me/announcements`, `/v1/me/device/certificate`, `/v1/me/device-sync`, `/v1/me/profile-launch/permit` |
| Profiles | `/v1/me/profiles`, `/v1/me/profiles/`, `/v1/me/profiles/meta`, `/v1/me/profiles/fingerprint` |
| Phones | `/v1/me/phones`, `/v1/me/phones/`, `/v1/me/phone-presets`, `/v1/me/phone-apps` |
| Proxies | `/v1/me/proxies`, `/v1/me/proxies/sync`, `/v1/me/proxies/delete` |
| Extensions/fonts | `/v1/me/extensions`, `/v1/me/extensions/`, `/v1/me/font-set`, `/v1/me/font-set/platform-version`, `/v1/me/font-files/upload|commit|download` |
| Packs/builds | `/v1/android-packs/current`, `/v1/android-packs/current?channel=adv|vip`, `/v1/browser-builds/…`, `/v1/browser-builds` |
| Khác | `/v1/messages` |

- Trường tài khoản: `username, display_name, is_admin, plan_name, license_granted_at, expires_at, max_profiles, max_phone_profiles, max_cloud_profiles, platform, role`.
- Updater: `https://api.qtvhub.net/v1/app/update/{{target}}-{{arch}}/{{current_version}}`; xác minh minisign, pubkey base64 nhúng trong binary: `dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IEUxMkJGMjc0OEMwMkExN0IKUldSN29RS01kUElyNFQ5bURYeW42YVAvM25FT09NWjNpTmxvM3plNURXeXQ1d1hmNkNWdEdPaHYK` (key ID `E12BF2748C02A1 7B`).
- Dịch vụ đo IP: `ip2location.io`, `ip-api.com/json/?fields=status,countryCode,timezone,lat,lon,query`, `ipwho.is`, `ipinfo.io/json?token=`, `ipapi.co/json`.
- Tải WSL: `https://github.com/microsoft/WSL/releases/download/3.0.1/wsl.3.0.1.0.x64.msi`.
- Hỗ trợ: `https://www.facebook.com/qtvhub`, `https://t.me/qtvhubsupport`; frame Google Maps `https://www.google.com/maps?q=`.

---

## 6. Runtime Android VM (`android-vip`)

### 6.1 Cây tiến trình lúc quan sát (23/12/2026)

| PID | Tiến trình | Ghi chú |
|---|---|---|
| 172 | `profmanag-desktop.exe` | thư mục cài `C:\Users\Admin\AppData\Local\QTV Hub`; Local API `:51789`; cloud `104.21.84.118:443`; nối `127.0.0.1:34000` (touch) |
| 10528 | `msedgewebview2.exe` | `--webview-exe-name=profmanag-desktop.exe --webview-exe-version=0.4.11 --user-data-dir=…\org.profmanag.manager\EBWebView` |
| 13716 | `adb.exe` | `…\.local\wsl\scrcpy-win64-v5.0\adb.exe -s 127.0.0.1:6200 shell -n "…dumpsys activity…logcat -b events…wm_set_resumed_activity…cmd game list-modes…"` |
| 12324 | `profmanag-phone-host.exe` | Go 1.27.1, module `github.com/phuoctamm/profmanag`; args `--workspace "F:\qtv hud\android-vip\workspace" --credentials …\ProfManag\phone-host\<id>.auth.json --phone <uuid> --port 6200 --stdin-control --runtime vm --adb …` |
| 19984 | `phone-vm.exe` | QEMU 10.2.0, bản build lại, 23.82 MB |
| 14392 | `phone-proxy.exe` | Go 1.26.8, lõi sing-box, 78.15 MB; `run -c …\phones\<id>\proxy.json`; listen `127.0.0.1:28000`, `:38000` |
| 17392 | `phone-decoder.exe` | FFmpeg `avcodec-62.dll`/`avutil-60.dll`, D3D11VA; args `24000 …\ring.img` |
| 1236 | `phone-frame.exe` | cửa sổ SDL, `--loading 1 640 0 1080 2075 174 184 phone-icon.png` |
| 18924 | `python.exe` (3.11 nhúng) | `-X utf8 …\android\runtime\net\modem_sim.pyc --port 30000 --identity …\modem.json --log …\modem.log --ril cuttlefish`; listen `127.0.0.1:30000` |
| 18128 | `adb.exe` | server `adb -L tcp:5037 fork-server server --reply-fd 580` |

Kết nối TCP chính: `phone-vm` listen `6200, 20000, 20001, 24000, 26000, 32000, 34000, 36000`; outbound tới `127.0.0.1:30000`; `phone-proxy` listen `28000, 38000`; `desktop` → `34000`; `phone-vm` outbound ra internet `64.233.188.188:5228` (Google push qua mạng host).

### 6.2 QEMU / VM

| Hạng mục | Giá trị |
|---|---|
| Binary | `workspace\.local\vmm\qemu10\phone-vm.exe`, 23.82 MB, banner `QEMU emulator version 10.2.0 (v10.2.0-12105-g0f12d445bd)`, `VERSION` = `10.2.0`; phụ trợ `SDL2.dll`, `SDL2core.dll`, `libgtk-3-0.dll`, `libspice-server-1.dll`, `libvirglrenderer-1.dll`, `libslirp-0.dll`, `libusb-1.0.dll`, `libcurl-4.dll`, `libcrypto-3-x64.dll`, GStreamer/FFmpeg DLL, `libcapstone.dll`… |
| Lệnh | `-object secret,id=ovlsec,file=\\.\pipe\ph-82b941e28f37f0d37dbfc7b9… -M q35,i8042=off -no-reboot -accel whpx -cpu Haswell-noTSX,-tsc-deadline -smp 4 -m 4096 -kernel …\kernel.dec -initrd …\initrd.img -append "…ph.*…" -object iothread,id=io0 -device virtio-scsi-pci,id=scsi0,iothread=io0 …` |
| Đĩa | `rootfs.img` raw readonly; `data.img` raw; `overlay-qtv-adv.img` `format=luks,key-secret=ovlsec,readonly=on`; `ring.img` raw `cache=writeback`; mọi ổ `scsi-hd,bus=scsi0.0,vendor=SAMSUNG,product=UFS-KLUFG8RHDB,ver=0300,opt_io_size=65536` |
| Chardev | `ser0` `127.0.0.1:20000`, `ser1` `:20001` (serial log `console.log`, `console2.log`), `vd` `:24000` (virtserial `ph.vdec`), `clip` `:26000` (`ph.clip`), `cam` `:32000` (`ph.cam`), `mic` `:36000` (`ph.mic`), `mdm` client tới `127.0.0.1:30000` (reconnect 1000ms, `ph.modem`), `tch` `:34000` (virtserial `ph.touch`) |
| Mạng | `-netdev user,id=n0,hostfwd=tcp:127.0.0.1:6200-:5555`, `-device virtio-net-pci,netdev=n0,mac=a6:e8:d2:7e:b0:f4` |
| Hiển thị | `-vga none -device virtio-gpu-gl-pci,xres=1080,yres=2400 -display sdl,gl=on,show-cursor=on -name phone0`; `-device qemu-xhci -device usb-tablet -device usb-kbd`; `-monitor none -parallel none` |
| SMBIOS | `type=0,vendor=Samsung,version=S918BXXS8CYBD,date=03/06/2025`; `type=1,manufacturer=samsung,product=SM-S918B,version=1.0,family=GalaxyS23Ultra` |
| Accel log | `qemu.err`: `WHPX: setting APIC emulation mode in the hypervisor` / `Windows Hypervisor Platform accelerator is operational` / `whpx: injection failed, MSI (0, 0) …` |
| Boot log | `console.log`: `[0.000000] Linux version 6.18.33.2-microsoft-standard-WSL2+ …`; `virtio_gpu: loading out-of-tree module taints kernel`; `zram swap 3917 MB on`; `=== ph-vmm initramfs Wed Dec 23 06:33:28 UTC 2026 ===`; `stage=android`; `gralloc: Android's YV12 layout in /vendor/lib64/hw/gralloc.cros.so`; `arm-hide: done before Android`; `exec init: qemu=1 androidboot.hardware=redroid …`; `ph-boot: zygote/system_server/done`; `cloak: gpio_keys node recreated`; `ph-keyboard: Gboard set to English only`; `healthd: battery l=…` |

### 6.3 Kernel & khởi động

- Kernel: `Linux version 6.18.33.2-microsoft-standard-WSL2+ (root@DESKTOP-ECFNPKE) (gcc (Ubuntu 13.3.0-6ubuntu2~24.04.1) 13.3.0, GNU ld 2.42) #45 SMP PREEMPT_DYNAMIC Sun Dec 20 11:37:20 +07 2026`.
- Kernel cmdline (QEMU `-append`): `console=ttyS0 earlyprintk=serial printk.devkmsg=on loglevel=6 panic=-1 ph.stage=android ph.zram=1024 ph.gpu=1 ph.input=1 ph.kms=1 ph.stream=1 ph.ovl=1 ph.channel=adv ph.wifi=1 ph.vdec=relay fbcon=map:9 ph.proxy=28000 ph.proxymux=38000 ph.modem=37210:30000 ph.modemvp=1 androidboot.serialno=4FZRMKMR49IY ph.wm=42c5896d61be8bc312f20a8e`.
- `host.log` (máy `<id>`): `new data disk from …\s1\data-template.img`; `preparing overlay-digitalis-adv.img` (7.8 s), `preparing overlay-qtv-adv.img` (9.5 s); `launch: index 0, adb 6200, memory 4096 MiB, 4 CPUs (Haswell-noTSX,-tsc-deadline), proxy false, preset lab-c 1080x2400`; `proxy tunnel listening 0.5 s (direct true)`; `profile: JP, Asia/Tokyo (2.0 s)`; `qemu started 2.7 s after launch`; `Android done at 26.7 s, its adbd answered at 27.6 s`; `booted in 27.9 s (qemu pid 19984)`.

### 6.4 Android khách

| Thuộc tính | Giá trị runtime |
|---|---|
| Version | Android 14, SDK 34, security patch `2024-05-01`, `ro.build.type=user`, `ro.debuggable=0`, `ro.secure=1`, SELinux `Disabled` |
| Build | `UP1A.231005.007`, `A526BXXS8GXE1`; fingerprint `samsung/a52xqxx/a52xq:14/UP1A.231005.007/A526BXXS8GXE1:user/release-keys` |
| Model | `SM-A526B` (Galaxy A52 5G), brand `samsung`, device `a52xq`, product `a52xqxx`, board/platform `lito`, `ro.hardware=qcom`, `ro.boot.hardware=qcom`, verified boot `green`, `first_api_level=30`, `vndk=34` |
| Base | Redroid: `init second_stage qemu=1 androidboot.redroid_width=1080 androidboot.redroid_height=2400 androidboot.redroid_dpi=420 androidboot.redroid_gpu_mode=host androidboot.redroid_gpu_node=/dev/dri/renderD128 ro.hardware.gralloc=cros androidboot.use_redroid_omx=1 androidboot.redroid_fps=60 androidboot.hardware=qcom androidboot.flash.locked=1 androidboot.verifiedbootstate=green androidboot.veritymode=enforcing androidboot.dynamic_partitions=true androidboot.bootdevice=1d84000.ufshc androidboot.bootloader=A526BXXS8GXE1 androidboot.serialno=4FZRMKMR49IY androidboot.redroid_net_dns1=10.0.2.3 androidboot.use_redroid_stream=1` |
| Dịch ARM | `ro.dalvik.vm.native.bridge=libnativeloader_rt.so`, `ro.enable.native.bridge.exec=1`; `/system/bin/ndk_translation_program_runner_binfmt_misc_arm64` (67.241 bytes), `/system/lib64/libnativeloader_rt.so` (3.43 MB, 2026-12-20); ABI khai báo `arm64-v8a,x86_64,x86,armeabi-v7a,armeabi` (32-bit: `x86,armeabi-v7a,armeabi`; 64-bit: `x86_64,arm64-v8a`) |
| Màn hình | `Physical size: 1080x2400`, density `420` |
| CPU/mem | `/proc/cpuinfo` 8 processor (giả theo `cpu.json` preset lab-c, Qualcomm SM7225; không có `model name`), `MemTotal: 7995392 kB` |
| User/app | 1 user (owner); app user: `com.ss.android.ugc.trill` (TikTok 48.3.3), `com.android.chrome`, `com.google.ar.core` |
| Mạng trong guest | `lo 127.0.0.1`, `rmnet_data1 10.0.2.15/24`, `wlan0 192.168.1.2/24`, `rmnet_data0 172.19.0.1/30`; route tương ứng; `http_proxy=null` |
| Kernel modules | `hid_generic, usbhid, hid, xhci_pci, xhci_hcd, usbcore, usb_common, mac80211_hwsim, mac80211, cfg80211, cmac, ccm, libarc4, rfkill…` |
| Foreground | `com.android.settings/.SubSettings` (lúc quan sát) |

### 6.5 Danh tính thiết bị, danh bạ, modem, SIM, GPS, Wi-Fi

- Preset danh tính: `workspace\.local\vmm\identity\lab-{d..z}.json` + `lab-*-radio/`; `adv\identity\lab-{d..z}.json` + `lab-*-radio/`; `workspace\.local\vmm\identity\` kèm preset `lab-c` (dùng cho máy đang chạy; `pack.json.preset=lab-c`, `presets lab-c…lab-z`).
- Cấu hình tĩnh:
  - `workspace\android\fingerprint\config\build-identities.json` (24 KB; runtime gốc `release 12`, `sdk_int 31`, `hardware redroid`, `type userdebug`, `tags test-keys`; các identity `lab-a…`),
  - `cpu.json` (47,8 KB; note: `/proc/cpuinfo` ARM hiển thị theo preset, feature giới hạn theo ARM translation layer; lab-c = `Qualcomm Technologies, Inc SM7225`),
  - `gnss.json` (24,9 KB; toạ độ thành phố lớn theo quốc gia SIM; lab-c JP Tokyo…),
  - `telephony.json` (6,9 KB; baseband, ril-impl, modem vendor/model),
  - `wifi.json` (5,4 KB; băng tần/chuẩn Wi-Fi theo preset).
  - Python tools: `fingerprint\tools\{device_identity,font_identity,gnss_config,radio_libs}.pyc`; `runtime\tools\{libm_noise_patch,wifi_net}.pyc`; `runtime\net\modem_sim.pyc`; `runtime\config\carriers.json`.
- File per-phone (`phones\0a5f6a8b-8d01-45a0-83e5-e679473bb096\`):
  - `device.json`: `{version:1, source:"seed", serial:"4FZRMKMR49IY", mac:"a6:e8:d2:7e:b0:f4"}`
  - `profile.json`: `reset:"", country:"JP", locale:"ja-JP", timezone:"Asia/Tokyo", carrier:"NTT DOCOMO", sim_country:"JP", real_sim:false, msisdn:"+817097346620", serial, mac, exit_ip:"1.75.230.175", geo:{status success, country Japan, countryCode JP, region 13, regionName Tokyo, city Ōmori…, zip, lat 35.5667, lon 139.733, timezone Asia/Tokyo, isp "NTT Docomo, inc.", as "AS9605 NTT DOCOMO, INC.", query "1.75.230.175"}, modem path, identity_cpio path`
  - `modem.json`: `imei, imsi, iccid, mcc:"440", mnc:"10", operator_name:"NTT DOCOMO", spn:"NTT DOCOMO", tac:"0754", cell_id:"A5C3618", msisdn, baseband:"A526BXXS8GXE1", modem_vendor:"SAMSUNG", modem_model:"SM-A526B", serial` (giá trị là dữ liệu sinh tự động của preset)
  - `sim_card.json`: `made_up.JP = {imsi, iccid, mcc, mnc, operator_name, spn, msisdn}`
  - `wifi.json`: `sta_mac, ssid, ap_mac, channel:1, gateway:"192.168.1.1", address:"192.168.1.2", prefix:24, psk, band:2`
  - `modem.log`: AT session: `AT+CFUN?`, `AT+CPIN? → +CPIN: READY`, `AT+CICCID → iccid`, `AT+CGSN → imei`, `AT+COPS? → +COPS: 0,0,"NTT DOCOMO"…`.
- Modem simulator: Python 3.11 nhúng (`workspace\.local\vmm\python\{python.exe,python311.dll,python311.zip,_sqlite3.pyd,_ssl.pyd,…}`), script `modem_sim.pyc --port 30000 --identity modem.json --log modem.log --ril cuttlefish`; nhận kết nối từ QEMU chardev `mdm` (client `127.0.0.1:30000`).
- Wi-Fi ảo: kernel `mac80211_hwsim` + `wifi.json`; guest thấy `wlan0 192.168.1.2/24`.
- GPS: `gnss.json` + `profile.err`: `per-phone identity: gnss proxy 35.567,139.733, libm, fonts, data identity`.
- `network.log`: ghi chú tiếng Việt: theo dõi mạng máy đi qua mạng PC; fake Wi-Fi trong máy bật lại sau khi mở máy.
- `proxy.log`: `inbound/shadowsocks[mux]` (sing-box logging) + lỗi stream.

### 6.6 Hiển thị / điều khiển / phụ trợ

- Mesa đi kèm `.local\vmm\mesa\`: `libgallium_wgl.dll` 60.3 MB, `d3d12.dll`, `dxil.dll`, `opengl32.dll` (OpenGL qua D3D12).
- Video: `ph.vdec` ↔ `phone-decoder.exe` (FFmpeg `avcodec-62.dll` 88.8 MB, `avutil-60.dll`, `swresample-6.dll`); log `vdec.err`: `vdec_win: frame ring …\ring.img`, `vdec_win: D3D11VA device ready`, `vdec_win: connected to port 24000`.
- `ring.img` (per-phone) là shared frame ring; `phone-frame.exe` nhận cửa sổ, `--loading` args, icon `phone-icon.png`.
- `phone-host` log `scrcpy.log`: `opening phone window`, `live finger: true`; thư mục `ProfManag\phone-host\viewers\<id>\phone-icon.png`.
- ADB poll (PID 13716): shell script bash một dòng gồm `dumpsys window displays` (`mRotation`), `dumpsys activity activities` (`topResumedActivity`), `logcat -b events -s configuration_changed:I wm_set_resumed_activity:I`, `cmd game list-modes` để phát hiện game/rotation.
- Auxiliary `.local\wsl\scrcpy-win64-v5.0\`: `adb.exe` (7.89 MB), `AdbWinApi.dll`, `AdbWinUsbApi.dll`, `scrcpy.exe` (0.73 MB), `scrcpy-server` (0.7 MB), `avcodec-63.dll`, `avformat-63.dll`, `avutil-61.dll`, `SDL3.dll` (5.14 MB), `libusb-1.0.dll`, `swresample-7.dll`.
- `phone-proxy.exe` (`Go 1.26.8`, 78.15 MB, `github.com/sagernet/sing-box`, `sagernet/ws`, `gvisor`, `quic-go`, `shadowsocks`, `v2ray`, `libdns`, `cobra`, `chi`…): listen `127.0.0.1:28000` & `:38000`; log `inbound/shadowsocks[mux]`; kết nối ngoài từng quan sát `1.1.1.1:443` (chập chờn/đóng).

### 6.7 Pack, đĩa, overlay, cloak

- `F:\qtv hud\android-vip\installed.json`: `version 2.4.1`, `channel vip`, `workspace F:\qtv hud\android-vip\workspace`, `parts` (sha256): `host.tar.zst` 13,99 MB, `vm-engine` 180,27 MB, `vm-rootfs` 603,18 MB, `vm-overlays` 184,72 MB, `vm-boot` 36,53 MB, `vm-boot-old` 17,43 MB, `vm-models` 12,1 MB, `vm-update` 31,6 MB, `vm-base-a12` 725,63 MB, `vm-base-a15` 861,29 MB, `app-chrome` 128,71 MB, `app-tiktok` 438,47 MB, `app-shopee` 104,98 MB, `app-zalo` 66,76 MB, `app-telegram` 34,04 MB, `app-facebook-lite` 3,38 MB, `app-instagram-lite` 3,73 MB, `translator-houdini` 54,83 MB, `translator-ndk` 0,75 MB.
- `workspace\pack.json` (`created_at 2026-12-20T09:35:38+00:00`): `schema_version 2`, `platform "android14-vm"`, `version 2.4.1`, `channel vip`, `files` (sha256+size như trên), `vm: {encrypted:true, key_generation:2, layout:"overlay", kernel:"bzImage-mask8", overlay:"overlay-ndk-cloak.img", overlay_digitalis:"overlay-digitalis-cloak.img", overlay_houdini:"overlay-houdini-cloak.img", patched_overlay:"overlay-adv.img", preset:"lab-c", presets:[lab-c..lab-z], platforms:[android14,android15,android12]}`; `pack.json.sig`.
- `.local\vmm\`: `CHANNEL` (`vip`), `models.phz` 9,49 MB, `pack-files.json`, `a12/`, `a15/`, `adv/`, `bin/`, `identity/`, `identity-src/`, `mesa/`, `modem/`, `phones/`, `python/`, `qemu10/`, `s1/`, `vdec-win/`.
- `.local\vmm\s1\`: `bzImage-mask8` 16,62 MB; `data-template.img` 4096 MB; `rootfs.img` 1908,15 MB; `initramfs-layer.cpio.gz`; `overlay-digitalis-cloak.img`; `image-key.json`.
- `.local\vmm\adv\s1\`: `bzImage-adv` 16,63 MB; `initramfs-adv.cpio.gz` 18,2 MB; `overlay-digitalis-adv.img` 923,66 MB; `overlay-qtv-adv.img` 923,59 MB.
- `.local\vmm\bin\`: `phone-frame.exe` 0,73 MB; `phone-proxy.exe` 78,15 MB; `phone.ico`.
- `.local\vmm\qemu10\`: `phone-vm.exe` 23,82 MB; `libaom.dll`, `libcairo-2.dll`, `libcapstone.dll`, `libcrypto-3-x64.dll`, `libcurl-4.dll`, `libdav1d-7.dll`, `libepoxy-0.dll`, `libglib`, `libgstreamer`, `libgtk-3-0.dll`, `libjxl`, `libnspr4.dll`, `libpixman`, `librav1e`, `libslirp-0.dll`, `libspice-server-1.dll`, `libssh`, `libSvtAv1Enc`, `libusb-1.0.dll`, `libvirglrenderer-1.dll`, `libzstd.dll`, `SDL2.dll`, `SDL2core.dll`, `zlib1.dll`, `VERSION`=`10.2.0`, `README.rst`.
- `workspace\android\runtime\vmm\host` + các `.pyc` như mục trên.
- `C:\Users\Admin\AppData\Local\ProfManag\phone-host\`: `<id>.auth.json` (keys `public_key` 64 ký tự, `server`, `token`), `<id>.scrcpy.log`, `viewers\<id>\phone-icon.png`, `sizes.json`.

### 6.8 Trạng thái/Local API/cloud lúc chạy

- `profmanag-desktop.exe` PID 172 (khởi động 23/12/2026 13:06:25), `profmanag-phone-host.exe` PID 12324 (13:32:54), `phone-vm.exe` PID 19984 (13:33:24); `host.log` boot hoàn tất 13:33:49.
- Desktop mở HTTPS tới `104.21.84.118:443` (Cloudflare, `api.qtvhub.net`); phone-host mở tới `172.67.191.149:443` (cùng dải Cloudflare).
- `http://127.0.0.1:51789/v1/status` không token → HTTP 401 (có `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`).
- `adb devices -l`: `127.0.0.1:6200` (VM QTV Hub) nằm cạnh `emulator-5554` (AVD Android Studio `JP_Dev_Android15`, riêng) và 16 thiết bị Samsung/OPPO thật (riêng, không thuộc tiến trình QTV Hub).

---

## 7. Giới hạn phân tích

- Không decompile native (thiếu engine: Ghidra/IDA/Hopper/Kuna); kết luận native dựa trên PE header, import/export, resource, load-config, danh sách chuỗi UTF-8/UTF-16 và chuỗi trong `.rdata`/`.pdata`; logic hàm cụ thể (ví dụ thuật toán mã hoá/cookie, cấu trúc chính xác của `cloak`/`overlay`) chưa được xác minh bằng pseudocode.
- Frontend chỉ trích xuất được 2 bundle chính (`index.js`, `main.js`); CSS/asset khác chỉ liệt kê tên; không có sourcemap.
- Runtime chỉ quan sát read-only (process, TCP, ADB prop, file config/log); chưa chạy thực nghiệm thay đổi input/network hay bắt gói tin.
- Một số chuỗi SQL/schema chỉ là suy ra từ câu lệnh SQL nhúng, chưa đối chiếu toàn bộ schema thực tế của `manager.sqlite3`.
- Giá trị IMEI/IMSI/ICCID/MSISDN/PSK trong tài liệu là dữ liệu sinh tự động của preset `lab-c`, không phải dữ liệu người dùng thật.
