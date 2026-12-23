# Kế hoạch nâng cấp AndroidHub: Máy ảo QEMU/Redroid & Giao diện chuẩn QTV Hub

## 1. Tổng quan (Overview)
Phân tích khoảng cách kỹ thuật giữa phiên bản `androidhub` hiện tại (dùng Android Studio AVD + giao diện Card đơn giản) và kiến trúc tham chiếu (QEMU + Linux Kernel/Redroid + `sing-box` proxy + `scrcpy`/window sync + giao diện bảng quản trị đa năng), sau đó lập lộ trình nâng cấp từng bước bằng **100% thành phần mã nguồn mở và tự chủ** (không phụ thuộc hay can thiệp vào tệp đóng gói độc quyền của bên thứ ba).

### 7 điểm khác biệt cốt lõi giữa máy ảo hiện tại (AVD) và QTV Hub (QEMU/Redroid)
1. **Lõi hệ điều hành (Guest OS)**: AVD dùng ảnh hệ thống lập trình viên (`sdk_gphone64_x86_64`, `ro.hardware=ranchu`, `userdebug`) dễ bị nhận diện giả lập; QTV Hub chạy **Redroid Android 14** trên nhân Linux tự biên dịch với cấu hình `user`, `release-keys`, `ro.hardware=qcom`.
2. **Dịch mã ARM & Ẩn dấu vết**: AVD không có lớp tùy chỉnh initramfs; QTV Hub nạp `libndk_translation`/`houdini` và ẩn thuộc tính giả lập trước khi `zygote` chạy.
3. **Ổ đĩa & Nhân bản nhanh**: AVD tạo ổ `userdata` đầy đủ từng máy (boot lần đầu 40–60s); QTV Hub dùng kiến trúc **Base Image chỉ đọc + Overlay / Copy-on-Write (`qcow2`)** giúp tạo máy gần như tức thì và boot ~25–28s.
4. **Danh tính phần cứng đồng bộ (Identity)**: AVD chỉ đổi màn hình/model cơ bản; QTV Hub đồng bộ **SMBIOS, `/proc/cpuinfo` theo SoC, Wi-Fi ảo `mac80211_hwsim`, GPS theo tọa độ quốc gia, và Modem SIM (`modem_sim.py` AT commands)**.
5. **Proxy tầng mạng thật (`sing-box`)**: AVD dùng `-http-proxy` dễ rò DNS/UDP; QTV Hub chạy **`sing-box`** riêng từng máy bọc toàn bộ TCP/UDP/DNS và tự đồng bộ múi giờ/quốc gia theo Exit IP.
6. **Hiển thị nhẹ & Đồng bộ nhiều máy (Window Sync)**: Cửa sổ AVD cồng kềnh, chưa có xếp lưới hay điều khiển đồng bộ; QTV Hub tách cửa sổ hiển thị gọn nhẹ kèm thanh công cụ cạnh phải, tự xếp lưới màn hình (`sync_arrange`) và nhân bản thao tác từ 1 máy chính sang nhiều máy phụ (`sync_start`).
7. **Giao diện quản trị (UI/UX)**: `androidhub` hiện dùng lưới Card cơ bản; QTV Hub dùng **bảng dữ liệu (Data Table)** mật độ cao, lọc theo thư mục/tags/trạng thái, chọn hàng loạt (batch Start/Stop/Arrange/Delete), modal cấu hình sâu nhiều tab (Phần cứng, SIM, GPS, Proxy/Xoay IP, Kho APK, Keymap) và font `Inter`.

## 2. Loại dự án (Project Type)
- **DESKTOP / FULL-STACK SYSTEM** (Tauri 2 Rust + React 19 + Go Phone Host + QEMU/Redroid + sing-box + scrcpy)

## 3. Tiêu chí thành công (Success Criteria)
- [ ] **Giao diện chuẩn QTV Hub (Phase A)**: Chuyển toàn bộ giao diện quản lý sang Data Table hiện đại (font Inter, sidebar gọn, lọc thư mục/tags/tìm kiếm, checkbox chọn hàng loạt, thanh thao tác batch, modal cấu hình 6 tab cho từng máy, tab Kho APK, tab Đồng bộ & Xếp lưới cửa sổ).
- [ ] **Đồng bộ & Xếp lưới cửa sổ (Phase B)**: Sắp xếp tự động nhiều cửa sổ điện thoại thành lưới gọn trên màn hình (`SetWindowPos` Win32 API) và đồng bộ thao tác chạm/vuốt/phím từ máy chính sang các máy đang chọn.
- [ ] **Proxy chuyên sâu với `sing-box` (Phase C)**: Mỗi máy chạy 1 instance `sing-box` mã nguồn mở riêng (HTTP/SOCKS5), kiểm tra Exit IP thật (IP/Quốc gia/Múi giờ) và tính năng "Khớp vùng theo mạng" (`follow-network`).
- [ ] **Động cơ Máy ảo QEMU + Redroid mở (Phase D)**: Bổ sung runtime `qemu-redroid` (song song với `avd` và `adb` hiện có) dùng **QEMU for Windows + WHPX**, ảnh đĩa **qcow2 Copy-on-Write** (tạo máy < 1 giây), gắn `modem_sim.py` và cấu hình preset phần cứng (`POCO F6`, `Galaxy A52 5G`, `Galaxy S23 Ultra`, `Pixel`).

## 4. Công nghệ sử dụng (Tech Stack) — Đã chốt phương án tối ưu
- **Desktop & Core**: Tauri 2 (Rust) + `androidhub-core` + SQLite WAL (`androidhub.sqlite3`) + Win32 API (`windows` crate cho sắp xếp/quản lý cửa sổ).
- **UI**: React 19 + Vite + Tailwind CSS v4 + Font `Inter` + Lucide Icons.
- **Phone Host & Networking**: Go (`androidhub-phone-host`) + `sing-box` (mã nguồn mở) + `scrcpy` + `adb`.
- **Virtualization tối ưu cho máy hiện tại (`i5-10400F`, `32GB RAM`, `GTX 1050 Ti`, `C: 7.6GB`, `F: 37.5GB`)**: **QEMU Windows + WHPX + qcow2 Copy-on-Write** (lưu toàn bộ dữ liệu VM ở ổ `F:\AndroidHubData` để không làm đầy ổ `C:`) kết hợp sẵn **AVD nhẹ (`-read-only` / `-no-window` + `scrcpy`)** và **ADB máy thật**.

## 5. Cấu trúc thư mục dự kiến (File Structure)
```text
f:\MMO\android-hub\
├── crates\androidhub-core\src\
│   ├── db.rs                  # Mở rộng schema: folders, tags, notes, gps, sim, proxy_rotation, phone_apps
│   ├── phones.rs              # Multi-runtime (avd | adb | qemu-redroid) + preset & identity engine
│   ├── qemu_runner.rs         # [MỚI] Trình khởi chạy QEMU WHPX + qcow2 overlay + chardev modem
│   ├── proxy_runner.rs        # [MỚI] Quản lý tiến trình sing-box per-phone & kiểm tra Exit IP
│   ├── window_sync.rs         # [MỚI] Win32 EnumWindows/SetWindowPos xếp lưới + đồng bộ thao tác nhiều máy
│   ├── phone_apps.rs          # [MỚI] Quản lý kho APK cục bộ & cài hàng loạt
│   ├── adb.rs                 # ADB bridge + scrcpy launcher + screenshot/tap/swipe/gps
│   ├── profiles.rs            # Browser profiles + ZIP backup
│   └── api.rs                 # Local API :51790 đầy đủ
├── apps\desktop\src\
│   ├── App.jsx                # Khung ứng dụng chuẩn QTV Hub (Sidebar + Topbar + Router)
│   ├── components\
│   │   ├── PhoneTable.jsx     # [MỚI] Bảng quản lý điện thoại (checkbox, batch bar, filter, tags)
│   │   ├── PhoneModal.jsx     # [MỚI] Modal cấu hình 6 tab (Chung, Thiết bị, SIM, GPS, Proxy, Ứng dụng)
│   │   ├── SyncPanel.jsx      # [MỚI] Màn hình sắp xếp lưới & đồng bộ nhiều cửa sổ
│   │   ├── ApkCatalog.jsx     # [MỚI] Quản lý kho ứng dụng APK
│   │   ├── BrowserTable.jsx   # [MỚI] Bảng hồ sơ trình duyệt chuẩn QTV Hub
│   │   ├── ProxyTable.jsx     # [MỚI] Bảng Proxy + kiểm tra Exit IP/Quốc gia/Múi giờ
│   │   └── RemoteDrawer.jsx   # [MỚI] Thanh điều khiển điện thoại (Live screen + phím cứng + GPS + APK)
└── vm-ui-parity.md            # File kế hoạch này
```

## 6. Phân rã công việc (Task Breakdown)

### Giai đoạn 1 — Giao diện chuẩn QTV Hub & Mở rộng Database (Ưu tiên làm trước)
- **Task 1.1**: Mở rộng schema `androidhub.sqlite3` (`folder`, `tags`, `notes`, `gps_lat`, `gps_lon`, `sim_json`, `proxy_rotation`, bảng `phone_apps`).
  - *Agent*: `database-architect` | *Skills*: `database-design`, `clean-code` | *Priority*: P0 | *Deps*: None
  - *INPUT*: `db.rs` hiện tại → *OUTPUT*: Migration sạch giữ nguyên dữ liệu cũ → *VERIFY*: `cargo test --workspace` pass.
- **Task 1.2**: Tách `App.jsx` thành kiến trúc UI chuẩn QTV Hub (Data Table, thanh tìm kiếm/lọc thư mục, chọn hàng loạt batch Start/Stop/Delete/Arrange, font Inter, giao diện Dark chuyên nghiệp).
  - *Agent*: `frontend-specialist` | *Skills*: `frontend-design`, `frontend-architecture`, `tailwind-patterns` | *Priority*: P0 | *Deps*: Task 1.1
  - *INPUT*: `App.jsx` → *OUTPUT*: Bộ component `PhoneTable`, `BrowserTable`, `ProxyTable`, `RemoteDrawer` → *VERIFY*: `npm run build` pass + chụp ảnh cửa sổ `AndroidHub.exe` xác nhận bố cục.
- **Task 1.3**: Xây dựng `PhoneModal` 6 tab (Thông tin chung, Preset phần cứng, SIM/Nhà mạng/IMEI, GPS tọa độ/bản đồ, Proxy & Xoay IP, Cài đặt hiển thị) và `ApkCatalog` (kho APK cài hàng loạt).
  - *Agent*: `frontend-specialist` + `backend-specialist` | *Skills*: `frontend-design`, `rust-pro` | *Priority*: P1 | *Deps*: Task 1.2
  - *INPUT*: Cấu hình phone & danh sách APK → *OUTPUT*: Lưu/sửa/cài APK hoạt động thật → *VERIFY*: Tạo/sửa máy POCO F6, đổi GPS & SIM thành công.

### Giai đoạn 2 — Đồng bộ cửa sổ, Xếp lưới & Điều khiển `scrcpy`
- **Task 2.1**: Viết module `window_sync.rs` dùng Win32 API (`EnumWindows`, `SetWindowPos`, `GetSystemMetrics`) để tự động xếp lưới các cửa sổ máy điện thoại (`sync_arrange`) theo số cột/màn hình.
  - *Agent*: `backend-specialist` | *Skills*: `rust-pro`, `clean-code` | *Priority*: P1 | *Deps*: Task 1.1
  - *INPUT*: Danh sách cửa sổ Emulator/`scrcpy` → *OUTPUT*: Các cửa sổ tự xếp ngay ngắn không chồng lấn → *VERIFY*: Mở 2 máy, bấm "Xếp lưới" thấy xếp đều cạnh nhau.
- **Task 2.2**: Thêm chế độ **Đồng bộ thao tác (`sync_start`/`sync_stop`)** — bấm/vuốt/gõ/mở URL/cài APK trên máy chính sẽ gửi đồng thời sang toàn bộ máy đã tick chọn.
  - *Agent*: `backend-specialist` + `frontend-specialist` | *Skills*: `rust-pro`, `frontend-design` | *Priority*: P1 | *Deps*: Task 2.1
  - *INPUT*: Danh sách phone ID đang chọn → *OUTPUT*: Hành động chạy song song trên N máy → *VERIFY*: Test đồng bộ Home/Back/Mở URL trên 2 thiết bị ADB.

### Giai đoạn 3 — Proxy tầng mạng thật (`sing-box`) & Kiểm tra Exit IP
- **Task 3.1**: Tích hợp kiểm tra Exit IP thật (gọi `ip-api.com`/`ipwho.is` lấy IP, quốc gia, múi giờ, tọa độ lat/lon) + nút **"Khớp vùng theo mạng"** (tự điền Quốc gia, Múi giờ, GPS của máy theo IP Proxy).
  - *Agent*: `backend-specialist` | *Skills*: `rust-pro`, `api-patterns` | *Priority*: P1 | *Deps*: Task 1.1
  - *INPUT*: Cấu hình Proxy → *OUTPUT*: Trả về `exit_ip`, `country`, `timezone`, `lat`, `lon` → *VERIFY*: Bấm "Kiểm tra" trên tab Proxy hiển thị đúng IP & quốc gia.
- **Task 3.2**: Viết `proxy_runner.rs` sinh cấu hình `proxy.json` và chạy `sing-box` cục bộ riêng cho từng máy (hỗ trợ SOCKS5/HTTP có user/pass).
  - *Agent*: `backend-specialist` | *Skills*: `rust-pro`, `server-management` | *Priority*: P2 | *Deps*: Task 3.1
  - *INPUT*: Proxy + mật khẩu từ Windows Credential Manager → *OUTPUT*: Tunnel nội bộ riêng từng phone → *VERIFY*: Kiểm tra tiến trình `sing-box` listen đúng cổng được cấp.

### Giai đoạn 4 — Lõi máy ảo QEMU + Redroid mã nguồn mở (Thu hẹp khoảng cách VM với QTV Hub)
- **Task 4.1**: Chuẩn bị bộ công cụ QEMU Windows (WHPX) + hệ ảnh Redroid/Android x86_64 mã nguồn mở (tải về `%LOCALAPPDATA%\AndroidHub\vm-pack\`) kèm cơ chế ổ đĩa `qcow2` Copy-on-Write (nhân bản máy trong 1 giây).
  - *Agent*: `backend-specialist` | *Skills*: `rust-pro`, `architecture` | *Priority*: P2 | *Deps*: Task 3.2
  - *INPUT*: Base image `rootfs.img` + `kernel` + `initrd` mở → *OUTPUT*: Mỗi máy có `data.qcow2` riêng siêu nhẹ → *VERIFY*: `qemu-img create` tạo disk < 1s.
- **Task 4.2**: Viết `qemu_runner.rs` khởi chạy QEMU với `-accel whpx`, `-smbios` theo preset, `virtio-gpu`, kết nối `chardev` vào `modem_sim.py` (AT commands SIM/IMEI) và `scrcpy` hiển thị không khung cồng kềnh.
  - *Agent*: `backend-specialist` | *Skills*: `rust-pro`, `verify-changes` | *Priority*: P2 | *Deps*: Task 4.1
  - *INPUT*: Cấu hình phone preset + `modem.json` → *OUTPUT*: Máy ảo QEMU khởi động lên ADB & hiển thị mượt → *VERIFY*: `adb shell getprop` trả đúng thông số preset & `AT+COPS?` hoạt động.

## 7. Phase X: Kiểm tra cuối cùng (Verification)
- [ ] `npm run build` (0 lỗi)
- [ ] `cargo test --workspace` (100% pass, 0 warnings)
- [ ] `cargo build --release --features custom-protocol` (nhúng frontend độc lập, 0 warnings)
- [ ] Kiểm tra trực quan bằng ảnh chụp cửa sổ `AndroidHub.exe` (không dùng localhost:1420)
- [ ] `python .agents/scripts/security_scan.py .` (không rò rỉ secret/key)
- [ ] Cập nhật `release/AndroidHub.exe` + Desktop Icon `AndroidHub.lnk` + đẩy commit lên Git
