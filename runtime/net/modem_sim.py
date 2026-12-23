import argparse
import json
import socket
import threading


def handle_client(conn: socket.socket, identity: dict) -> None:
    with conn:
        while True:
            data = conn.recv(1024)
            if not data:
                break
            cmd = data.decode("utf-8", errors="ignore").strip()
            if cmd == "AT+CFUN?":
                resp = "+CFUN: 1\r\nOK\r\n"
            elif cmd == "AT+CPIN?":
                resp = "+CPIN: READY\r\nOK\r\n"
            elif cmd == "AT+CICCID":
                resp = f"+CICCID: {identity.get('iccid', '8981100000000000001')}\r\nOK\r\n"
            elif cmd == "AT+CGSN":
                resp = f"{identity.get('imei', '353912100000001')}\r\nOK\r\n"
            elif cmd == "AT+COPS?":
                op = identity.get("operator_name", "NTT DOCOMO")
                resp = f'+COPS: 0,0,"{op}"\r\nOK\r\n'
            else:
                resp = "OK\r\n"
            conn.sendall(resp.encode("utf-8"))


def main() -> None:
    parser = argparse.ArgumentParser()
    parser.add_argument("--port", type=int, default=30000)
    parser.add_argument("--identity", default="")
    args = parser.parse_args()

    identity = {}
    if args.identity:
        with open(args.identity, "r", encoding="utf-8") as f:
            identity = json.load(f)

    srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("127.0.0.1", args.port))
    srv.listen(8)
    while True:
        conn, _ = srv.accept()
        threading.Thread(target=handle_client, args=(conn, identity), daemon=True).start()


if __name__ == "__main__":
    main()
