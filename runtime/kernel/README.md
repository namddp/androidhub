# AndroidHub Open-Source Kernel + Mask + LUKS Overlay Kit

Thư mục này cung cấp toàn bộ mã nguồn mở giúp bạn tự dựng gói VM QEMU/Redroid cho **AndroidHub** hoàn toàn độc lập:

1. **Kernel Patch (`patches/0001-androidhub-cloak-uptime-cpuinfo.patch`)**:
   - Hỗ trợ tham số boot `androidhub.boot_offset_sec=<giây>` giúp cộng thêm thời gian chạy máy (10–30 ngày) trực tiếp trong nhân Linux (`fs/proc/uptime.c`).
   - Hỗ trợ `androidhub.mask_x86=1` giúp ẩn CPU x86_64 và trả về ARMv8 8 nhân ngay trong nhân (`arch/x86/kernel/cpu/proc.c`).
2. **Kernel Config (`androidhub_kernel.fragment`)**:
   - Bật sẵn `binderfs`, `ashmem`, `virtio-gpu`, `virtio-console`, `mac80211_hwsim` (Wi-Fi ảo), `dm-crypt` + `aes-256-xts` (LUKS), `overlayfs`.
3. **LUKS Overlay (`overlay-ah-mask.img`)**:
   - Trên Windows, **AndroidHub** tích hợp sẵn nút tạo ổ đĩa mã hóa **LUKS AES-256-XTS** trực tiếp bằng `qemu-img.exe`, lưu mật khẩu ngẫu nhiên vào **Windows Credential Manager (`org.androidhub.luks/overlay`)**, và truyền mật khẩu trong RAM qua **Windows Named Pipe (`\\.\pipe\ah-ovl-*`)** khi khởi chạy QEMU — không bao giờ lưu mật khẩu dạng văn bản thường trên ổ cứng.
4. **Cách tự biên dịch nhân Linux `bzImage` + `rootfs.img`**:
   - Chạy `bash runtime/kernel/build_vm_pack.sh` trên máy Linux hoặc WSL2/Docker (cần ~15 GB dung lượng trống), sau đó chép các file trong `out/` vào `L:\AndroidHubData\vm-pack\`.
