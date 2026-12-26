import argparse
import json
import random
import socket
import threading
import time

UNSET = 2147483647


class DynamicSignal:
    """Generates organic cellular signal levels oscillating naturally across 1-4 Android bars."""

    # Mapping Android 14 status-bar level (1..4) -> (gsm_asu, lte_rsrp_abs_dbm, wcdma_asu)
    # Exact Android 14 SignalThresholdInfo thresholds:
    #   GSM RSSI (dBm):  [-107, -103, -97, -89]  (dBm = -113 + 2 * asu)
    #   LTE RSRP (dBm):  [-128, -118, -108, -98] (Cuttlefish reports positive abs 44..140)
    #   WCDMA RSSI (dBm):[-115, -105, -95, -85]
    BAR_TABLE = {
        1: ((3, 4), (120, 125), (2, 4)),
        2: ((6, 7), (110, 116), (6, 8)),
        3: ((9, 11), (100, 106), (10, 13)),
        4: ((15, 25), (80, 94), (16, 25)),
    }

    def __init__(self) -> None:
        self._lock = threading.Lock()
        self.bars = random.randint(1, 4)
        self._apply_bar(self.bars)
        self.next_change = time.monotonic() + random.uniform(18.0, 42.0)

    def _apply_bar(self, bars: int) -> None:
        b = max(1, min(4, bars))
        (g_lo, g_hi), (r_lo, r_hi), (w_lo, w_hi) = self.BAR_TABLE[b]
        self.bars = b
        self.gsm_asu = random.randint(g_lo, g_hi)
        self.lte_rsrp = random.randint(r_lo, r_hi)
        self.wcdma_asu = random.randint(w_lo, w_hi)

    def step_if_due(self, force: bool = False) -> bool:
        with self._lock:
            now = time.monotonic()
            if not force and now < self.next_change:
                return False
            if random.random() < 0.72:
                step = random.choice([-1, 1])
                nxt = self.bars + step
                if nxt < 1:
                    nxt = 2
                elif nxt > 4:
                    nxt = 3
            else:
                nxt = random.randint(1, 4)
            self._apply_bar(nxt)
            self.next_change = now + random.uniform(18.0, 42.0)
            return True

    def format_cuttlefish_csq(self) -> str:
        self.step_if_due(False)
        with self._lock:
            # Exact 22-field AOSP Cuttlefish RIL_SignalStrength_v10 layout:
            # 0..1:   GSM(signalStrength_asu, bitErrorRate)
            # 2..3:   CDMA(dbm, ecio)
            # 4..6:   EVDO(dbm, ecio, snr)
            # 7..12:  LTE(signalStrength, rsrp_abs, rsrq, rssnr, cqi, ta)
            # 13:     TD-SCDMA(rscp)
            # 14..17: WCDMA(signalStrength, bitErrorRate, rscp, ecno)
            # 18..21: NR(ssRsrp, ssRsrq, ssSinr, csiRsrp)
            lte_rsrq = random.randint(7, 12)
            lte_rssnr = random.randint(60, 180)
            fields = [
                self.gsm_asu, 99,
                UNSET, UNSET,
                UNSET, UNSET, UNSET,
                self.gsm_asu, self.lte_rsrp, lte_rsrq, lte_rssnr, UNSET, UNSET,
                UNSET,
                self.wcdma_asu, 99, UNSET, UNSET,
                UNSET, UNSET, UNSET, UNSET,
            ]
            return "+CSQ: " + ",".join(str(x) for x in fields)


def swap_bcd_hex(digits: str) -> str:
    clean = "".join(c for c in digits if c.isdigit())
    if len(clean) % 2 == 1:
        clean += "F"
    out = []
    for i in range(0, len(clean), 2):
        out.append(clean[i + 1])
        out.append(clean[i])
    return "".join(out)


def encode_spn_hex(spn: str) -> str:
    raw = spn.encode("ascii", errors="ignore")[:16]
    padded = bytes([0x00]) + raw + bytes([0xFF] * (16 - len(raw)))
    return padded.hex().upper()


def encode_msisdn_record_hex(msisdn: str, rec_len: int = 28) -> str:
    """Encodes an MSISDN into a 3GPP TS 31.102 EF_MSISDN (0x6F40) linear-fixed record."""
    raw = msisdn.strip()
    ton_npi = 0x91 if raw.startswith("+") else 0x81
    digits = "".join(c for c in raw if c.isdigit())[:20]
    bcd_bytes = bytes.fromhex(swap_bcd_hex(digits))[:10] if digits else b""
    alpha_len = max(0, rec_len - 14)
    alpha = bytes([0xFF] * alpha_len)
    if not bcd_bytes:
        return (alpha + bytes([0xFF] * 14)).hex().upper()
    num_len = 1 + len(bcd_bytes)
    tail = (
        bytes([num_len, ton_npi])
        + bcd_bytes
        + bytes([0xFF] * (10 - len(bcd_bytes)))
        + bytes([0xFF, 0xFF])
    )
    return (alpha + tail).hex().upper()


def build_crsm_response(cmd: str, identity: dict) -> str:
    try:
        body = cmd.split("=", 1)[1]
        parts = [p.strip() for p in body.split(",")]
        crsm_cmd = int(parts[0])
        file_id = int(parts[1]) if len(parts) > 1 else 0
        p1 = int(parts[2]) if len(parts) > 2 else 0
    except Exception:
        return '+CRSM: 144,0,""\r\nOK\r\n'

    iccid = str(identity.get("iccid", "89811066615395180200"))
    mnc = str(identity.get("mnc", "10"))
    spn = str(identity.get("spn") or identity.get("operator_name") or "NTT DOCOMO")
    imsi = str(identity.get("imsi", "440106784849467"))
    msisdn = str(identity.get("msisdn", "+819012345678"))

    if crsm_cmd == 192:  # GET RESPONSE (USIM FCP TLV format starting with 0x62)
        if file_id == 0x2FE2:
            return '+CRSM: 144,0,"62178202412183022FE28A01058B032F06038002000A880110"\r\nOK\r\n'
        if file_id == 0x6FAD:
            return '+CRSM: 144,0,"62178202412183026FAD8A01058B036F060180020004880118"\r\nOK\r\n'
        if file_id == 0x6F46:
            return '+CRSM: 144,0,"62178202412183026F468A01058B036F060180020011880118"\r\nOK\r\n'
        if file_id == 0x6F07:
            return '+CRSM: 144,0,"62178202412183026F078A01058B036F060180020009880138"\r\nOK\r\n'
        if file_id == 0x6F38:
            return '+CRSM: 144,0,"62178202412183026F388A01058B036F060180020004880120"\r\nOK\r\n'
        if file_id == 0x6F40:  # EF_MSISDN linear-fixed (1 record x 28 bytes = 0x001C)
            return '+CRSM: 144,0,"621982054221001C0183026F408A01058B036F06018002001C8800"\r\nOK\r\n'
        # Return 6A82 (File not found) for optional/unsupported EFs instead of fake GSM headers
        return '+CRSM: 106,130,""\r\nOK\r\n'

    if crsm_cmd == 176:  # READ BINARY
        if file_id == 0x2FE2:
            bcd = swap_bcd_hex(iccid[:20].ljust(20, "0"))
            return f'+CRSM: 144,0,"{bcd}"\r\nOK\r\n'
        if file_id == 0x6FAD:
            mnc_len = 3 if len(mnc) == 3 else 2
            return f'+CRSM: 144,0,"0000000{mnc_len}"\r\nOK\r\n'
        if file_id == 0x6F46:
            return f'+CRSM: 144,0,"{encode_spn_hex(spn)}"\r\nOK\r\n'
        if file_id == 0x6F07:
            imsi_15 = "".join(c for c in imsi if c.isdigit())[:15].ljust(15, "0")
            raw_hex = "08" + swap_bcd_hex("9" + imsi_15)
            return f'+CRSM: 144,0,"{raw_hex}"\r\nOK\r\n'
        if file_id == 0x6F38:
            return '+CRSM: 144,0,"FF3FFFFF"\r\nOK\r\n'
        return '+CRSM: 144,0,"FFFFFFFF"\r\nOK\r\n'

    if crsm_cmd == 178:  # READ RECORD
        if file_id == 0x6F40 and p1 in (0, 1):
            return f'+CRSM: 144,0,"{encode_msisdn_record_hex(msisdn, 28)}"\r\nOK\r\n'
        return '+CRSM: 144,0,"FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFF"\r\nOK\r\n'

    return '+CRSM: 144,0,""\r\nOK\r\n'


def process_at_command(raw_line: str, identity: dict, signal: DynamicSignal, state: dict) -> str:
    cmd = raw_line.strip()
    if not cmd:
        return ""
    up = cmd.upper()

    mcc = str(identity.get("mcc", "440"))
    mnc = str(identity.get("mnc", "10"))
    numeric = f"{mcc}{mnc}"
    op = str(identity.get("operator_name", "NTT DOCOMO"))
    short_op = op.split()[0][:12] if op else "DOCOMO"
    imei = str(identity.get("imei", "352797218928345"))
    imsi = str(identity.get("imsi", f"{numeric}6784849467"))
    iccid = str(identity.get("iccid", f"89{numeric}6661539518020"))
    baseband = str(identity.get("baseband", "A526BXXS8GXE1"))
    soc_model = str(identity.get("soc_model", "SM7225"))
    lac = str(identity.get("lac", "0754"))
    cid = str(identity.get("cell_id", "0A5C3618"))

    if "+COPS=3,0" in up and "+COPS?" in up:
        return (
            f'+COPS: 0,0,"{op}",7\r\n'
            f'+COPS: 0,1,"{short_op}",7\r\n'
            f'+COPS: 0,2,"{numeric}",7\r\n'
            "OK\r\n"
        )

    if up in ("AT", "ATE0", "ATE1", "ATQ0", "ATV1", "AT+CMEE=1", "AT+CMEE=2", "AT+CMGF=0", "AT+CMUT=0", "AT+CMOD=0"):
        return "OK\r\n"
    if up.startswith("AT+CFUN="):
        state["cfun"] = 0 if "=0" in up else 1
        return "OK\r\n"
    if up == "AT+CFUN?":
        return f"+CFUN: {state.get('cfun', 1)}\r\nOK\r\n"
    if up == "AT+CPIN?":
        return "+CPIN: READY\r\nOK\r\n"
    if up.startswith("AT+CPINR"):
        return "+CPINR: SIM PIN,3,3\r\nOK\r\n"
    if up == "AT+CIMI":
        return f"{imsi}\r\nOK\r\n"
    if up in ("AT+CGSN", "AT+GSN"):
        return f"{imei}\r\nOK\r\n"
    if up == "AT+CICCID":
        return f"{iccid}\r\nOK\r\n"
    if up in ("AT+CGMR", "AT+GMR"):
        return f"{baseband}\r\nOK\r\n"
    if up in ("AT+CGMI", "AT+GMI"):
        return "Qualcomm Incorporated\r\nOK\r\n"
    if up in ("AT+CGMM", "AT+GMM"):
        return f"{soc_model}\r\nOK\r\n"
    if up == "AT+CSQ":
        return f"{signal.format_cuttlefish_csq()}\r\nOK\r\n"
    if up == "AT+CREG?":
        return f'+CREG: 2,1,"{lac}","{cid}",7\r\nOK\r\n'
    if up == "AT+CGREG?":
        return f'+CGREG: 2,1,"{lac}","{cid}",7\r\nOK\r\n'
    if up == "AT+CEREG?":
        return f'+CEREG: 2,1,"{lac}","{cid}",7\r\nOK\r\n'
    if up.startswith(("AT+CREG=", "AT+CGREG=", "AT+CEREG=")):
        return "OK\r\n"
    if up == "AT+COPS?":
        fmt = state.get("cops_fmt", 0)
        val = numeric if fmt == 2 else (short_op if fmt == 1 else op)
        return f'+COPS: 0,{fmt},"{val}",7\r\nOK\r\n'
    if up == "AT+COPS=?":
        return f'+COPS: (2,"{op}","{short_op}","{numeric}",7),,(0,1,2,3,4),(0,1,2)\r\nOK\r\n'
    if up.startswith("AT+COPS=3,"):
        try:
            state["cops_fmt"] = int(up.split(",")[1].split(";")[0])
        except Exception:
            state["cops_fmt"] = 0
        return "OK\r\n"
    if up.startswith("AT+CRSM="):
        return build_crsm_response(cmd, identity)
    if up.startswith("AT+CSIM="):
        return '+CSIM: 4,"9000"\r\nOK\r\n'
    if up.startswith("AT+CGLA="):
        return '+CGLA: 4,"9000"\r\nOK\r\n'
    if up == "AT+CGACT?":
        return "+CGACT: 1,1\r\nOK\r\n"
    if up == "AT+CGDCONT?":
        return '+CGDCONT: 1,"IP","internet","10.0.2.15",0,0\r\nOK\r\n'
    if up.startswith("AT+CGCONTRDP"):
        return '+CGCONTRDP: 1,5,"internet","10.0.2.15.255.255.255.0","10.0.2.2","8.8.8.8","1.1.1.1"\r\nOK\r\n'
    if up in ("AT+CGPADDR=1", "AT+CGPADDR"):
        return '+CGPADDR: 1,"10.0.2.15"\r\nOK\r\n'
    if up == "AT+CLCC":
        return "OK\r\n"
    if up.startswith("AT+CLCK="):
        if ",2," in up or up.endswith(",2"):
            return "+CLCK: 0\r\nOK\r\n"
        return "OK\r\n"
    if up == "AT+CCSS?":
        return "+CCSS: 1\r\nOK\r\n"
    if up == "AT+WSOS?":
        return "+WSOS: 0\r\nOK\r\n"
    if up == "AT+WRMP?":
        return "+WRMP: 0\r\nOK\r\n"
    if up == "AT+CUSATD?":
        return "+CUSATD: 0\r\nOK\r\n"
    if up == "AT+CSCA?":
        return '+CSCA: "+81903101652",145\r\nOK\r\n'
    if up == "AT+CLIR?":
        return "+CLIR: 0,1\r\nOK\r\n"
    if up.startswith("AT+CCWA=") and (",2" in up):
        return "+CCWA: 0,1\r\nOK\r\n"
    if up == "AT+CTEC?":
        return "+CTEC: 4\r\nOK\r\n"
    if up == "AT+CTEC=?":
        return "+CTEC: 0,1,2,3,4,7\r\nOK\r\n"
    if up == "AT+CNUM":
        msisdn = str(identity.get("msisdn", "+819012345678"))
        return f'+CNUM: "Line 1","{msisdn}",145\r\nOK\r\n'
    return "OK\r\n"


def handle_client(conn: socket.socket, identity: dict, signal: DynamicSignal) -> None:
    state = {"cfun": 1, "cops_fmt": 0}
    send_lock = threading.Lock()
    stop_evt = threading.Event()

    def push_unsolicited_csq() -> None:
        # Push initial registration + +CSQ quickly after connect, then update dynamically across 1-4 bars
        time.sleep(0.8)
        lac = str(identity.get("lac", "0754"))
        cid = str(identity.get("cell_id", "0A5C3618"))
        reg_burst = (
            f'\r\n+CREG: 1,"{lac}","{cid}",7\r\n'
            f'\r\n+CGREG: 1,"{lac}","{cid}",7\r\n'
            f'\r\n+CEREG: 1,"{lac}","{cid}",7\r\n'
            f'\r\n{signal.format_cuttlefish_csq()}\r\n'
        ).encode("utf-8")
        with send_lock:
            try:
                conn.sendall(reg_burst)
            except OSError:
                return
        first = True
        while not stop_evt.is_set():
            if first or signal.step_if_due(False):
                first = False
                line = f"\r\n{signal.format_cuttlefish_csq()}\r\n".encode("utf-8")
                with send_lock:
                    try:
                        conn.sendall(line)
                    except OSError:
                        return
            stop_evt.wait(5.0)

    threading.Thread(target=push_unsolicited_csq, daemon=True).start()

    buf = ""
    try:
        with conn:
            while True:
                try:
                    data = conn.recv(2048)
                except OSError:
                    break
                if not data:
                    break
                buf += data.decode("utf-8", errors="ignore")
                while "\r" in buf or "\n" in buf:
                    idx_r = buf.find("\r")
                    idx_n = buf.find("\n")
                    idxs = [i for i in (idx_r, idx_n) if i != -1]
                    cut = min(idxs)
                    line = buf[:cut]
                    buf = buf[cut + 1 :]
                    if not line.strip():
                        continue
                    resp = process_at_command(line, identity, signal, state)
                    if resp:
                        with send_lock:
                            try:
                                conn.sendall(resp.encode("utf-8"))
                            except OSError:
                                return
    finally:
        stop_evt.set()


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--port", type=int, default=30000)
    parser.add_argument("--identity", default="")
    args = parser.parse_args()

    identity = {}
    if args.identity:
        try:
            with open(args.identity, "r", encoding="utf-8") as f:
                identity = json.load(f)
        except Exception:
            identity = {}

    signal = DynamicSignal()
    srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("127.0.0.1", args.port))
    srv.listen(8)
    while True:
        conn, _ = srv.accept()
        threading.Thread(target=handle_client, args=(conn, identity, signal), daemon=True).start()


if __name__ == "__main__":
    main()
