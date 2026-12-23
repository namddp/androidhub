# AndroidHub

Ứng dụng quản lý điện thoại Android (AVD độc lập & máy thật ADB), hồ sơ trình duyệt tách biệt, Proxy và Local API / MCP chạy **100% cục bộ (Local-First)** trên Windows.

## Tính năng chính
- **Điện thoại Android**: Tạo máy ảo AVD riêng biệt theo preset (`POCO F6`, `Galaxy A52 5G`, `Galaxy S23 Ultra`), quét và gắn máy thật qua ADB, điều khiển trực tiếp (chụp màn hình & bấm Tap ngay trên ảnh, Home/Back/Recents, gõ chữ, mở URL, cài file `.apk`, đổi danh tính SIM/IMEI/MAC).
- **Hồ sơ Trình duyệt**: Mở Chrome/Edge với `--user-data-dir` riêng từng hồ sơ, gắn Proxy, sao lưu ZIP.
- **Quản lý Proxy**: Hỗ trợ HTTP/SOCKS5, lưu mật khẩu bằng Windows Credential Manager (`org.androidhub.proxy/`), kiểm tra kết nối & độ trễ TCP.
- **Local API & MCP**: Lắng nghe tại `http://127.0.0.1:51790`, xác thực Bearer / `x-api-key` (`timingSafeEqual`), header `no-store` và `nosniff`.
- **Hoàn toàn tách biệt**: Dữ liệu và SQLite riêng tại `%LOCALAPPDATA%\AndroidHub\androidhub.sqlite3`.

## Cấu trúc dự án
```text
android-hub/
├── Cargo.toml                         # Rust Workspace
├── crates/androidhub-core/            # Rust Core (SQLite, ADB, Phones, Profiles, Proxies, Local API, MCP)
├── apps/desktop/                      # React 19 + Vite UI & Tauri 2 Shell (src-tauri)
├── phone-host/                        # Go Phone Host (androidhub-phone-host)
├── runtime/net/modem_sim.py           # Python AT Modem Simulator
└── docs/                              # Tài liệu kỹ thuật tham khảo
```

## Build bản độc lập (Windows)
```powershell
cd apps/desktop
npm install
npm run build
cd src-tauri
cargo build --release --features custom-protocol
```
File thực thi độc lập nằm tại `target/release/androidhub.exe` (không cần Node.js hay Vite khi chạy).
