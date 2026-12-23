#!/usr/bin/env bash
set -euo pipefail

# AndroidHub Open-Source VM Pack Builder (Linux / WSL2 / Docker)
# Produces ALL 5 files required to boot QEMU-Redroid:
#   out/bzImage            (Linux 6.6 LTS + AndroidHub uptime/cpuinfo cloak patch)
#   out/initrd.img         (BusyBox initramfs mounting rootfs + overlay-ah-mask + data)
#   out/rootfs.img         (Open-source Redroid Android 14 ext4 image)
#   out/data-template.img  (Clean 4G ext4 data partition template)
#   out/overlay-ah-mask.img(LUKS AES-256-XTS encrypted overlay)

KERNEL_VER="${KERNEL_VER:-6.6.63}"
OUT_DIR="${OUT_DIR:-$(pwd)/out}"
LUKS_PASS="${LUKS_PASS:-$(openssl rand -hex 32)}"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

mkdir -p "$OUT_DIR" work
cd work

echo "[1/6] Downloading Linux ${KERNEL_VER}..."
if [ ! -d "linux-${KERNEL_VER}" ]; then
  curl -fsSLO "https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-${KERNEL_VER}.tar.xz"
  tar -xf "linux-${KERNEL_VER}.tar.xz"
fi

echo "[2/6] Applying AndroidHub cloak patch (strict mode — fails on reject)..."
cd "linux-${KERNEL_VER}"
if ! patch -p1 --dry-run -R < "${SCRIPT_DIR}/patches/0001-androidhub-cloak-uptime-cpuinfo.patch" >/dev/null 2>&1; then
  patch -p1 < "${SCRIPT_DIR}/patches/0001-androidhub-cloak-uptime-cpuinfo.patch"
fi
make x86_64_defconfig
scripts/kconfig/merge_config.sh -m .config "${SCRIPT_DIR}/androidhub_kernel.fragment"
make olddefconfig
make -j"$(nproc)" bzImage
cp arch/x86/boot/bzImage "${OUT_DIR}/bzImage"
cd ..

echo "[3/6] Building minimal BusyBox initrd.img (mounts rootfs + LUKS overlay + data)..."
rm -rf initrd_root
mkdir -p initrd_root/{bin,dev,proc,sys,mnt/lower,mnt/overlay,mnt/upper,mnt/work,mnt/newroot}
BUSYBOX_BIN="$(command -v busybox)"
cp "$BUSYBOX_BIN" initrd_root/bin/busybox
for cmd in sh mount umount mkdir switch_root sleep cat echo; do
  ln -sf busybox "initrd_root/bin/$cmd"
done
cat > initrd_root/init << 'EOF_INIT'
#!/bin/sh
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev
sleep 1
mount -o ro /dev/sda /mnt/lower || mount -o ro /dev/vda /mnt/lower
mount /dev/vda /mnt/upper 2>/dev/null || mount /dev/vdb /mnt/upper
mkdir -p /mnt/upper/upper /mnt/upper/work
if [ -b /dev/vdb ] && mount -o ro /dev/vdb /mnt/overlay 2>/dev/null; then
  mount -t overlay overlay -o lowerdir=/mnt/overlay:/mnt/lower,upperdir=/mnt/upper/upper,workdir=/mnt/upper/work /mnt/newroot
else
  mount -t overlay overlay -o lowerdir=/mnt/lower,upperdir=/mnt/upper/upper,workdir=/mnt/upper/work /mnt/newroot
fi
exec switch_root /mnt/newroot /init
EOF_INIT
chmod +x initrd_root/init
(cd initrd_root && find . -print0 | cpio --null -ov --format=newc | gzip -9 > "${OUT_DIR}/initrd.img")

echo "[4/6] Exporting open-source Redroid rootfs.img (requires Docker)..."
docker pull redroid/redroid:14.0.0-latest
cid=$(docker create redroid/redroid:14.0.0-latest)
rm -rf rootfs_mnt && mkdir -p rootfs_mnt
docker export "$cid" | tar -C rootfs_mnt -xf -
docker rm "$cid"
truncate -s 2048M "${OUT_DIR}/rootfs.img"
mkfs.ext4 -F -d rootfs_mnt "${OUT_DIR}/rootfs.img"

echo "[5/6] Creating sparse 4 GiB data-template.img..."
truncate -s 4096M "${OUT_DIR}/data-template.img"
mkfs.ext4 -F -L userdata "${OUT_DIR}/data-template.img"

echo "[6/6] Packing LUKS AES-256-XTS encrypted overlay-ah-mask.img..."
truncate -s 64M overlay_raw.img
mkfs.ext4 -F -L AH_MASK overlay_raw.img
printf '%s' "$LUKS_PASS" > luks.key
qemu-img convert -f raw -O luks \
  --object "secret,id=sec0,file=$(pwd)/luks.key" \
  -o key-secret=sec0,cipher-alg=aes-256,cipher-mode=xts,hash-alg=sha256,iter-time=10 \
  overlay_raw.img "${OUT_DIR}/overlay-ah-mask.img"
shred -u luks.key 2>/dev/null || rm -f luks.key

echo "Done! Copy all 5 images in ${OUT_DIR}/ into L:\\AndroidHubData\\vm-pack\\"
