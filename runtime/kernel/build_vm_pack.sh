#!/usr/bin/env bash
set -euo pipefail

# AndroidHub Open-Source VM Pack Builder (Linux / WSL2 / Docker)
# Produces ALL 5 files required to boot QEMU-Redroid:
#   out/bzImage            (Linux 6.6.63 LTS + verified AndroidHub uptime/btime/CLOCK_BOOTTIME/cpuinfo patch)
#   out/initrd.img         (BusyBox initramfs with block-device wait loop & mount verification)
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

echo "[2/6] Applying verified Linux ${KERNEL_VER} AndroidHub cloak patch (strict mode)..."
cd "linux-${KERNEL_VER}"
if ! patch -p1 --dry-run -R < "${SCRIPT_DIR}/patches/0001-androidhub-cloak-uptime-cpuinfo.patch" >/dev/null 2>&1; then
  patch -p1 < "${SCRIPT_DIR}/patches/0001-androidhub-cloak-uptime-cpuinfo.patch"
fi
make x86_64_defconfig
scripts/kconfig/merge_config.sh -m .config "${SCRIPT_DIR}/androidhub_kernel.fragment"
make olddefconfig
# Verify essential built-in drivers exist so module-less initrd can mount /dev/sda + /dev/vda
for sym in CONFIG_EXT4_FS=y CONFIG_SCSI_VIRTIO=y CONFIG_VIRTIO_BLK=y CONFIG_DEVTMPFS=y CONFIG_OVERLAY_FS=y; do
  grep -q "^${sym}$" .config || { echo "FATAL: missing ${sym} in kernel .config"; exit 1; }
done
make -j"$(nproc)" bzImage
cp arch/x86/boot/bzImage "${OUT_DIR}/bzImage"
cd ..

echo "[3/6] Building BusyBox initrd.img (with block-device wait & mount verification)..."
rm -rf initrd_root
mkdir -p initrd_root/{bin,dev,proc,sys,mnt/lower,mnt/overlay,mnt/upper,mnt/work,mnt/newroot}
BUSYBOX_BIN="$(command -v busybox)"
cp "$BUSYBOX_BIN" initrd_root/bin/busybox
for cmd in sh mount umount mkdir switch_root sleep cat echo ls test; do
  ln -sf busybox "initrd_root/bin/$cmd"
done
cat > initrd_root/init << 'EOF_INIT'
#!/bin/sh
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev

wait_dev() {
  dev="$1"
  tries="${2:-30}"
  i=0
  while [ ! -b "$dev" ] && [ "$i" -lt "$tries" ]; do
    sleep 0.2
    i=$((i + 1))
  done
  [ -b "$dev" ]
}

echo "[ah-initrd] Waiting for rootfs (/dev/sda) and data (/dev/vda)..."
wait_dev /dev/sda 40 || echo "[ah-initrd] WARN: /dev/sda not ready, checking /dev/vda"
wait_dev /dev/vda 40 || echo "[ah-initrd] WARN: /dev/vda not ready"

if [ -b /dev/sda ] && mount -t ext4 -o ro /dev/sda /mnt/lower; then
  DATA_DEV=/dev/vda
  OVL_DEV=/dev/vdb
elif [ -b /dev/vda ] && mount -t ext4 -o ro /dev/vda /mnt/lower; then
  DATA_DEV=/dev/vdb
  OVL_DEV=/dev/vdc
else
  echo "[ah-initrd] FATAL: failed to mount rootfs! Block devices:"
  ls -la /dev/sd* /dev/vd* 2>/dev/null || true
  exec /bin/sh
fi

if ! mount -t ext4 "$DATA_DEV" /mnt/upper; then
  echo "[ah-initrd] WARN: $DATA_DEV mount failed, falling back to tmpfs upper"
  mount -t tmpfs tmpfs /mnt/upper
fi
mkdir -p /mnt/upper/upper /mnt/upper/work

if [ -b "$OVL_DEV" ] && mount -o ro "$OVL_DEV" /mnt/overlay 2>/dev/null; then
  mount -t overlay overlay -o lowerdir=/mnt/overlay:/mnt/lower,upperdir=/mnt/upper/upper,workdir=/mnt/upper/work /mnt/newroot
else
  mount -t overlay overlay -o lowerdir=/mnt/lower,upperdir=/mnt/upper/upper,workdir=/mnt/upper/work /mnt/newroot
fi

if [ ! -e /mnt/newroot/init ] && [ ! -x /mnt/newroot/system/bin/init ]; then
  echo "[ah-initrd] FATAL: /mnt/newroot/system/bin/init missing!"
  ls -la /mnt/newroot
  exec /bin/sh
fi

mkdir -p /mnt/newroot/vendor/etc/init
cat > /mnt/newroot/vendor/etc/init/ah_net.rc << 'EOF_AHNET'
on property:init.svc.netd=running
    exec -- /system/bin/ip rule add pref 500 to 10.0.2.0/24 lookup main
    exec -- /system/bin/ip rule add pref 25000 lookup main
    exec -- /system/bin/ip route replace default via 10.0.2.2 dev eth0 table main

on property:sys.boot_completed=1
    exec -- /system/bin/ip rule add pref 500 to 10.0.2.0/24 lookup main
    exec -- /system/bin/ip rule add pref 25000 lookup main
    exec -- /system/bin/ip route replace default via 10.0.2.2 dev eth0 table main
EOF_AHNET
chmod 644 /mnt/newroot/vendor/etc/init/ah_net.rc

INIT_ARGS=""
for tok in $(cat /proc/cmdline); do
  case "$tok" in
    androidboot.*|qemu=*) INIT_ARGS="$INIT_ARGS $tok" ;;
  esac
done
umount /proc 2>/dev/null || true
umount /sys 2>/dev/null || true
mount --move /dev /mnt/newroot/dev 2>/dev/null || umount /dev 2>/dev/null || true
echo "[ah-initrd] Switching root to Android /init $INIT_ARGS"
exec switch_root /mnt/newroot /init $INIT_ARGS
EOF_INIT
chmod +x initrd_root/init
mkdir -p initrd_root/lib/firmware
if [ -f "${SCRIPT_DIR}/../net/regdb/regulatory.db" ] && [ -f "${SCRIPT_DIR}/../net/regdb/regulatory.db.p7s" ]; then
  cp -f "${SCRIPT_DIR}/../net/regdb/regulatory.db" "${SCRIPT_DIR}/../net/regdb/regulatory.db.p7s" initrd_root/lib/firmware/
elif [ -f /lib/firmware/regulatory.db ] && [ -f /lib/firmware/regulatory.db.p7s ]; then
  cp -f /lib/firmware/regulatory.db /lib/firmware/regulatory.db.p7s initrd_root/lib/firmware/
fi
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

if [ -d "/mnt/l/AndroidHubData/vm-pack" ]; then
  echo "Copying built VM pack straight to L:\\AndroidHubData\\vm-pack\\..."
  cp -f "${OUT_DIR}/bzImage" "${OUT_DIR}/initrd.img" "${OUT_DIR}/rootfs.img" "${OUT_DIR}/data-template.img" /mnt/l/AndroidHubData/vm-pack/
fi
echo "Done! All VM pack images are ready in ${OUT_DIR}/ (and L:\\AndroidHubData\\vm-pack\\)."
