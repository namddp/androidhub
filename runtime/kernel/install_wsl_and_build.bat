@echo off
title AndroidHub - Cai WSL2 len o L:\WSL (Khong ton o C:)
net session >nul 2>&1
if %errorlevel% neq 0 (
    echo [!] Hay bam chuot phai vao file nay va chon "Run as administrator"!
    echo     (De bat tinh nang WSL2 va cai Ubuntu thang sang o L:\WSL thay vi o C:)
    pause
    exit /b 1
)

echo [1/4] Bat tinh nang Windows Subsystem for Linux & VirtualMachinePlatform...
dism.exe /online /enable-feature /featurename:Microsoft-Windows-Subsystem-Linux /all /norestart
dism.exe /online /enable-feature /featurename:VirtualMachinePlatform /all /norestart
wsl --set-default-version 2 2>nul

echo [2/4] Tao thu muc L:\WSL\Ubuntu (du 390 GB trong, khong ton dung luong o C:)...
mkdir L:\WSL\Ubuntu 2>nul

if not exist L:\WSL\ubuntu-24.04-rootfs.tar.gz (
    echo [3/4] Dang tai Ubuntu 24.04 Noble WSL rootfs chinh chu ve L:\WSL\...
    curl.exe -fSL -o L:\WSL\ubuntu-24.04-rootfs.tar.gz https://cloud-images.ubuntu.com/wsl/noble/current/ubuntu-noble-wsl-amd64-24.04lts.rootfs.tar.gz
)

echo [4/4] Import distro AndroidHub-Ubuntu thang vao L:\WSL\Ubuntu...
wsl --import AndroidHub-Ubuntu L:\WSL\Ubuntu L:\WSL\ubuntu-24.04-rootfs.tar.gz --version 2
if %errorlevel% neq 0 (
    echo.
    echo [INFO] Neu Windows vua moi bat WSL2 lan dau, hay KHOI DONG LAI MAY (Restart Windows)
    echo        roi chay lai file .bat nay 1 lan nua de hoan tat buoc import vao L:\WSL\Ubuntu!
    pause
    exit /b 0
)

echo.
echo ============================================================================
echo [OK] Da cai xong Ubuntu 24.04 WSL2 TREN O L:\WSL\Ubuntu!
echo Mo PowerShell va chay 3 lenh sau de build VM pack QEMU-Redroid:
echo     wsl -d AndroidHub-Ubuntu
echo     apt update ^&^& apt install -y build-essential bc bison flex libssl-dev libelf-dev curl tar busybox-static cpio e2fsprogs qemu-utils docker.io
echo     cd /mnt/f/MMO/android-hub/runtime/kernel ^&^& bash build_vm_pack.sh
echo ============================================================================
pause
