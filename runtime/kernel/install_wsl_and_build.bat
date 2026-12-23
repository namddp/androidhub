@echo off
title AndroidHub - Cai WSL2 + Tat Hibernate (Can quyen Administrator)
net session >nul 2>&1
if %errorlevel% neq 0 (
    echo [!] Hay bam chuot phai vao file nay va chon "Run as administrator"!
    echo     (De tat file ngu dong 12.77 GB tren o C: va cai WSL2 Ubuntu len o C:)
    pause
    exit /b 1
)

echo [1/2] Tat Hibernate (xoa hiberfil.sys giai phong them 12.77 GB cho o C:)...
powercfg /h off

echo [2/2] Cai dat WSL2 + Ubuntu len o C: (dang trong 40+ GB)...
wsl --install -d Ubuntu

echo.
echo ============================================================================
echo [OK] Hoan tat buoc cai dat! Hay KHOI DONG LAI MAY TINH (Restart Windows).
echo Sau khi khoi dong lai, mo Ubuntu (WSL2) va chay lenh sau de build Kernel + Redroid:
echo     cd /mnt/f/MMO/android-hub/runtime/kernel
echo     sudo apt update ^&^& sudo apt install -y build-essential bc bison flex libssl-dev libelf-dev curl tar busybox-static cpio e2fsprogs qemu-utils docker.io
echo     sudo bash build_vm_pack.sh
echo ============================================================================
pause
