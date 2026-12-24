#!/usr/bin/env python3
"""
AndroidHub Zero-Admin LUKS Overlay Builder (CH Play + Wi-Fi HAL API 34 + RIL Modem).
Boots the cached Debian 12 QEMU-WHPX builder with:
  - /dev/vdb: official AOSP Android 14 (API 34) vendor-api34.img (read-only)
  - /dev/vdc: Redroid 14 rootfs.img (read-only)
  - HTTP GET /gapps.zip: MindTheGapps-14.0.0-x86_64-20250330.zip
Produces a 640 MB ext4 overlay-raw.img containing:
  1. MindTheGapps 14 (Phonesky / CH Play, GmsCore, GSF, permissions — without blocking SetupWizard)
  2. Official AOSP API 34 Wi-Fi HAL (wpa_supplicant, android.hardware.wifi-service, hostapd + transitive libs)
  3. Native RIL modem activation (ro.radio.noril=no, /vendor/etc/vintf/manifest/android.hardware.radio@1.1.xml, /dev/ah_modem hook)
  4. /system/etc/androidhub-mask.prop proof marker
Then streams overlay-raw.img back to L:\\AndroidHubData\\builder\\overlay-raw.img.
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

VM_PACK_DIR = Path(r"L:\AndroidHubData\vm-pack")
BUILDER_DIR = Path(r"L:\AndroidHubData\builder")
QEMU_EXE = VM_PACK_DIR / "qemu" / "qemu-system-x86_64.exe"
QEMU_IMG = VM_PACK_DIR / "qemu" / "qemu-img.exe"
BASE_IMG = BUILDER_DIR / "debian-12-base.qcow2"
WORK_IMG = BUILDER_DIR / "debian-ovl-work.qcow2"
VENDOR34_IMG = BUILDER_DIR / "vendor-api34.img"
ROOTFS_IMG = VM_PACK_DIR / "rootfs.img"
GAPPS_ZIP = BUILDER_DIR / "MindTheGapps-14.0.0-x86_64-20250330.zip"
HTTP_PORT = 28992
SERIAL_PORT = 28993

INNER_OVL_SH = r"""#!/usr/bin/env bash
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
HOST="http://10.0.2.2:28992"

echo "=== [AH-OVL 1/5] Preparing tools & mounting vendor-api34 + rootfs ==="
apt-get update -qq
apt-get install -y -qq e2fsprogs curl unzip binutils parted cloud-guest-utils
growpart /dev/vda 1 || true
resize2fs /dev/vda1 || true

mkdir -p /mnt/v34 /mnt/rf /root/ovl_tree/system/etc /root/ovl_tree/vendor/bin/hw /root/ovl_tree/vendor/lib64 /root/ovl_tree/vendor/etc/wifi /root/ovl_tree/vendor/etc/init /root/ovl_tree/vendor/etc/vintf/manifest /root/out

# Mount Redroid rootfs (/dev/vdc) read-only
mount -t ext4 -o ro /dev/vdc /mnt/rf

# Mount AOSP API 34 vendor.img (/dev/vdb — GPT partition 1 or raw ext4)
partprobe /dev/vdb 2>/dev/null || true
sleep 1
if [ -b /dev/vdb1 ]; then
  mount -o ro /dev/vdb1 /mnt/v34
else
  mount -o ro /dev/vdb /mnt/v34
fi
echo "[OK] Mounted /mnt/v34 and /mnt/rf:"
ls -la /mnt/v34/bin/hw/ | grep -iE "wifi|wpa|hostapd" || true

echo "=== [AH-OVL 2/5] Unpacking MindTheGapps 14 (CH Play + GMS + GSF) ==="
curl -fsSL "${HOST}/gapps.zip" -o /root/gapps.zip
mkdir -p /root/gapps_ext
unzip -q -o /root/gapps.zip -d /root/gapps_ext
cp -a /root/gapps_ext/system/. /root/ovl_tree/system/
# Remove SetupWizard so phones boot straight to homescreen with CH Play ready immediately!
rm -rf /root/ovl_tree/system/system_ext/priv-app/SetupWizard
rm -f /root/ovl_tree/system/product/overlay/GmsSetupWizardOverlay.apk
rm -rf /root/ovl_tree/system/addon.d
echo "[OK] Installed MindTheGapps 14:"
ls -la /root/ovl_tree/system/product/priv-app/Phonesky /root/ovl_tree/system/product/priv-app/GmsCore /root/ovl_tree/system/system_ext/priv-app/GoogleServicesFramework

echo "=== [AH-OVL 3/5] Extracting API 34 Wi-Fi HAL + Cuttlefish AIDL RIL + deps ==="
for b in wpa_supplicant android.hardware.wifi-service hostapd libgoldfish-rild; do
  if [ -f "/mnt/v34/bin/hw/$b" ]; then
    cp -a "/mnt/v34/bin/hw/$b" "/root/ovl_tree/vendor/bin/hw/$b"
    chmod 0755 "/root/ovl_tree/vendor/bin/hw/$b"
  fi
done
if [ -f /mnt/v34/lib64/libcuttlefish-ril-2.so ]; then
  cp -a /mnt/v34/lib64/libcuttlefish-ril-2.so /root/ovl_tree/vendor/lib64/libcuttlefish-ril-2.so
fi
if [ -d /mnt/v34/etc/wifi ]; then
  cp -a /mnt/v34/etc/wifi/. /root/ovl_tree/vendor/etc/wifi/
fi
for xml in android.hardware.wifi-service.xml android.hardware.wifi.supplicant.xml android.hardware.wifi.hostapd.xml; do
  [ -f "/mnt/v34/etc/vintf/manifest/$xml" ] && cp -a "/mnt/v34/etc/vintf/manifest/$xml" "/root/ovl_tree/vendor/etc/vintf/manifest/$xml"
done
# Copy exact wifi-service init rc from vendor-api34
if [ -f /mnt/v34/etc/init/android.hardware.wifi-service.rc ]; then
  cp -a /mnt/v34/etc/init/android.hardware.wifi-service.rc /root/ovl_tree/vendor/etc/init/android.hardware.wifi-service.rc
fi

# Recursively resolve NEEDED shared libraries from /mnt/v34/lib64 (+ /mnt/v34/lib64/hw) for Wi-Fi + Cuttlefish AIDL RIL
python3 - << 'PY_DEPS'
import os, re, shutil, subprocess

v34_dirs = ["/mnt/v34/lib64", "/mnt/v34/lib64/hw"]
rf_lib = "/mnt/rf/vendor/lib64"
rf_sys_lib = "/mnt/rf/system/lib64"
rf_vndk_lib = "/mnt/rf/system/apex/com.android.vndk.current/lib64"
out_lib = "/root/ovl_tree/vendor/lib64"
out_hw = "/root/ovl_tree/vendor/lib64/hw"
os.makedirs(out_hw, exist_ok=True)
llndk = {"libc.so", "libm.so", "libdl.so", "liblog.so", "libbinder_ndk.so", "libnativewindow.so", "libvndksupport.so"}

def find_v34(name):
    for d in v34_dirs:
        p = os.path.join(d, name)
        if os.path.isfile(p):
            return p
    return None

queue = [
    "/root/ovl_tree/vendor/bin/hw/wpa_supplicant",
    "/root/ovl_tree/vendor/bin/hw/android.hardware.wifi-service",
    "/root/ovl_tree/vendor/bin/hw/hostapd",
    "/root/ovl_tree/vendor/bin/hw/libgoldfish-rild",
    "/root/ovl_tree/vendor/lib64/libcuttlefish-ril-2.so",
]
# Force-copy API-34 libril / android.hardware.radio* / libcuttlefish* from vendor-api34 (including /lib64/hw/)
for d in v34_dirs:
    if not os.path.isdir(d):
        continue
    for name in os.listdir(d):
        if name.startswith(("libril", "android.hardware.radio", "libcuttlefish")):
            src = os.path.join(d, name)
            if os.path.isfile(src):
                dst = os.path.join(out_lib, name)
                shutil.copy2(src, dst)
                if d.endswith("/hw"):
                    shutil.copy2(src, os.path.join(out_hw, name))
                queue.append(dst)

seen = set()
copied = []
missing = []

while queue:
    target = queue.pop(0)
    if not os.path.exists(target):
        continue
    out = subprocess.check_output(["readelf", "-d", target], text=True, errors="ignore")
    for lib in re.findall(r"Shared library: \[([^\]]+)\]", out):
        if lib in seen or lib in llndk:
            continue
        seen.add(lib)
        dst = os.path.join(out_lib, lib)
        if os.path.exists(dst):
            continue
        if os.path.exists(os.path.join(rf_lib, lib)):
            continue
        if os.path.exists(os.path.join(rf_vndk_lib, lib)):
            continue
        src = find_v34(lib)
        if src:
            shutil.copy2(src, dst)
            copied.append(lib)
            queue.append(dst)
        elif not os.path.exists(os.path.join(rf_sys_lib, lib)):
            missing.append((os.path.basename(target), lib))
print(f"[OK] Copied {len(copied)} extra API-34 vendor libs:", sorted(copied))
if missing:
    print("[WARN] Unresolved NEEDED libs:", missing)
else:
    print("[OK] ZERO unresolved NEEDED shared libraries!")
PY_DEPS

# Create ah_wifi.rc (wpa_supplicant + data dirs + ensure wifi-service starts)
cat > /root/ovl_tree/vendor/etc/init/ah_wifi.rc << 'EOF_WIFI_RC'
on post-fs-data
    mkdir /data/vendor/wifi 0770 wifi wifi
    mkdir /data/vendor/wifi/wpa 0770 wifi wifi
    mkdir /data/vendor/wifi/wpa/sockets 0770 wifi wifi
    mkdir /data/vendor/wifi/hostapd 0770 wifi wifi
    mkdir /data/vendor/wifi/hostapd/sockets 0770 wifi wifi

service wpa_supplicant /vendor/bin/hw/wpa_supplicant -Dnl80211 -iwlan0 -c/vendor/etc/wifi/wpa_supplicant.conf -g@android:wpa_wlan0
    interface aidl android.hardware.wifi.supplicant.ISupplicant/default
    socket wpa_wlan0 dgram 660 wifi wifi
    group system wifi inet
    oneshot
    disabled
    user root
EOF_WIFI_RC
chmod 0644 /root/ovl_tree/vendor/etc/init/ah_wifi.rc

echo "=== [AH-OVL 4/5] Configuring Native Cuttlefish AIDL RIL Modem (SIM 1-4 bars) & LUKS Marker ==="
# Override /vendor/build.prop: flip ro.radio.noril=yes -> no and configure Cuttlefish AIDL RIL on /dev/ah_modem
cp -a /mnt/rf/vendor/build.prop /root/ovl_tree/vendor/build.prop
sed -i 's/^ro\.radio\.noril=yes/ro.radio.noril=no/' /root/ovl_tree/vendor/build.prop
cat >> /root/ovl_tree/vendor/build.prop << 'EOF_RIL_PROP'

# AndroidHub Native Cuttlefish AIDL RIL Modem + Wi-Fi
vendor.qemu.vport.modem=/dev/ah_modem
vendor.rild.libpath=/vendor/lib64/libcuttlefish-ril-2.so
vendor.rild.libargs=-d /dev/ah_modem
rild.libpath=/vendor/lib64/libcuttlefish-ril-2.so
rild.libargs=-d /dev/ah_modem
ro.telephony.default_network=9
telephony.lteOnCdmaDevice=0
EOF_RIL_PROP

# Extract exact API-34 AIDL/HIDL radio HAL declarations from /mnt/v34/etc/vintf/manifest.xml
python3 - << 'PY_VINTF'
import xml.etree.ElementTree as ET
src = "/mnt/v34/etc/vintf/manifest.xml"
tree = ET.parse(src)
root = tree.getroot()
radio_hals = []
for hal in root.findall("hal"):
    name_el = hal.find("name")
    if name_el is not None and name_el.text and name_el.text.startswith("android.hardware.radio"):
        radio_hals.append(ET.tostring(hal, encoding="unicode"))
out = '<manifest version="7.0" type="device">\n' + "\n".join(radio_hals) + "\n</manifest>\n"
with open("/root/ovl_tree/vendor/etc/vintf/manifest/android.hardware.radio-aidl.xml", "w") as f:
    f.write(out)
print(f"[OK] Wrote {len(radio_hals)} API-34 radio HAL entries to android.hardware.radio-aidl.xml")
print(out)
PY_VINTF
chmod 0644 /root/ovl_tree/vendor/etc/vintf/manifest/android.hardware.radio-aidl.xml

cat > /root/ovl_tree/vendor/bin/ah_setup_modem.sh << 'EOF_MODEM_SH'
#!/system/bin/sh
for d in /sys/class/virtio-ports/vport*; do
    [ -f "$d/name" ] || continue
    if [ "$(cat "$d/name" 2>/dev/null)" = "ah.modem" ]; then
        dev="/dev/$(basename "$d")"
        ln -sf "$dev" /dev/ah_modem
        chmod 0666 "$dev" /dev/ah_modem 2>/dev/null || true
        chown radio:radio "$dev" 2>/dev/null || true
        break
    fi
done
EOF_MODEM_SH
chmod 0755 /root/ovl_tree/vendor/bin/ah_setup_modem.sh

cat > /root/ovl_tree/vendor/etc/init/rild.rc << 'EOF_RILD_RC'
on post-fs
    exec - root root -- /system/bin/sh /vendor/bin/ah_setup_modem.sh

service vendor.ril-daemon /vendor/bin/hw/libgoldfish-rild -l /vendor/lib64/libcuttlefish-ril-2.so -- -d /dev/ah_modem
    class main
    user root
    group radio cache inet misc audio log readproc wakelock
    capabilities BLOCK_SUSPEND NET_ADMIN NET_RAW
EOF_RILD_RC
chmod 0644 /root/ovl_tree/vendor/etc/init/rild.rc

cat > /root/ovl_tree/system/etc/androidhub-mask.prop << 'EOF_OVL'
androidhub.luks.overlay=active
androidhub.mask.cipher=aes-256-xts-sha256
androidhub.mask.delivery=windows-named-pipe
androidhub.features=gapps14,wifi-hwsim,ril-modem,battery-sim
EOF_OVL
chmod 0644 /root/ovl_tree/system/etc/androidhub-mask.prop

echo "=== [AH-OVL 5/5] Building 640M ext4 overlay-raw.img & streaming to Windows ==="
du -sh /root/ovl_tree /root/ovl_tree/system /root/ovl_tree/vendor
OVL_MB=$(du -sm /root/ovl_tree | awk '{print $1}')
IMG_MB=$((OVL_MB + 128))
if [ "$IMG_MB" -lt 640 ]; then IMG_MB=640; fi
echo "Packing overlay-raw.img (${IMG_MB}M for ${OVL_MB}M content)..."
truncate -s "${IMG_MB}M" /root/out/overlay-raw.img
mkfs.ext4 -q -F -L AH_MASK -d /root/ovl_tree /root/out/overlay-raw.img
ls -lh /root/out/overlay-raw.img

gzip -1 -c /root/out/overlay-raw.img | curl -fsS -X PUT -T - "${HOST}/upload-gz/overlay-raw.img"
echo "=== AH_OVL_COMPLETE ==="
sync
poweroff -f || true
"""


class OvlHTTPHandler(http.server.BaseHTTPRequestHandler):
    def log_message(self, fmt, *args):
        print(f"[HTTP] {fmt % args}", flush=True)

    def do_GET(self):
        if self.path == "/inner_ovl.sh":
            data = INNER_OVL_SH.replace("\r\n", "\n").encode("utf-8")
            self.send_response(200)
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        elif self.path == "/gapps.zip":
            size = GAPPS_ZIP.stat().st_size
            self.send_response(200)
            self.send_header("Content-Length", str(size))
            self.end_headers()
            with open(GAPPS_ZIP, "rb") as f:
                shutil.copyfileobj(f, self.wfile, 2 * 1024 * 1024)
        else:
            self.send_response(404)
            self.end_headers()

    def do_PUT(self):
        if self.path != "/upload-gz/overlay-raw.img":
            self.send_response(404)
            self.end_headers()
            return
        out_path = BUILDER_DIR / "overlay-raw.img"
        gz_tmp = BUILDER_DIR / "overlay-raw.img.gz.tmp"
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

        print(f"[HOST] Received overlay-raw.img.gz ({gz_tmp.stat().st_size / 1048576:.1f} MB), decompressing...", flush=True)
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
    for req in (BASE_IMG, VENDOR34_IMG, ROOTFS_IMG, GAPPS_ZIP):
        if not req.exists():
            print(f"[ERR] Missing required input: {req}", file=sys.stderr)
            sys.exit(1)

    if WORK_IMG.exists():
        WORK_IMG.unlink()
    subprocess.run(
        [str(QEMU_IMG), "create", "-f", "qcow2", "-F", "qcow2", "-b", str(BASE_IMG), str(WORK_IMG), "12G"],
        check=True,
    )

    httpd = ThreadingHTTPServer(("127.0.0.1", HTTP_PORT), OvlHTTPHandler)
    threading.Thread(target=httpd.serve_forever, daemon=True).start()
    print(f"[HOST] Overlay HTTP bridge on 127.0.0.1:{HTTP_PORT}", flush=True)

    qemu_cmd = [
        str(QEMU_EXE),
        "-M", "q35",
        "-accel", "whpx",
        "-cpu", "IvyBridge,-tsc-deadline",
        "-smp", "4",
        "-m", "4096",
        "-drive", f"file={WORK_IMG},if=virtio,cache=writeback",
        "-drive", f"file={VENDOR34_IMG},if=virtio,format=raw,readonly=on",
        "-drive", f"file={ROOTFS_IMG},if=virtio,format=raw,readonly=on",
        "-netdev", "user,id=n0",
        "-device", "virtio-net-pci,netdev=n0",
        "-display", "none",
        "-serial", f"tcp:127.0.0.1:{SERIAL_PORT},server=on,wait=off",
        "-monitor", "none",
    ]
    print("[HOST] Booting Debian 12 Overlay Builder VM...", flush=True)
    proc = subprocess.Popen(qemu_cmd, stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)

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
        raise RuntimeError("Could not connect to overlay VM serial")

    buf = ""
    line_buf = ""
    logged_in = False
    started = False
    completed = False
    t0 = time.time()

    try:
        while time.time() - t0 < 600:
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
                if not logged_in and time.time() - t0 > 18:
                    sock.sendall(b"\n")
                continue

            if not logged_in and ("login:" in buf):
                sock.sendall(b"root\n")
                logged_in = True
                buf = ""
            elif logged_in and not started and ("root@" in buf or "# " in buf):
                sock.sendall(b"curl -fsSL http://10.0.2.2:28992/inner_ovl.sh -o /tmp/ovl.sh && chmod +x /tmp/ovl.sh && bash /tmp/ovl.sh\n")
                started = True
                buf = ""
            if "AH_OVL_COMPLETE" in buf:
                completed = True
                print("[HOST] Overlay built! Waiting for VM shutdown...", flush=True)
                break
    finally:
        try:
            sock.close()
        except Exception:
            pass
        try:
            proc.wait(timeout=20)
        except subprocess.TimeoutExpired:
            proc.kill()
        httpd.shutdown()
        WORK_IMG.unlink(missing_ok=True)

    if not completed:
        print("[ERR] Overlay build did not finish!", file=sys.stderr)
        sys.exit(1)
    print("[OK] L:\\AndroidHubData\\builder\\overlay-raw.img ready for LUKS encryption!", flush=True)


if __name__ == "__main__":
    main()
