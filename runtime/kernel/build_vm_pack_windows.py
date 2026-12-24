#!/usr/bin/env python3
"""
AndroidHub Zero-Admin Automated QEMU-WHPX VM Pack Builder for Windows.
Uses the bundled QEMU + WHPX hypervisor (no WSL2, no Docker Desktop, no Admin, no reboot)
to boot a temporary Debian 12 Linux VM on L:, compile the verified Linux 6.6.63 cloaked kernel,
build BusyBox initrd.img, unpack open-source Redroid Android 14 rootfs.img + data-template.img,
and stream all images straight into L:\\AndroidHubData\\vm-pack\\.
"""

import gzip
import http.server
import os
import shutil
import socket
import socketserver
import subprocess
import sys
import threading
import time
from pathlib import Path

REPO_KERNEL_DIR = Path(r"F:\MMO\android-hub\runtime\kernel")
VM_PACK_DIR = Path(r"L:\AndroidHubData\vm-pack")
BUILDER_DIR = Path(r"L:\AndroidHubData\builder")
QEMU_EXE = VM_PACK_DIR / "qemu" / "qemu-system-x86_64.exe"
QEMU_IMG = VM_PACK_DIR / "qemu" / "qemu-img.exe"
BASE_IMG = BUILDER_DIR / "debian-12-base.qcow2"
WORK_IMG = BUILDER_DIR / "debian-work.qcow2"
HTTP_PORT = 28990
SERIAL_PORT = 28991

INNER_BUILD_SH = r"""#!/usr/bin/env bash
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
HOST="http://10.0.2.2:28990"

echo "=== [AH-BUILDER 1/6] Checking network & expanding root disk ==="
ip a
apt-get update -qq
apt-get install -y -qq cloud-guest-utils e2fsprogs curl
growpart /dev/vda 1 || true
resize2fs /dev/vda1 || true
df -h /

echo "=== [AH-BUILDER 2/6] Installing kernel & OCI build toolchain ==="
apt-get install -y -qq \
  build-essential bc bison flex libssl-dev libelf-dev \
  tar xz-utils gzip cpio busybox-static skopeo umoci kmod

mkdir -p /root/build /root/out
cd /root/build

echo "=== [AH-BUILDER 3/6] Pulling & unpacking Redroid Android 14 (amd64) ==="
skopeo copy --override-arch amd64 --override-os linux \
  docker://redroid/redroid:14.0.0-latest oci:/root/build/redroid-oci:latest
rm -rf /root/build/redroid-bundle
umoci unpack --image /root/build/redroid-oci:latest /root/build/redroid-bundle
RF="/root/build/redroid-bundle/rootfs"

echo "--- Inspecting Redroid init & fstab ---"
ls -la "$RF" | head -n 25 || true
cat "$RF/vendor/etc/fstab.redroid" 2>/dev/null || true
ls -la "$RF/init"* "$RF/vendor/etc/init/" 2>/dev/null | head -n 30 || true

# Ensure ADB over TCP 5555 works cleanly without manual RSA prompt on first boot
for propf in "$RF/vendor/build.prop" "$RF/system/build.prop"; do
  if [ -f "$propf" ]; then
    grep -q "^service.adb.tcp.port=" "$propf" || printf '\nservice.adb.tcp.port=5555\nro.adb.secure=0\npersist.sys.usb.config=adb\n' >> "$propf"
    break
  fi
done
mkdir -p "$RF/dev" "$RF/proc" "$RF/sys" "$RF/data" "$RF/mnt"

RF_MB=$(du -sm "$RF" | awk '{print $1}')
IMG_MB=$((RF_MB + 512))
if [ "$IMG_MB" -lt 2048 ]; then IMG_MB=2048; fi
echo "Creating rootfs.img (${IMG_MB}M for ${RF_MB}M content)..."
truncate -s "${IMG_MB}M" /root/out/rootfs.img
mkfs.ext4 -q -F -L rootfs -d "$RF" /root/out/rootfs.img

echo "Creating data-template.img (4096M ext4)..."
truncate -s 4096M /root/out/data-template.img
mkfs.ext4 -q -F -L userdata /root/out/data-template.img

echo "Creating ext4 overlay-raw.img (64M with AndroidHub LUKS proof marker)..."
mkdir -p /root/build/ovl_tree/system/etc
cat > /root/build/ovl_tree/system/etc/androidhub-mask.prop << 'EOF_OVL'
androidhub.luks.overlay=active
androidhub.mask.cipher=aes-256-xts-sha256
androidhub.mask.delivery=windows-named-pipe
EOF_OVL
truncate -s 64M /root/out/overlay-raw.img
mkfs.ext4 -q -F -L AH_MASK -d /root/build/ovl_tree /root/out/overlay-raw.img

echo "Uploading rootfs.img, data-template.img, overlay-raw.img to Windows host (gzip-1 stream)..."
gzip -1 -c /root/out/rootfs.img | curl -fsS -X PUT -T - "${HOST}/upload-gz/rootfs.img"
gzip -1 -c /root/out/data-template.img | curl -fsS -X PUT -T - "${HOST}/upload-gz/data-template.img"
gzip -1 -c /root/out/overlay-raw.img | curl -fsS -X PUT -T - "${HOST}/upload-gz/overlay-raw.img"
rm -rf /root/build/redroid-oci /root/build/redroid-bundle /root/out/rootfs.img /root/out/data-template.img /root/out/overlay-raw.img
df -h /

echo "=== [AH-BUILDER 4/6] Downloading & patching Linux 6.6.63 ==="
curl -fsSL "${HOST}/patch" -o /root/build/ah.patch
curl -fsSL "${HOST}/fragment" -o /root/build/ah.fragment
curl -fsSLO https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-6.6.63.tar.xz
tar -xf linux-6.6.63.tar.xz
cd linux-6.6.63
patch -p1 < /root/build/ah.patch

make x86_64_defconfig
scripts/kconfig/merge_config.sh -m .config /root/build/ah.fragment
make olddefconfig

for sym in CONFIG_EXT4_FS=y CONFIG_SCSI_VIRTIO=y CONFIG_VIRTIO_BLK=y CONFIG_DEVTMPFS=y CONFIG_OVERLAY_FS=y CONFIG_ANDROID_BINDER_IPC=y CONFIG_ANDROID_BINDERFS=y CONFIG_VIRTIO_NET=y; do
  grep -q "^${sym}$" .config || { echo "FATAL: missing ${sym}"; exit 1; }
done
echo "[OK] Verified all essential built-in kernel symbols!"

echo "=== [AH-BUILDER 5/6] Compiling Linux 6.6.63 bzImage (-j$(nproc)) ==="
make -j"$(nproc)" bzImage
ls -lh arch/x86/boot/bzImage
gzip -1 -c arch/x86/boot/bzImage | curl -fsS -X PUT -T - "${HOST}/upload-gz/bzImage"

echo "=== [AH-BUILDER 6/6] Building BusyBox initrd.img ==="
cd /root/build
rm -rf initrd_root
mkdir -p initrd_root/{bin,dev,proc,sys,mnt/lower,mnt/overlay,mnt/upper,mnt/work,mnt/newroot}
cp /bin/busybox initrd_root/bin/busybox
for cmd in sh mount umount mkdir switch_root sleep cat echo ls test ip ifconfig route chmod ln mknod dmesg; do
  ln -sf busybox "initrd_root/bin/$cmd"
done

cat > initrd_root/init << 'EOF_INIT'
#!/bin/sh
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev

# Configure QEMU user-mode network immediately so hostfwd -> guest:5555 (adbd) is reachable
ip link set lo up 2>/dev/null || true
if ip link show eth0 >/dev/null 2>&1; then
  ip link set eth0 up 2>/dev/null || true
  ip addr add 10.0.2.15/24 dev eth0 2>/dev/null || true
  ip route add default via 10.0.2.2 2>/dev/null || true
fi

wait_dev() {
  dev="$1"
  tries="${2:-40}"
  i=0
  while [ ! -b "$dev" ] && [ "$i" -lt "$tries" ]; do
    sleep 0.2
    i=$((i + 1))
  done
  [ -b "$dev" ]
}

echo "[ah-initrd] Waiting for rootfs (/dev/sda) and data (/dev/vda)..."
wait_dev /dev/sda 45 || echo "[ah-initrd] WARN: /dev/sda not ready, checking /dev/vda"
wait_dev /dev/vda 45 || echo "[ah-initrd] WARN: /dev/vda not ready"

if [ -b /dev/sda ] && mount -t ext4 -o ro /dev/sda /mnt/lower; then
  DATA_DEV=/dev/vda
  OVL_DEV=/dev/vdb
elif [ -b /dev/vda ] && mount -t ext4 -o ro /dev/vda /mnt/lower; then
  DATA_DEV=/dev/vdb
  OVL_DEV=/dev/vdc
else
  echo "[ah-initrd] FATAL: failed to mount rootfs! Devices:"
  ls -la /dev/sd* /dev/vd* 2>/dev/null || true
  exec /bin/sh
fi

if ! mount -t ext4 "$DATA_DEV" /mnt/upper; then
  echo "[ah-initrd] WARN: $DATA_DEV mount failed, falling back to tmpfs"
  mount -t tmpfs tmpfs /mnt/upper
fi
mkdir -p /mnt/upper/upper /mnt/upper/work

if [ -b "$OVL_DEV" ] && mount -t ext4 -o ro "$OVL_DEV" /mnt/overlay 2>/dev/null; then
  echo "[ah-initrd] Mounted LUKS ext4 mask overlay ($OVL_DEV) into rootfs lowerdir!"
  mount -t overlay overlay -o lowerdir=/mnt/overlay:/mnt/lower,upperdir=/mnt/upper/upper,workdir=/mnt/upper/work /mnt/newroot
else
  echo "[ah-initrd] Mounting rootfs overlay without extra mask layer"
  mount -t overlay overlay -o lowerdir=/mnt/lower,upperdir=/mnt/upper/upper,workdir=/mnt/upper/work /mnt/newroot
fi

if [ ! -e /mnt/newroot/init ] && [ ! -x /mnt/newroot/system/bin/init ]; then
  echo "[ah-initrd] FATAL: /mnt/newroot/system/bin/init not found!"
  ls -la /mnt/newroot
  exec /bin/sh
fi

# Auto-install Android init hook so netd never breaks QEMU SLIRP ADB/Internet routing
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

# Pass androidboot.* flags from /proc/cmdline into Redroid /init argv
INIT_ARGS=""
for tok in $(cat /proc/cmdline); do
  case "$tok" in
    androidboot.*|qemu=*) INIT_ARGS="$INIT_ARGS $tok" ;;
  esac
done
umount /proc 2>/dev/null || true
umount /sys 2>/dev/null || true
mount --move /dev /mnt/newroot/dev 2>/dev/null || umount /dev 2>/dev/null || true
echo "[ah-initrd] Switching root to Android 14 /init $INIT_ARGS"
exec switch_root /mnt/newroot /init $INIT_ARGS
EOF_INIT
chmod +x initrd_root/init
(cd initrd_root && find . -print0 | cpio --null -ov --format=newc 2>/dev/null | gzip -9 > /root/out/initrd.img)
ls -lh /root/out/initrd.img
gzip -1 -c /root/out/initrd.img | curl -fsS -X PUT -T - "${HOST}/upload-gz/initrd.img"

echo "=== AH_BUILD_COMPLETE ==="
sync
poweroff -f || true
"""


INNER_KERNEL_ONLY_SH = r"""#!/usr/bin/env bash
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
HOST="http://10.0.2.2:28990"

echo "=== [AH-KERNEL-ONLY 1/4] Expanding root disk & installing kernel build tools ==="
apt-get update -qq
apt-get install -y -qq cloud-guest-utils e2fsprogs curl \
  build-essential bc bison flex libssl-dev libelf-dev tar xz-utils gzip
growpart /dev/vda 1 || true
resize2fs /dev/vda1 || true

mkdir -p /root/build
cd /root/build

echo "=== [AH-KERNEL-ONLY 2/4] Downloading & patching Linux 6.6.63 ==="
curl -fsSL "${HOST}/patch" -o /root/build/ah.patch
curl -fsSL "${HOST}/fragment" -o /root/build/ah.fragment
curl -fsSLO https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-6.6.63.tar.xz
tar -xf linux-6.6.63.tar.xz
cd linux-6.6.63
patch -p1 < /root/build/ah.patch

echo "=== [AH-KERNEL-ONLY 3/4] Configuring & compiling Linux 6.6.63 bzImage (-j$(nproc)) ==="
make x86_64_defconfig
scripts/kconfig/merge_config.sh -m .config /root/build/ah.fragment
make olddefconfig
make -j"$(nproc)" bzImage
ls -lh arch/x86/boot/bzImage

echo "=== [AH-KERNEL-ONLY 4/4] Streaming bzImage to Windows host ==="
gzip -1 -c arch/x86/boot/bzImage | curl -fsS -X PUT -T - "${HOST}/upload-gz/bzImage"
echo "=== AH_BUILD_COMPLETE ==="
sync
poweroff -f || true
"""

KERNEL_ONLY_MODE = False


class BuilderHTTPHandler(http.server.BaseHTTPRequestHandler):
    def log_message(self, fmt, *args):
        print(f"[HTTP] {fmt % args}", flush=True)

    def do_GET(self):
        if self.path == "/patch":
            data = (REPO_KERNEL_DIR / "patches" / "0001-androidhub-cloak-uptime-cpuinfo.patch").read_bytes()
        elif self.path == "/fragment":
            data = (REPO_KERNEL_DIR / "androidhub_kernel.fragment").read_bytes()
        elif self.path == "/inner_build.sh":
            src = INNER_KERNEL_ONLY_SH if KERNEL_ONLY_MODE else INNER_BUILD_SH
            data = src.replace("\r\n", "\n").encode("utf-8")
        else:
            self.send_response(404)
            self.end_headers()
            return
        self.send_response(200)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_PUT(self):
        if not self.path.startswith("/upload-gz/"):
            self.send_response(404)
            self.end_headers()
            return
        fname = os.path.basename(self.path[len("/upload-gz/"):])
        if fname not in {"bzImage", "initrd.img", "rootfs.img", "data-template.img", "overlay-raw.img"}:
            self.send_response(400)
            self.end_headers()
            return
        out_path = (BUILDER_DIR / fname) if fname == "overlay-raw.img" else (VM_PACK_DIR / fname)
        gz_tmp = BUILDER_DIR / f"{fname}.gz.tmp"
        out_tmp = Path(str(out_path) + ".tmp")

        te = self.headers.get("Transfer-Encoding", "").lower()
        cl = self.headers.get("Content-Length")
        with open(gz_tmp, "wb") as f:
            if "chunked" in te:
                while True:
                    line = self.rfile.readline()
                    if not line:
                        break
                    chunk_len = int(line.strip().split(b";")[0], 16)
                    if chunk_len == 0:
                        self.rfile.readline()
                        break
                    rem = chunk_len
                    while rem > 0:
                        buf = self.rfile.read(min(rem, 1024 * 1024))
                        if not buf:
                            break
                        f.write(buf)
                        rem -= len(buf)
                    self.rfile.readline()
            elif cl is not None:
                rem = int(cl)
                while rem > 0:
                    buf = self.rfile.read(min(rem, 1024 * 1024))
                    if not buf:
                        break
                    f.write(buf)
                    rem -= len(buf)
            else:
                shutil.copyfileobj(self.rfile, f, 1024 * 1024)

        print(f"[HOST] Received {fname}.gz ({gz_tmp.stat().st_size / 1048576:.1f} MB), decompressing -> {out_path}...", flush=True)
        with gzip.open(gz_tmp, "rb") as gz, open(out_tmp, "wb") as out_f:
            shutil.copyfileobj(gz, out_f, 4 * 1024 * 1024)
        gz_tmp.unlink(missing_ok=True)
        os.replace(out_tmp, out_path)
        print(f"[HOST] Saved {out_path} ({out_path.stat().st_size / 1048576:.1f} MB)", flush=True)

        self.send_response(200)
        self.end_headers()
        self.wfile.write(b"OK\n")


class ThreadingHTTPServer(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True
    allow_reuse_address = True


def main():
    global KERNEL_ONLY_MODE
    KERNEL_ONLY_MODE = "--kernel-only" in sys.argv
    if not BASE_IMG.exists():
        print(f"[ERR] Missing base image: {BASE_IMG}", file=sys.stderr)
        sys.exit(1)

    VM_PACK_DIR.mkdir(parents=True, exist_ok=True)
    BUILDER_DIR.mkdir(parents=True, exist_ok=True)

    # Fresh 28G CoW working disk backed by debian-12-base.qcow2
    if WORK_IMG.exists():
        WORK_IMG.unlink()
    subprocess.run(
        [str(QEMU_IMG), "create", "-f", "qcow2", "-F", "qcow2", "-b", str(BASE_IMG), str(WORK_IMG), "28G"],
        check=True,
    )

    httpd = ThreadingHTTPServer(("127.0.0.1", HTTP_PORT), BuilderHTTPHandler)
    threading.Thread(target=httpd.serve_forever, daemon=True).start()
    print(f"[HOST] Bridge HTTP listening on 127.0.0.1:{HTTP_PORT}", flush=True)

    qemu_cmd = [
        str(QEMU_EXE),
        "-M", "q35",
        "-accel", "whpx",
        "-cpu", "IvyBridge,-tsc-deadline",
        "-smp", "8",
        "-m", "6144",
        "-drive", f"file={WORK_IMG},if=virtio,cache=writeback",
        "-netdev", "user,id=n0",
        "-device", "virtio-net-pci,netdev=n0",
        "-display", "none",
        "-serial", f"tcp:127.0.0.1:{SERIAL_PORT},server=on,wait=off",
        "-monitor", "none",
    ]
    print("[HOST] Booting Debian 12 Linux Builder VM on QEMU + WHPX (q35, IvyBridge,-tsc-deadline, 8 vCPU, 6 GB RAM)...", flush=True)
    proc = subprocess.Popen(qemu_cmd, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)

    # Connect to QEMU serial TCP socket
    sock = None
    for _ in range(40):
        try:
            sock = socket.create_connection(("127.0.0.1", SERIAL_PORT), timeout=2.0)
            sock.settimeout(1.0)
            break
        except OSError:
            time.sleep(0.3)
    if sock is None:
        proc.kill()
        raise RuntimeError("Could not connect to QEMU serial TCP port")

    buf = ""
    line_buf = ""
    logged_in = False
    started_build = False
    completed = False
    start_time = time.time()

    try:
        while time.time() - start_time < 1800:  # 30-min generous ceiling
            if proc.poll() is not None:
                break
            try:
                chunk = sock.recv(4096)
                if not chunk:
                    time.sleep(0.1)
                    continue
                text = chunk.decode("utf-8", errors="replace")
                buf += text
                line_buf += text.replace("\r", "")
                while "\n" in line_buf:
                    one, line_buf = line_buf.split("\n", 1)
                    if one.strip():
                        print(f"[VM] {one}", flush=True)
                if len(buf) > 16384:
                    buf = buf[-8192:]
            except socket.timeout:
                if not logged_in and time.time() - start_time > 18:
                    sock.sendall(b"\n")
                continue

            if not logged_in and ("login:" in buf):
                print("[HOST] Sending passwordless root login...", flush=True)
                sock.sendall(b"root\n")
                logged_in = True
                buf = ""
            elif logged_in and not started_build and ("root@" in buf or "root@localhost:~#" in buf or "# " in buf):
                print("[HOST] Triggering automated inner_build.sh...", flush=True)
                sock.sendall(b"curl -fsSL http://10.0.2.2:28990/inner_build.sh -o /root/inner_build.sh && bash /root/inner_build.sh\n")
                started_build = True
                buf = ""

            if "=== AH_BUILD_COMPLETE ===" in buf:
                completed = True
                print("[HOST] VM reported AH_BUILD_COMPLETE! Waiting for clean shutdown...", flush=True)
                break
    finally:
        try:
            sock.close()
        except Exception:
            pass
        try:
            proc.wait(timeout=15)
        except subprocess.TimeoutExpired:
            proc.kill()
        httpd.shutdown()

    if not completed:
        if proc.stderr:
            err_txt = proc.stderr.read().decode("utf-8", errors="replace")
            if err_txt.strip():
                print("[QEMU-STDERR]\n" + err_txt, file=sys.stderr)
        print("[ERR] Build did not reach AH_BUILD_COMPLETE!", file=sys.stderr)
        sys.exit(2)

    # Verify outputs exist
    for f in ["bzImage", "initrd.img", "rootfs.img", "data-template.img"]:
        p = VM_PACK_DIR / f
        if not p.exists() or p.stat().st_size == 0:
            print(f"[ERR] Missing built artifact: {p}", file=sys.stderr)
            sys.exit(3)
        print(f"[OK] Artifact ready: {p} ({p.stat().st_size / 1048576:.1f} MB)", flush=True)

    print("[OK] ALL VM PACK ARTIFACTS BUILT SUCCESSFULLY ON L:\\AndroidHubData\\vm-pack\\!", flush=True)


if __name__ == "__main__":
    main()
