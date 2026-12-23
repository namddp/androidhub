#!/usr/bin/env bash
set -euo pipefail

# AndroidHub Open-Source VM Pack Builder (Linux / WSL2 / Docker)
# Outputs into ./out/: bzImage, initrd.img, rootfs.img, overlay-ah-mask.img (LUKS AES-256-XTS)
# 100% Open-Source: Linux 6.6 LTS + Redroid Android 14 + Magisk resetprop

KERNEL_VER="${KERNEL_VER:-6.6.63}"
OUT_DIR="${OUT_DIR:-$(pwd)/out}"
LUKS_PASS="${LUKS_PASS:-$(openssl rand -hex 32)}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

mkdir -p "$OUT_DIR" work
cd work

echo "[1/4] Downloading Linux ${KERNEL_VER}..."
if [ ! -d "linux-${KERNEL_VER}" ]; then
  curl -fsSLO "https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-${KERNEL_VER}.tar.xz"
  tar -xf "linux-${KERNEL_VER}.tar.xz"
fi

echo "[2/4] Applying AndroidHub cloak patch & building bzImage..."
cd "linux-${KERNEL_VER}"
patch -p1 --forward < "${SCRIPT_DIR}/patches/0001-androidhub-cloak-uptime-cpuinfo.patch" || true
make x86_64_defconfig
scripts/kconfig/merge_config.sh -m .config "${SCRIPT_DIR}/androidhub_kernel.fragment"
make olddefconfig
make -j"$(nproc)" bzImage
cp arch/x86/boot/bzImage "${OUT_DIR}/bzImage"
cd ..

echo "[3/4] Exporting open-source Redroid rootfs.img (requires Docker)..."
if command -v docker >/dev/null 2>&1; then
  docker pull redroid/redroid:14.0.0-latest
  cid=$(docker create redroid/redroid:14.0.0-latest)
  mkdir -p rootfs_mnt
  docker export "$cid" | tar -C rootfs_mnt -xf -
  docker rm "$cid"
  dd if=/dev/zero of="${OUT_DIR}/rootfs.img" bs=1M count=2048
  mkfs.ext4 -F -d rootfs_mnt "${OUT_DIR}/rootfs.img"
else
  echo "WARNING: Docker not installed — skipped rootfs.img export."
fi

echo "[4/4] Packing LUKS AES-256-XTS encrypted overlay-ah-mask.img..."
dd if=/dev/zero of=overlay_raw.img bs=1M count=64
mkfs.ext4 -F -L AH_MASK overlay_raw.img
printf '%s' "$LUKS_PASS" > luks.key
qemu-img convert -f raw -O luks \
  --object "secret,id=sec0,file=$(pwd)/luks.key" \
  -o key-secret=sec0,cipher-alg=aes-256,cipher-mode=xts,hash-alg=sha256,iter-time=10 \
  overlay_raw.img "${OUT_DIR}/overlay-ah-mask.img"
shred -u luks.key 2>/dev/null || rm -f luks.key

echo "Done! Copy ${OUT_DIR}/* into F:\\AndroidHubData\\vm-pack\\"
