# Đánh giá độ tiệm cận `android-hub` so với QTV Hub

Thời điểm: 23/12/2026 (sau commit `8b3f0bf`, branch `main`, remote `github.com/namddp/androidhub`).
Đối tượng: dự án `F:\MMO\android-hub` (Tauri 2 + Rust + React 19 + Vite + Tailwind v4 + Go phone-host).
Tham chiếu: `docs/QTV-HUB-REVERSE-ENGINEERING.md` (QTV Hub v0.4.11 + Android pack 2.4.1).

---

## 1. Trạng thái đang chạy (kiểm chứng trực tiếp)

| Hạng mục | Quan sát |
|---|---|
| App | `AndroidHub.exe` PID 28016 (build 21:53:09), version 0.4.11, Local API listen `127.0.0.1:51790` |
| Máy ảo đang chạy | `emulator.exe -avd ah_4cc8262e -no-snapshot-load -gpu host -no-window` → `qemu-system-x86_64-headless` (4,59 GB RAM) |
| Hiển thị | `F:\AndroidHubData\bin\scrcpy.exe -s emulator-5554 --window-title "POCO-F6-1 [poco-f6]"` PID 23260 |
| DB `%LOCALAPPDATA%\AndroidHub\androidhub.sqlite3` | `user_version=13`; 3 phones (`POCO-F6-1` avd running, 2 × `POCO-F6-2` qemu-redroid stopped), 0 profiles, 0 proxies, 0 phone_apps, 0 backups, 0 logs |
| Tools runtime | `F:\AndroidHubData\bin`: `adb.exe`, `scrcpy.exe`, `scrcpy-server`, `sing-box.exe` 70,44 MB, `resetprop` 0,39 MB; `F:\AndroidHubData\vm-pack\qemu` **rỗng** |
| Kiểm thử | `cargo test -p androidhub-core --release` → 1 test pass (`test_db_and_crud_lifecycle`) |
| Props máy ảo (`emulator-5554`) | model `24069PC21G`, manufacturer `Xiaomi`, brand `POCO`, fingerprint `POCO/peridot_global/peridot:14/UKQ1.240116.001/V816.0.12.0.UNPMIXM:user/release-keys`, `ro.hardware=qcom`, `ro.serialno=AH7788991122`, `device_name=POCO F6`, `persist.sys.locale=ja-JP`, `persist.sys.timezone=Asia/Tokyo`, `1220x2712`; OS thật là Android 15 / SDK 35 (AVD android-35 google_apis x86_64) |

---

## 2. Đã hoạt động thật (đối chiếu code + runtime)

| Khối | Nội dung đã có |
|---|---|
| Shell / UI | Tauri 2 (`org.androidhub.app`, CSP riêng), React 19, 8 tab: Điện thoại, Đồng bộ & Xếp lưới, Kho APK, Hồ sơ trình duyệt, Proxy, Local API & MCP, Tài liệu API, Cài đặt; `App.jsx` 39,5 KB + `PhoneTable`, `PhoneModal` (6 tab: Chung/Phần cứng/SIM/GPS/Proxy/APK), `RemoteDrawer`, `SyncPanel`, `ApkCatalog`; dùng 38 lệnh IPC |
| Rust core (`androidhub-core`) | 44 lệnh Tauri; SQLite schema v13 (`settings, proxy_secrets, profiles, phones, phone_apps, proxies, backups, logs`) WAL; token `ah_…`; Windows Credential Manager `org.androidhub.proxy/<id>`; backup profile ZIP (bỏ Cache) |
| Local API (`:51790`) | Axum: `/v1/status`, `/v1/adb/devices`, `/v1/profiles` (+start/stop), `/v1/operations/{id}`, `/v1/proxies`, `/v1/phone-presets`, `/v1/phones` (+start/stop), `/v1/phones/{id}/screenshot`, `/v1/phones/{id}/adb/{tap,swipe,text,key,open-url}`, `/v1/phones/{id}/gps`, `/v1/sync/arrange`, `/v1/phone-apps`, `/v1/vm/status`; kiểm Host loopback + token Bearer/`x-api-key` (timing-safe), header `no-store`/`nosniff` |
| Điện thoại (AVD) | Tạo AVD riêng `ah_<8hex>` từ `system-images\android-35\google_apis\x86_64` (preset 1220×2712/480 dpi/4 GB/4 core); 3 preset `poco-f6`, `lab-c` (SM-A526B), `lab-d` (SM-S918B); boot provisioner chờ `sys.boot_completed`, `adb root`, push `resetprop`, chạy `apply_identity.sh` đổi ~9 partition product + 9 fingerprint + board/soc/baseband/serial/locale/tz/device_name, restart zygote; sau boot đặt lại GPS (`emu geo fix`), timezone, pin (`dumpsys battery`), animation 0.5, `http_proxy`, mở scrcpy; ghi `numeric_operator.xml` cho modem simulator của AVD |
| ADB / điều khiển | `adb devices`, screenshot base64, tap/swipe/text/key/open-url, install APK, `adb root`, `emu kill`, `emu avd name`, `emu geo fix`, info thiết bị; batch action nhiều máy; Win32 `EnumWindows` + `SetWindowPos` xếp cửa sổ scrcpy/emulator + gửi thao tác (key/text/open-url/tap) nhiều máy |
| Kho APK | Copy APK vào data dir, lưu DB, xoá, cài hàng loạt qua ADB |
| Proxy | CRUD (http/socks5), password → Credential Manager + `proxy_secrets`; check = TCP connect 4s, nếu HTTP thì `GET http://ip-api.com/json` qua proxy lấy exit IP/country/timezone/lat/lon; sinh config sing-box (mixed inbound → socks/http outbound + direct), chạy `sing-box.exe run -c` theo phone, port `28100+`, gán `-http-proxy` cho emulator hoặc `global http_proxy` sau boot |
| Browser profile | Tìm Chrome/Edge, chạy `--user-data-dir=<data>\profiles\<id> --proxy-server=…`, stop bằng taskkill, backup ZIP |
| Khác | `modem_sim.py` (51 dòng, trả lời AT+CFUN?/CPIN?/CICCID/CGSN/COPS? trên `:30000`), `phone-host` Go (57 dòng, stub stdin tap/text) |

---

## 3. Còn stub / chưa có so với QTV Hub

| Hạng mục QTV Hub | Trạng thái trong `android-hub` |
|---|---|
| QEMU + Redroid runtime | Chỉ `qemu_runner.rs`: dò `qemu-system-x86_64.exe/qemu-img.exe` (không có), tạo `qcow2` overlay, dựng args (`-M q35 -accel whpx -kernel bzImage -initrd initrd.img -drive rootfs/data.qcow2 … -chardev mdm …`). Thiếu binary QEMU, `bzImage`, `initrd.img`, `rootfs.img`, `data-template.img` (`vm-pack\qemu` rỗng) → 2 phone `qemu-redroid` start báo lỗi; port ADB/modem hardcode `6300/30100`; app không tự spawn `modem_sim.py` |
| Kernel/overlay/cloak | Không có kernel `ph.*`, `virtio-gpu-gl` + `ph.vdec` ring + D3D11VA decoder, `virtio-serial` touch/clip/cam/mic, LUKS overlay, `cloak`/`arm-hide`/`digitalis`, NDK translation/Houdini, Redroid GSI |
| Danh tính/SIM/GPS/Wi-Fi | AVD dùng `resetprop` (Magisk) — đổi model/brand/fingerprint/serial/locale/tz OK, nhưng SIM/operator chưa ăn: script đặt `gsm.operator.alpha=NTT DOCOMO`, `numeric=44010`, máy vẫn báo `T-Mobile`; phone đang chạy có `sim_json={}`; không có `mac80211_hwsim`/fake Wi-Fi, GPS chỉ `emu geo fix`, không có fake SIM/IMEI ở mức modem, không apply identity cho máy đang chạy |
| Dấu vết VM | Vẫn lộ `ro.boot.qemu.avd_name=ah_4cc8262e`, `ro.hardware.egl=emulation`, `gralloc/vulkan=ranchu`, OS 15 lệch fingerprint Android 14 |
| Browser/CDP | Không có `--remote-debugging-port`, CDP/Playwright, fingerprint/canvas/WebGL, cookie pipe/copy/migration, extension/font, ẩn cửa sổ |
| Local API/MCP/AI | 21 endpoint (QTV ~50+); thiếu kiểm Origin (`forbidden_origin`); `mcp.rs` chỉ tạo JSON config, không có MCP server/route `/mcp`; không có `/v1/messages`, AI Assistant, automation job, `/v1/proxies/check` |
| Proxy nâng cao | Chưa có proxy xoay (rotation), check SOCKS5 thật, xác thực user/pass khi check, follow-network chỉ map 3 quốc gia (JP/VN/US) |
| Log/Cloud/Updater | Bảng `logs` có schema nhưng 0 code ghi log; không cloud sync/account, không updater/minisign, không installer/ký số, chỉ bản portable |
| Go phone-host | Stub 57 dòng, không được Rust core gọi (Rust tự spawn emulator/scrcpy) |

---

## 4. Độ tiệm cận QTV Hub (ước lượng)

| Khối | Điểm | Ghi chú |
|---|---|---|
| Shell/UI (Tauri 2 + React 19, layout, tab, modal 6 tab) | ~60% | Kiến trúc & bố cục giống; thiếu polish/i18n đầy đủ, chưa có tab AI/automation/cloud |
| Core DB + bảo mật nền | ~70% | Schema gần QTV (v13), WAL, token timing-safe, Credential Manager; thiếu Origin guard, ghi log |
| Quản lý điện thoại AVD + resetprop identity | ~60% | Chạy thật, đổi model/brand/fingerprint/serial; SIM/operator chưa hoạt động, OS lệch fingerprint |
| QEMU/Redroid VM runtime + kernel + cloak | ~10% | Chỉ có bộ sinh args + overlay qcow2; thiếu toàn bộ binary/image/hạ tầng |
| Browser profile | ~20% | Chỉ mở Chrome/Edge + user-data-dir + proxy + ZIP backup |
| Proxy + sing-box | ~45% | CRUD + check TCP/ip-api + config/mở sing-box; chưa rotation, chưa verify sing-box runtime |
| Local API / MCP / AI / Automation | ~25% | 21 endpoint, chưa có MCP server thật, AI, automation |
| Cloud / Updater / Đóng gói / Backup | ~10% | Có exe portable + ZIP backup; thiếu cloud, updater, installer, ký số |
| **Tổng thể (có trọng số)** | **~35–40%** | Mạnh ở UI + AVD farm + identity Magisk; lõi VM/QEMU/Redroid và API/AI còn trống |

---

## 5. Khoảng cách ưu tiên

1. **QEMU/Redroid pack**: đưa `qemu-system-x86_64.exe`, `qemu-img.exe`, `bzImage`, `initrd.img`, `rootfs.img`, `data-template.img` vào `F:\AndroidHubData\vm-pack\qemu`; cho app tự chạy `modem_sim.py` + cấp port động; kiểm tra boot + ADB + hiển thị (scrcpy hoặc pipeline `virtio-gpu/vdec`).
2. **Lớp danh tính/SIM**: đồng bộ `sim_json` cho mọi phone, xử lý modem simulator/Telephony để `gsm.operator.alpha/numeric` đúng, đồng bộ fingerprint với OS thật (Android 14/15), bổ sung Wi-Fi/GPS.
3. **Local API**: thêm kiểm Origin, endpoint browser/CDP automation, `/v1/proxies/check`, `/v1/phones/{id}/adb/*` đầy đủ; dựng MCP server thật dùng token; bổ sung AI/automation.
4. **Proxy**: tự chạy sing-box theo phone, xác minh traffic qua tunnel, thêm proxy xoay/check SOCKS5 có auth.
5. **Browser profile**: CDP/Playwright, cookie copy/migration, fingerprint, extension/font.
6. **Vận hành/chất lượng**: ghi log thật, test API/UI, cloud sync, updater ký số, installer.

---

## 6. File/bằng chứng đã đối chiếu

- `F:\MMO\android-hub\Cargo.toml`, `crates\androidhub-core\src\*.rs`, `apps\desktop\src-tauri\src\main.rs`, `apps\desktop\src\*.jsx`, `phone-host\cmd\androidhub-phone-host\main.go`, `runtime\net\modem_sim.py`
- Git: `8b3f0bf`, `ede18fd`, `d3ae6d2`, `646b986`, `e32569f`, `9ee10b7`
- Runtime: process list (`AndroidHub.exe`, `emulator.exe`, `qemu-system-x86_64-headless.exe`, `scrcpy.exe`), `adb -s emulator-5554 shell getprop …`, DB `C:\Users\Admin\AppData\Local\AndroidHub\androidhub.sqlite3`
- Tài liệu QTV Hub tham chiếu: `F:\MMO\android-hub\docs\QTV-HUB-REVERSE-ENGINEERING.md`
