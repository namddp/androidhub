# Đối chiếu sâu `android-hub` vs QTV Hub — 23/12/2026 (snapshot 22:23–22:28)

Đối tượng: `F:\MMO\android-hub` (Tauri 2 + Rust + React 19 + Vite + Tailwind v4 + Go phone-host).
Tham chiếu: `docs/QTV-HUB-REVERSE-ENGINEERING.md` (QTV Hub v0.4.11 + Android pack 2.4.1).

Lưu ý: repo đang được sửa liên tục. Trong khoảng đánh giá có thêm commit `7c968de` (22:01:45) và 2.798 dòng chưa commit (14 file sửa, 22:10–22:21); `release/AndroidHub.exe` build lại 22:22:41 (13,74 MB); app khởi động lại PID 32224 lúc 22:22:43. Số liệu dưới đây đo tại snapshot trên.

---

## 1. Những gì vừa được bổ sung thật (đo được)

| Hạng mục | Bằng chứng |
|---|---|
| Local API mở rộng | `api.rs` từ ~21 lên ~37 route: `/mcp`, `/v1/logs`, `/v1/messages`, `/v1/profiles/{id}/{automation,backup,copy-cookies}`, `/v1/proxies/check`, `/v1/phones/{id}/{new-identity,apply-identity,region/follow-network,proxy-rotation,proxy-rotation/select}`, `/v1/vm/{status,luks,luks/create}` |
| Guard Origin | `api::is_allowed_origin` + `auth_guard`: gọi `/v1/status` với `Origin: https://evil.example` → 403 `forbidden_origin` (test thật) |
| MCP JSON-RPC thật | `POST /mcp` trả đúng `initialize`, `tools/list` (19 tool), `tools/call list_phones` → 200 kèm dữ liệu thật; tool lạ → `isError:true`; `GET /mcp` (SSE) → 405 |
| Log | Bảng `logs` được ghi thật (`db::log_event`), 10 dòng; `/v1/logs?limit=3` trả dữ liệu |
| LUKS overlay | `F:\AndroidHubData\vm-pack\overlay-ah-mask.img` 66 MB; `/v1/vm/luks` → `format:luks, encrypted:true, cipher:aes-256-xts, hash:sha256, virtual_size:64 MiB`; khoá trong Credential Manager `org.androidhub.luks/overlay` |
| QEMU pack | `F:\AndroidHubData\vm-pack\qemu` có **QEMU 9.0.93** (`v9.1.0-rc3-12062-gcd32a8459d`, build MSYS2 22/08/2024) — chưa phải QEMU 10.2 có `ph.*` của QTV |
| Kernel kit | `runtime/kernel/`: patch Linux 6.6 LTS (uptime offset + mask cpuinfo ARMv8), config fragment (binderfs, ashmem, virtio-gpu, mac80211_hwsim, dm-crypt, overlayfs), `build_vm_pack.sh` |
| AVD identity | Provisioner mới: `apply_identity_live`, `apply_sim.sh`, bind-mount giả `/proc/uptime` + `/proc/cpuinfo` ARMv8, ticker uptime 10–30 ngày, restart zygote, patch XML modem_simulator |
| ARM translation | Runtime xác nhận: `ro.dalvik.vm.native.bridge=libndk_translation.so`, `ro.enable.native.bridge.exec=1`, `/system/lib64/libndk_translation*.so` tồn tại |
| Profiles CDP | `start_profile_process` mở `--remote-debugging-port` động từ 9222, `--remote-allow-origins=*`, `--headless=new` khi `window_hidden`; `get_profile_automation` gọi `/json/version` lấy `webSocketDebuggerUrl`; log có “Started profile 'CDP-Verify-Temp' on CDP :9222” |
| Proxy check | `proxies.rs` có SOCKS5 handshake RFC 1928/1929 (greeting/auth/CONNECT domain `ip-api.com:80`) + HTTP proxy có `Proxy-Authorization` + xử lý 407; `check_proxy_adhoc` |
| Proxy xoay | `rotate_phone_proxy` + cột `proxy_rotation`, API get/set/select |
| Unit test | `cargo test -p androidhub-core --release` → 4 test pass (CRUD, SIM XML/BCD, MCP+Origin guard, QEMU LUKS args) |
| DB hiện tại | 3 phones (1 running `POCO-F6-1` avd, 2 `POCO-F6-2` qemu-redroid stopped), logs=10, profiles=0, proxies=0, apps=0 |

---

## 2. Runtime AVD đang chạy — đo trực tiếp `emulator-5554`

```
model=24069PC21G  brand=POCO  manufacturer=Xiaomi
fingerprint=POCO/peridot_global/peridot:15/AQ3A.240912.001/OS2.0.102.0.VNPMIXM:user/release-keys
Android 15 / SDK 35 / patch 2025-04-01 / first_api_level 35
native.bridge=libndk_translation.so  enable=1
gsm.operator.alpha=NTT DOCOMO  gsm.operator.numeric=44010
gsm.sim.operator.alpha=(rỗng)  gsm.sim.operator.numeric=(rỗng)
ro.boot.qemu=1  ro.kernel.qemu=1  ro.boot.qemu.avd_name=(đã xoá được)
ro.hardware.egl=emulation  ro.hardware.gralloc=ranchu  ro.hardware.vulkan=ranchu
/proc/uptime = 1569222.42 6276888.68  (~18,16 ngày — khớp uptime_days=18)
/proc/cpuinfo = ARMv8 giả: implementer 0x41, part 0xd80, 8 core,
Features dài (i8mm bf16 sha3 sm3 sm4 ...)
```

---

## 3. Nhận xét kỹ thuật theo từng khối

### A. Lớp danh tính AVD (~70–75% so QTV)

1. **SIM operator mới nửa vời**: `gsm.operator.alpha/numeric` đúng `NTT DOCOMO/44010`, nhưng `gsm.sim.operator.alpha/numeric` rỗng. QTV set cả `gsm.sim.operator.*`.
2. **Vẫn lộ dấu vết emulator**: `ro.boot.qemu=1`, `ro.kernel.qemu=1`, `ro.hardware.egl=emulation`, `ro.hardware.gralloc=ranchu`, `ro.hardware.vulkan=ranchu`. QTV dùng `cloak/arm-hide` + virtio-gpu nên không để lại chuỗi ranchu/emulation. `ro.boot.qemu.avd_name` đã xoá được bằng `resetprop --delete`.
3. **Bug map platform** (`phones.rs::create_isolated_avd`): chỉ `"android-37.0"` đi nhánh Play Store, mọi giá trị khác rơi vào `system-images\android-35\google_apis\x86_64`. DB `POCO-F6-1` ghi `platform='android14'` nhưng thực tế boot Android 15/SDK 35 (fingerprint cũng 15). UI cho chọn Android 14/15/16 nhưng không tác dụng tương ứng.
4. **Nhánh Play Store image sẽ chết im lặng**: image `google_apis_playstore` là user build, `adb root` bị từ chối; `apply_identity_with_resetprop` bỏ qua kết quả `adb root`, và `apply_identity_live` luôn trả `Ok(serial)` dù `restarted=false` (phone_runtime.rs). API báo success nhưng không spoof được.
5. **Fake `/proc` bằng bind-mount + ticker** (phone_runtime.rs): `mount -o bind /data/local/tmp/fake_uptime /proc/uptime`, shell `while true; sleep 10` ghi đè, file `fake_uptime` chứa `u.42 (u*4).68`.
   - Chỉ lừa được thứ đọc `/proc/uptime`; `SystemClock.elapsedRealtime()`/`CLOCK_BOOTTIME`, `Settings.Global.BOOT_COUNT`, `/proc/stat btime` vẫn thật.
   - Cần root/Magisk; mất sau reboot (phụ thuộc provisioner chạy lại); để lại tiến trình ticker và file rác `/data/local/tmp`.
   - QTV không dùng bind-mount mà xử lý ở tầng dưới (kernel/custom image).
6. **Fake `/proc/cpuinfo` quá giàu feature**: in list ARMv8.5 gồm `i8mm`, `bf16`, `sha3`, `sm3`, `sm4`… Trong khi `config/cpu.json` của QTV ghi rõ features phải giới hạn theo năng lực ARM translation layer. Hardcode rộng hơn NDK translation → app dùng HWCAPS/i8mm có thể crash (SIGILL).
7. **Không thể che bản chất AVD**: vẫn là emulator goldfish/ranchu của Android Studio (kernel emulator, `/sys` goldfish, properties qemu, dịch vụ emulator). QTV là Redroid boot bằng QEMU kernel riêng + virtio-gpu.

### B. Lõi QEMU + Redroid + Kernel + Cloak (~15–20%)

1. **Chưa boot được**: `/v1/vm/status` thực đo: `qemu_ready=true`, `luks_overlay_ready=true`, nhưng `kernel_ready=false`, `initrd_ready=false`, `rootfs_ready=false`, `iso_ready=false`. `vm-pack` chỉ có `qemu/` + `overlay-ah-mask.img` 64 MB.
2. **Kernel kit chưa build được end-to-end**:
   - `build_vm_pack.sh` chỉ tạo `bzImage`, `rootfs.img`, `overlay-ah-mask.img`; không tạo `initrd.img` và `data-template.img` mà `inspect_vm_environment`/`start_phone_process_with_proxy` bắt buộc cần.
   - `patch -p1 --forward < … || true` nuốt lỗi patch; patch là diff viết tay (`index 1111111..2222222`), context không chắc khớp Linux 6.6.63 → nếu fail, kernel build ra không có `androidhub.boot_offset_sec`/`mask_x86` mà script vẫn báo Done.
   - Kernel là Linux 6.6 LTS vanilla + 2 patch nhỏ (text `/proc/uptime`, `show_cpuinfo`) so với kernel QTV `6.18.33.2-microsoft-standard-WSL2+ #45` với nhiều điểm vào `ph.*` đã chạy ổn định.
   - Patch uptime chỉ cộng text `/proc/uptime`, không tác động `CLOCK_BOOTTIME`/Java `elapsedRealtime()`; `idle.tv_sec += offset * num_online_cpus()` lệch khi CPU không cùng idle.
3. **QEMU 9.0.93 upstream ≠ QTV 10.2.0 fork**: thiếu `ph.vdec` (ring video + `phone-decoder.exe` FFmpeg/D3D11VA + `ring.img`), `ph.touch`, `ph.clip`, `ph.cam`, `ph.mic`, `ph.modem` tới Python modem simulator; chỉ có SDL display + 1 serial `ah.modem`. Thiếu giả ổ `SAMSUNG UFS-KLUFG8RHDB` qua virtio-scsi, SMBIOS chỉ type1.
4. **Cmdline QEMU thiếu tham số Redroid**: chỉ `androidboot.hardware=qcom`, `redroid_width/height`; thiếu `androidboot.hardware=redroid`, `redroid_gpu_mode=host`, density/dpi, `redroid_fps`, `redroid_net_ndns`, `veritymode`, `vbmeta`, `use_redroid_omx`; thiếu Mesa D3D12 và initrd riêng.
5. **LUKS overlay mới là “vỏ”**: `overlay-ah-mask.img` 64 MiB rỗng, không phải overlay hệ thống Redroid ~923 MB (`overlay-qtv-adv.img`/`overlay-digitalis-adv.img`). Gắn read-only như đĩa phụ; chưa có cơ chế mount/merge với rootfs, chưa có overlay ndk/houdini/cloak.
6. **Rủi ro race named pipe**: `spawn_luks_secret_pipe` tạo pipe server, thread `ConnectNamedPipe → WriteFile → Flush → DisconnectNamedPipe → CloseHandle` ngay; QEMU mở pipe muộn hơn thời điểm disconnect sẽ fail (chưa test được vì chưa boot QEMU).
7. **`kernel_kit_ready=true` gây hiểu nhầm**: chỉ kiểm tra tồn tại `runtime/kernel/build_vm_pack.sh`; UI hiển thị “Open-Source Kernel + Mask Kit” xanh, và `App.jsx` ghi “QEMU-AVD WHPX … sẵn sàng chạy ngay 100%” trong khi boot QEMU fail vì thiếu ảnh.

### C. Local API / MCP / AI / Concurrency

1. **Đã sửa**: có `forbidden_origin`; `/mcp` POST JSON-RPC 2.0 chạy thật (19 tool); token constant-time; `no-store`/`nosniff`; logs.
2. **Chưa đủ chuẩn MCP**: chỉ POST JSON rời (không `Mcp-Session-Id`, không SSE/streamable HTTP — `GET /mcp` 405, không `resources`/`prompts`/`notifications`), `protocolVersion` trả cố định `2024-11-05` dù client gửi `2025-06-18`.
3. **AI là hình thức**: `POST /v1/messages` chỉ trả chuỗi mẫu cứng “AndroidHub Local Assistant đang hoạt động (…)”; không gọi provider/model/key nào. QTV có AI Assistant thật + `ai_run`/`ai_cli_run` + kết nối CLI AI.
4. **Chặn luồng async**: handler axum (`call_tool`, `start_phone_api`, `find_phone_serial`, `apply_identity_api`, `check_proxy_api`) gọi code blocking (spawn `adb` không timeout, `TcpStream::connect_timeout`, DNS, `std::thread::sleep(12s)` trong `apply_identity_live`) trên Tokio worker → một lệnh ADB treo sẽ treo cả Local API/MCP. `adb.rs` không đặt timeout cho bất kỳ lệnh nào.
5. **Tauri command sync chạy main thread**: `phone_apply_identity` (~19s sleep), `proxy_check` (tới 4s+), `adb_install_apk`, `phone_app_install_many`, `sync_action`, `phone_follow_network` → UI đứng trong lúc chạy.
6. **Giữ lock DB/Mutex qua subprocess**: `start_phone_api` giữ `db + running_phones + running_modems + running_proxies` trong lúc `start_singbox_for_phone` + `adb::find_serial_for_avd` (`adb devices` + `adb -s … emu avd name`) + spawn emulator; `find_phone_serial` giữ DB lock suốt quá trình ADB.
7. **Race provisioner**: `spawn_boot_provisioner` không có cờ huỷ; Stop/Delete giữa chừng nó vẫn chạy tiếp, `resetprop`, restart zygote rồi set `state='running'` lại. Bấm Start lần 2 khi máy đang chạy: `start_phone_process_with_proxy` trả sớm nhưng caller vẫn gọi provisioner → push lại, restart zygote lần nữa, mở thêm cửa sổ scrcpy; `running_viewers` chỉ lưu PID cuối → scrcpy cũ mồ côi; `phone_open_screen` không kiểm tra viewer tồn tại.
8. **Port cố định & lỗi im lặng**: Local API hardcode `:51790`; `serve_local_api` dùng `if let Ok(listener) = bind` → bận cổng thì API chết im lặng; không single-instance lock.
9. **Host check bỏ qua khi thiếu header Host**; test bypass Host chưa thực hiện được do công cụ tự thêm header.
10. **API coverage so QTV** (theo tài liệu QTV): 37 route vs ~50+; thiếu browser actions (`/browser/{navigate,text,evaluate,click,type,scroll}`), `/v1/profiles/{id}/window`, `/restore`, `/v1/phones/{id}/recover|settings|sms|files|adb/open-app|force-stop|clear-data`, `/v1/sim-carriers`, `/v1/phones/{id}/proxy` set; `/operations/{id}` chỉ là kết quả tức thời, chưa async task.
11. **Profiles CDP**: có port động + `/json/version` (`ws_endpoint`), nhưng thiếu `human_ws_endpoint` (không mô phỏng chuột/phím người); `copy_profile_cookies` chỉ `std::fs::copy` 4 file (`Default/Network/Cookies`, `Local State`…) — copy thô khi Chrome đang chạy dễ hỏng WAL/Lock; Chrome App-Bound Encryption có thể làm bản copy không giải mã được; chưa dùng CDP `Storage.getCookies`. `profile_toggle_hidden` chỉ đổi DB, không ẩn cửa sổ đang mở. Chưa có fingerprint/canvas/WebGL/UA/locale spoof, extension, font, tải browser build.
12. **Proxy**: check SOCKS5/HTTP làm thật (RFC đúng), sing-box config/chạy thật, nhưng rotate proxy chỉ đổi cột DB (`rotate_phone_proxy`), không restart sing-box cho máy đang chạy; sing-box outbound chỉ http/socks (QTV dùng sing-box đa giao thức shadowsocks mux); với AVD chỉ set `-http-proxy`/`global http_proxy` nên app bỏ qua proxy/UDP/QUIC vẫn leak; DNS timeout chưa giới hạn; follow-network chỉ map JP/VN/US.

### D. Bảng độ tiệm cận (có trọng số)

| Khối | Điểm mới | Thay đổi so lần trước |
|---|---|---|
| Shell/UI (Tauri 2 + React 19, tab QEMU/LUKS/translator/MCP) | ~70% | +10 |
| Core DB + bảo mật nền (Origin guard, logs, Credential Manager, LUKS secret) | ~78% | +8 |
| Điện thoại AVD + danh tính userspace (resetprop, NDK, SIM XML, fake proc) | ~72% | +12 |
| QEMU/Redroid + kernel + cloak | ~15–20% | +7 (chỉ thêm QEMU 9, LUKS rỗng, kit source) |
| Browser profile + CDP | ~35% | +15 |
| Proxy + sing-box | ~60% | +15 |
| Local API / MCP / AI / Automation | ~45% | +20 |
| Cloud / Updater / Đóng gói / Backup | ~15% | +5 |
| **Tổng thể (trọng số)** | **~48–52%** | trước ~35–40% |

**Kết luận**: tiệm cận rõ ở nửa trên của QTV Hub (UI, quản lý AVD, spoof danh tính mức app bằng Magisk/NDK/bind-mount, MCP JSON-RPC 19 tool, CDP cơ bản, sing-box, log, LUKS secret). Nửa lõi QTV Hub (QEMU 10.2 fork + kernel `ph.*` + Redroid + cloaked overlay + pipeline vdec/touch + cloud/AI) vẫn chỉ là khung: chưa boot QEMU/Redroid, kernel kit chưa build end-to-end, LUKS chỉ là đĩa trống, `/v1/messages` là chuỗi tĩnh, MCP chưa đủ chuẩn streamable, còn lỗi concurrency/nền có thể treo UI/API.

### E. Việc cần sửa gấp (theo thứ tự hiệu quả)

1. Gỡ claim “chạy ngay 100%”; đổi `kernel_kit_ready` chỉ true khi có đủ `bzImage + initrd.img + rootfs.img`; bổ sung build `initrd.img` + `data-template.img` vào `build_vm_pack.sh`; bỏ `|| true` khi patch; viết lại patch bằng `git format-patch` thật; thêm đủ tham số Redroid cho cmdline QEMU (`androidboot.hardware=redroid`, `redroid_gpu_mode=host`, dpi/fps/ndns/verity); test boot QEMU thực tế.
2. Khi QEMU boot được: bổ sung tương đương `ph.*` (vdec ring/D3D11VA, virtio-serial touch/clip/cam/mic, modem), virtio-scsi + nhận dạng UFS Samsung, SMBIOS type0.
3. Sửa lớp danh tính AVD: set `gsm.sim.operator.*`; map platform → sysdir thật; kiểm tra `adb root` và trả lỗi khi resetprop fail; giới hạn `cpuinfo` features theo năng lực NDK; tránh restart zygote khi máy đang chạy; thêm cờ cancel cho provisioner.
4. Concurrency: chuyển blocking sang `async`/`spawn_blocking`; thêm timeout cho mọi lệnh ADB; không giữ Mutex DB qua subprocess; thêm single-instance + fallback port.
5. Hoàn thiện MCP (session/SSE, protocolVersion negotiate) và API còn thiếu; thay `/v1/messages` bằng provider thật hoặc bỏ nhãn AI Assistant; cookie copy qua CDP; rotate proxy restart sing-box; thêm `human_ws_endpoint`.

---

## 4. File/bằng chứng đã đối chiếu

- `crates/androidhub-core/src/{api,mcp,qemu_runner,phones,phone_runtime,proxies,profiles,db,credentials,lib}.rs`
- `apps/desktop/src-tauri/src/main.rs`, `apps/desktop/src/App.jsx`, `components/PhoneModal.jsx`
- `runtime/kernel/{build_vm_pack.sh,androidhub_kernel.fragment,patches/0001-*.patch,README.md}`
- Runtime: `AndroidHub.exe` PID 32224 (22:22:43), `emulator.exe` PID 30980, `qemu-system-x86_64-headless.exe` PID 32248, `scrcpy.exe` PID 21304
- Thực đo: `adb -s emulator-5554 shell getprop …`, `/proc/uptime`, `/proc/cpuinfo`, `/system/lib64/libndk_translation*`
- API: `/v1/status`, `/v1/vm/status`, `/v1/vm/luks`, `/v1/logs`, `POST /mcp` (initialize/tools/list/tools/call), `GET /mcp` 405, `/v1/messages`
- DB: `C:\Users\Admin\AppData\Local\AndroidHub\androidhub.sqlite3` (phones, logs, settings)
- `F:\AndroidHubData\{bin,vm-pack}` (QEMU 9.0.93, scrcpy, sing-box 70,44 MB, resetprop, overlay-ah-mask.img)
- Git: `7c968de` + 14 file sửa chưa commit; `cargo test -p androidhub-core --release` → 4/4 pass
