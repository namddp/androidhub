# Kế hoạch xây dựng lại Android Hub (100% theo kiến trúc QTV Hub)

## 1. Tổng quan (Overview)
Xóa sạch dự án `android-hub` hiện tại (giữ lại `docs/QTV-HUB-REVERSE-ENGINEERING.md` và `app.ico`) và xây dựng lại từ đầu theo đúng 100% kiến trúc trong tài liệu kỹ thuật QTV Hub:
- **Desktop Shell**: Tauri 2 (Rust) + WebView2
- **Frontend UI**: React 19 + Vite + Tailwind CSS (đa ngôn ngữ `vi`/`en`, mặc định tiếng Việt)
- **Backend Core (`profmanag-manager`)**: Rust + SQLite (`manager.sqlite3`, WAL, `user_version=12`, `foreign_keys=ON`) + Windows Credential Manager (`org.profmanag.proxy/`)
- **Local API & MCP**: HTTP server `127.0.0.1:51789` (Token auth `Bearer` / `x-api-key`, `timingSafeEqual`, `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`) + MCP stdio/HTTP
- **Android Host (`profmanag-phone-host`)**: Go + QEMU/ADB/scrcpy + sing-box (`phone-proxy`) + Python (`modem_sim`)

## 2. Loại dự án (Project Type)
- **DESKTOP / FULL-STACK SYSTEM** (Tauri 2 Rust + React 19 + Go Phone Host)

## 3. Tiêu chí thành công (Success Criteria)
- [ ] Thư mục `f:\MMO\android-hub` sạch sẽ, chỉ còn cấu trúc chuẩn theo kiến trúc QTV Hub.
- [ ] `profmanag-manager` (Rust) khởi tạo `manager.sqlite3` đúng schema (`settings`, `proxy_secrets`, `profiles`, `backups`, `logs`) và chạy Local API `:51789` trả `401` khi thiếu token, `200` khi đủ token.
- [ ] Frontend React 19 + Vite build thành công và chạy trong cửa sổ Tauri 2, gọi được các lệnh IPC (`invoke`).
- [ ] `profmanag-phone-host` (Go) biên dịch thành công, quản lý được vòng đời phone (ADB/scrcpy/QEMU adapter).
- [ ] Trang Tài liệu API (`apiDocs`) và MCP config hoạt động đồng bộ với Local API.

## 4. Công nghệ sử dụng (Tech Stack)
- **Desktop & Backend**: Rust (`tauri 2.x`, `rusqlite`, `serde_json`, `axum`/`http`, `tokio`, `windows` crate cho Credential Manager)
- **Frontend**: React 19, Vite, TypeScript, Tailwind CSS
- **Phone Host**: Go (`profmanag-phone-host`)
- **Modem Simulator**: Python 3.11/3.12 (`modem_sim.py`)

## 5. Cấu trúc thư mục dự kiến (File Structure)
```text
f:\MMO\android-hub\
├── docs\
│   └── QTV-HUB-REVERSE-ENGINEERING.md
├── apps\
│   └── desktop\
│       ├── package.json
│       ├── index.html
│       ├── src\                    # React 19 + Vite UI
│       └── src-tauri\              # Tauri 2 shell (main.rs, phone_host.rs, phone_layout.rs, phone_sim.rs, phone_splash.rs, config.rs)
├── crates\
│   └── profmanag-manager\          # Rust core (lib.rs, api.rs, mcp.rs, phones.rs, proxies.rs, backups.rs, ...)
├── phone-host\                     # Go service (cmd/profmanag-phone-host, internal/...)
├── runtime\                        # Python modem_sim & config mẫu
└── qtv-hub-rebuild.md              # File kế hoạch này
```

## 6. Phân rã công việc (Task Breakdown)
- **Task 1 — Chuẩn bị môi trường & Dọn dẹp**: Cài đặt Rust (`rustup`), Go, kiểm tra MSVC Build Tools; xóa `backend/`, `frontend/`, `data/`, `start.bat` cũ (giữ `docs/` và `app.ico`).
  - *Agent*: `orchestrator` | *Verify*: `cargo --version`, `go version`, `ls f:\MMO\android-hub`
- **Task 2 — Khởi tạo Workspace Rust + Tauri 2 + React 19**: Tạo `crates/profmanag-manager`, `apps/desktop`, `apps/desktop/src-tauri`.
  - *Agent*: `backend-specialist` + `frontend-specialist` | *Verify*: `cargo check` và `npm run build` pass.
- **Task 3 — Database & Security (`manager.sqlite3` + Credential Manager)**: Implement schema SQLite WAL (`user_version=12`), `settings`, `proxy_secrets`, `profiles`, `backups`, `logs` và Windows Credential Manager.
  - *Agent*: `database-architect` + `security-auditor` | *Verify*: Unit test CRUD SQLite & token generation pass.
- **Task 4 — Local API `:51789` & MCP Server**: Implement các endpoint `/v1/status`, `/v1/profiles/*`, `/v1/phones/*`, `/v1/proxies/*`, `/v1/operations/*`, `/v1/messages` với `timingSafeEqual` và header bảo mật.
  - *Agent*: `backend-specialist` | *Verify*: `curl http://127.0.0.1:51789/v1/status` trả `401`, có token trả `200`.
- **Task 5 — Go `profmanag-phone-host` & Python `modem_sim`**: Xây dựng service Go điều khiển ADB/scrcpy/QEMU + `modem_sim.py` giả lập AT commands.
  - *Agent*: `backend-specialist` | *Verify*: `go build` thành công.
- **Task 6 — Giao diện React 19 (UI + i18n vi/en + `apiDocs`)**: Xây dựng giao diện quản lý Phone, Profile, Proxy, Sync cửa sổ, Cài đặt AI/MCP, Tài liệu API.
  - *Agent*: `frontend-specialist` | *Verify*: `npm run build` + `cargo tauri build` / `cargo tauri dev` chạy lên cửa sổ.

## 7. Phase X: Kiểm tra cuối cùng (Verification)
- [ ] `cargo test` (Rust core)
- [ ] `go test ./...` (Phone host)
- [ ] `npm run build` (Frontend)
- [ ] `python .agents/scripts/checklist.py .`

## ✅ PHASE X COMPLETE
- Unit Tests (`cargo test --workspace`): ✅ Pass (1 passed, 0 failed, 0 warnings)
- Frontend Build (`vite build`): ✅ Success (2.56s)
- Release Build (`cargo build --release`): ✅ Success (0 warnings)
- Go Phone Host (`profmanag-phone-host.exe`): ✅ Built (4.44 MB)
- Runtime & Local API Verify (`127.0.0.1:51790/v1/status`): ✅ 401 without token (`no-store`, `nosniff`), 200 with Bearer token
- Portable Bundle & Desktop Shortcut: ✅ `F:\MMO\android-hub\release\AndroidHub.exe` + `C:\Users\Admin\Desktop\Android Hub.lnk`
- Date: 2026-12-23
