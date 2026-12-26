use crate::{adb, phone_frame, qemu_runner};
use rand::Rng;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TouchDeviceCaps {
    pub event_path: String,
    pub max_x: i32,
    pub max_y: i32,
    pub screen_w: i32,
    pub screen_h: i32,
    pub has_pressure: bool,
    pub has_touch_major: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct BezierPoint {
    pub x: f64,
    pub y: f64,
    pub pressure: i32,
    pub major: i32,
    pub minor: i32,
    pub delay_ms: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct TouchFrame {
    pub delay_us: u64,
    pub events: Vec<[i32; 3]>,
}

#[derive(Debug, Clone, Serialize)]
pub struct TouchScript {
    pub device: String,
    pub frames: Vec<TouchFrame>,
}

/// Evaluates a cubic Bezier curve at parameter t in [0.0, 1.0].
pub fn cubic_bezier(p0: (f64, f64), p1: (f64, f64), p2: (f64, f64), p3: (f64, f64), t: f64) -> (f64, f64) {
    let u = 1.0 - t;
    let tt = t * t;
    let uu = u * u;
    let uuu = uu * u;
    let ttt = tt * t;
    let x = uuu * p0.0 + 3.0 * uu * t * p1.0 + 3.0 * u * tt * p2.0 + ttt * p3.0;
    let y = uuu * p0.1 + 3.0 * uu * t * p1.1 + 3.0 * u * tt * p2.1 + ttt * p3.1;
    (x, y)
}

/// Smoothstep ease-in-out S-curve for natural thumb acceleration & deceleration.
pub fn smoothstep(t: f64) -> f64 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Generates realistic human swipe trajectory points with cubic Bezier curvature,
/// S-curve velocity, bell-curve finger pressure, and micro-jitter.
pub fn generate_human_swipe_points(
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    duration_ms: u32,
) -> Vec<BezierPoint> {
    let mut rng = rand::rng();
    let dur = duration_ms.clamp(80, 4000);
    // Native evdev engine handles smooth 60-120Hz trajectories with zero fork overhead
    let steps = ((dur / 12) as usize).clamp(12, 96);
    let step_ms = (dur / (steps as u32)).max(8);

    let dx = (x2 - x1) as f64;
    let dy = (y2 - y1) as f64;
    let dist = (dx * dx + dy * dy).sqrt().max(1.0);
    let nx = -dy / dist;
    let ny = dx / dist;
    let arc_mag = (dist * rng.random_range(0.04..0.14)).clamp(8.0, 95.0);
    let arc_sign = if rng.random_bool(0.5) { 1.0 } else { -1.0 };

    let p0 = (
        x1 as f64 + rng.random_range(-3.0..3.0),
        y1 as f64 + rng.random_range(-3.0..3.0),
    );
    let p3 = (
        x2 as f64 + rng.random_range(-4.0..4.0),
        y2 as f64 + rng.random_range(-4.0..4.0),
    );
    let p1 = (
        p0.0 + dx * rng.random_range(0.25..0.38) + nx * arc_mag * arc_sign,
        p0.1 + dy * rng.random_range(0.25..0.38) + ny * arc_mag * arc_sign,
    );
    let p2 = (
        p0.0 + dx * rng.random_range(0.62..0.78) + nx * arc_mag * arc_sign * 0.65,
        p0.1 + dy * rng.random_range(0.62..0.78) + ny * arc_mag * arc_sign * 0.65,
    );

    let base_major = rng.random_range(9..=14);
    let base_minor = (base_major - rng.random_range(2..=4)).max(5);
    let peak_pressure = rng.random_range(420..=620);

    let mut pts = Vec::with_capacity(steps + 1);
    for i in 0..=steps {
        let raw_t = (i as f64) / (steps as f64);
        let eased_t = smoothstep(raw_t);
        let (mut bx, mut by) = cubic_bezier(p0, p1, p2, p3, eased_t);
        if i > 0 && i < steps {
            bx += rng.random_range(-1.6..1.6);
            by += rng.random_range(-1.6..1.6);
        }
        let bell = (std::f64::consts::PI * raw_t).sin().max(0.25);
        let pressure = ((peak_pressure as f64) * bell) as i32;
        let major = (base_major as f64 * (0.85 + 0.3 * bell)) as i32;
        let minor = (base_minor as f64 * (0.85 + 0.3 * bell)) as i32;
        let jitter_ms = rng.random_range(0..=4);
        pts.push(BezierPoint {
            x: bx.max(0.0),
            y: by.max(0.0),
            pressure,
            major,
            minor,
            delay_ms: step_ms + jitter_ms,
        });
    }
    pts
}

/// Auto-detects the kernel Multi-Touch Protocol B input device (e.g. `/dev/input/event2`) and screen size.
pub fn detect_touch_device(serial: &str) -> Result<TouchDeviceCaps, String> {
    let raw = adb::adb_shell_timeout(
        serial,
        &[
            "sh",
            "-c",
            "wm size | tail -n 1; echo '---DEV---'; getevent -lp",
        ],
        10,
    )?;

    let mut screen_w = 1220;
    let mut screen_h = 2712;
    let mut current_dev = String::new();
    let mut best_dev = String::new();
    let mut max_x = 32767;
    let mut max_y = 32767;
    let mut cur_max_x = 0;
    let mut cur_max_y = 0;
    let mut cur_has_pressure = false;
    let mut cur_has_major = false;
    let mut best_pressure = false;
    let mut best_major = false;

    for line in raw.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("Physical size:") {
            if let Some((w, h)) = rest.trim().split_once('x') {
                screen_w = w.trim().parse().unwrap_or(1220);
                screen_h = h.trim().parse().unwrap_or(2712);
            }
        } else if let Some(rest) = trimmed.strip_prefix("add device ") {
            if !current_dev.is_empty() && cur_max_x > 0 && cur_max_y > 0 && best_dev.is_empty() {
                best_dev = current_dev.clone();
                max_x = cur_max_x;
                max_y = cur_max_y;
                best_pressure = cur_has_pressure;
                best_major = cur_has_major;
            }
            if let Some((_, dev_path)) = rest.split_once(':') {
                current_dev = dev_path.trim().to_string();
                cur_max_x = 0;
                cur_max_y = 0;
                cur_has_pressure = false;
                cur_has_major = false;
            }
        } else if trimmed.starts_with("ABS_MT_POSITION_X") {
            if let Some(v) = extract_evdev_max(trimmed) {
                cur_max_x = v;
            }
        } else if trimmed.starts_with("ABS_MT_POSITION_Y") {
            if let Some(v) = extract_evdev_max(trimmed) {
                cur_max_y = v;
            }
        } else if trimmed.starts_with("ABS_MT_PRESSURE") {
            cur_has_pressure = true;
        } else if trimmed.starts_with("ABS_MT_TOUCH_MAJOR") {
            cur_has_major = true;
        }
    }
    if !current_dev.is_empty() && cur_max_x > 0 && cur_max_y > 0 && best_dev.is_empty() {
        best_dev = current_dev;
        max_x = cur_max_x;
        max_y = cur_max_y;
        best_pressure = cur_has_pressure;
        best_major = cur_has_major;
    }

    if best_dev.is_empty() {
        return Err("Không tìm thấy thiết bị cảm ứng evdev Multi-Touch".into());
    }

    Ok(TouchDeviceCaps {
        event_path: best_dev,
        max_x,
        max_y,
        screen_w,
        screen_h,
        has_pressure: best_pressure,
        has_touch_major: best_major,
    })
}

fn extract_evdev_max(line: &str) -> Option<i32> {
    let pos = line.find("max ")?;
    let tail = &line[pos + 4..];
    let num_str: String = tail.chars().take_while(|c| c.is_ascii_digit()).collect();
    num_str.parse().ok()
}

fn map_to_evdev(val: f64, screen_max: i32, evdev_max: i32) -> i32 {
    if screen_max <= 0 {
        return 0;
    }
    let ratio = (val / (screen_max as f64)).clamp(0.0, 1.0);
    (ratio * (evdev_max as f64)).round() as i32
}

fn find_local_ah_touch_bin(arch: &str) -> Option<PathBuf> {
    let bin_name = if arch.contains("aarch64") || arch.contains("arm64") {
        "ah-touch-arm64"
    } else {
        "ah-touch-x86_64"
    };
    let candidates = [
        PathBuf::from(r"L:\AndroidHubData\bin").join(bin_name),
        PathBuf::from(r"F:\AndroidHubData\bin").join(bin_name),
    ];
    candidates.into_iter().find(|p| p.exists())
}

fn ensure_ah_touch_deployed(serial: &str) -> Result<(), String> {
    if let Ok(out) = adb::adb_shell_timeout(
        serial,
        &["sh", "-c", "test -x /data/local/tmp/ah-touch && echo READY"],
        4,
    ) {
        if out.trim() == "READY" {
            return Ok(());
        }
    }
    let arch = adb::adb_shell_timeout(serial, &["uname", "-m"], 5).unwrap_or_else(|_| "x86_64".into());
    let local_bin = find_local_ah_touch_bin(arch.trim())
        .ok_or_else(|| "Chưa có binary ah-touch trong L:\\AndroidHubData\\bin".to_string())?;
    let adb_bin = adb::find_adb()?;
    let mut push = adb::hidden_command(&adb_bin);
    push.args([
        "-s",
        serial,
        "push",
        &local_bin.to_string_lossy(),
        "/data/local/tmp/ah-touch",
    ]);
    let out = adb::run_command_with_timeout(&mut push, 12)?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    adb::adb_shell_timeout(serial, &["chmod", "755", "/data/local/tmp/ah-touch"], 5)?;
    Ok(())
}

/// Primary engine: pipes compact JSON frames straight into our static native Linux `ah-touch` binary
/// which writes 24-byte `struct input_event` frames directly into `/dev/input/eventN` (zero forks!).
fn run_native_evdev_frames(serial: &str, dev: &str, frames: &[TouchFrame]) -> Result<(), String> {
    ensure_ah_touch_deployed(serial)?;
    let payload = TouchScript {
        device: dev.to_string(),
        frames: frames.to_vec(),
    };
    let json_bytes = serde_json::to_vec(&payload).map_err(|e| e.to_string())?;
    let total_ms: u64 = frames.iter().map(|f| f.delay_us).sum::<u64>() / 1000;
    let timeout_secs = (total_ms / 1000 + 12).clamp(12, 35);

    let adb_bin = adb::find_adb()?;
    let mut cmd = adb::hidden_command(&adb_bin);
    cmd.args(["-s", serial, "shell", "/data/local/tmp/ah-touch"]);
    let out = adb::run_command_with_stdin_timeout(&mut cmd, &json_bytes, timeout_secs)?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(if err.is_empty() {
            format!("ah-touch exited with {}", out.status)
        } else {
            err
        });
    }
    Ok(())
}

/// Renders structured `TouchFrame` list into a fallback `sendevent` shell script if `ah-touch` is unavailable.
pub fn render_sendevent_script(dev: &str, frames: &[TouchFrame]) -> String {
    let mut s = format!("#!/system/bin/sh\nD={dev}\n");
    for frame in frames {
        if frame.delay_us > 0 {
            s.push_str(&format!("sleep {:.3}\n", (frame.delay_us as f64) / 1_000_000.0));
        }
        for ev in &frame.events {
            s.push_str(&format!("sendevent $D {} {} {}\n", ev[0], ev[1], ev[2]));
        }
    }
    s
}

fn run_sendevent_fallback(serial: &str, data_root: &Path, dev: &str, frames: &[TouchFrame]) -> Result<(), String> {
    let script_body = render_sendevent_script(dev, frames);
    let adb_bin = adb::find_adb()?;
    let tmp_dir = data_root.join("locks");
    let _ = std::fs::create_dir_all(&tmp_dir);
    let local_sh = tmp_dir.join(format!("touch_{}.sh", uuid::Uuid::new_v4().simple()));
    std::fs::write(&local_sh, script_body).map_err(|e| e.to_string())?;

    let remote_sh = format!("/data/local/tmp/ah_t_{}.sh", uuid::Uuid::new_v4().simple());
    let mut push = adb::hidden_command(&adb_bin);
    push.args(["-s", serial, "push", &local_sh.to_string_lossy(), &remote_sh]);
    let push_res = adb::run_command_with_timeout(&mut push, 8);
    let _ = std::fs::remove_file(&local_sh);
    push_res?;

    let total_ms: u64 = frames.iter().map(|f| f.delay_us).sum::<u64>() / 1000;
    let timeout_secs = (total_ms / 1000 + 20).clamp(15, 45);
    let run_res = adb::adb_shell_timeout(serial, &["sh", &remote_sh], timeout_secs);
    let _ = adb::adb_shell_timeout(serial, &["rm", "-f", &remote_sh], 5);
    run_res.map(|_| ())
}

fn execute_evdev_frames(
    serial: &str,
    data_root: &Path,
    dev: &str,
    frames: &[TouchFrame],
) -> Result<&'static str, String> {
    if run_native_evdev_frames(serial, dev, frames).is_ok() {
        return Ok("evdev-native");
    }
    run_sendevent_fallback(serial, data_root, dev, frames)?;
    Ok("evdev-sendevent")
}

/// Maps pixel coordinate `(val / screen_max)` into QEMU `virtio-tablet` absolute range `[0, 32767]`.
pub fn map_to_qmp_abs(val: f64, screen_max: i32) -> i32 {
    map_to_evdev(val, screen_max, 32767)
}

/// Builds a QEMU QMP `input-send-event` JSON command for host-side `virtio-tablet` injection (zero guest root!).
/// Leaving `device` as `None` lets QEMU route natively to the active `virtio-tablet-pci` backend across QEMU 2.6–10.x.
pub fn build_qmp_input_command(device: Option<&str>, x_abs: i32, y_abs: i32, btn_down: Option<bool>) -> Value {
    let mut events = vec![
        json!({ "type": "abs", "data": { "axis": "x", "value": x_abs.clamp(0, 32767) } }),
        json!({ "type": "abs", "data": { "axis": "y", "value": y_abs.clamp(0, 32767) } }),
    ];
    if let Some(down) = btn_down {
        events.push(json!({ "type": "btn", "data": { "down": down, "button": "left" } }));
    }
    let mut arguments = json!({ "events": events });
    if let Some(dev) = device {
        arguments["device"] = json!(dev);
    }
    json!({
        "execute": "input-send-event",
        "arguments": arguments,
    })
}

fn qmp_port_from_serial(serial: &str) -> Option<u16> {
    let (host, port_s) = serial.trim().rsplit_once(':')?;
    if host != "127.0.0.1" && !host.eq_ignore_ascii_case("localhost") {
        return None;
    }
    let adb_port: u16 = port_s.parse().ok()?;
    if (6300..=6499).contains(&adb_port) {
        Some(qemu_runner::default_qmp_port_for_adb(adb_port))
    } else {
        None
    }
}

fn query_screen_size_fast(serial: &str) -> (i32, i32) {
    if let Ok(raw) = adb::adb_shell_timeout(serial, &["wm", "size"], 4) {
        for line in raw.lines().rev() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed
                .strip_prefix("Override size:")
                .or_else(|| trimmed.strip_prefix("Physical size:"))
            {
                if let Some((w_s, h_s)) = rest.trim().split_once('x') {
                    if let (Ok(w), Ok(h)) = (w_s.trim().parse::<i32>(), h_s.trim().parse::<i32>()) {
                        if w > 100 && h > 100 {
                            return (w, h);
                        }
                    }
                }
            }
        }
    }
    (1220, 2712)
}

struct QmpClient {
    writer: TcpStream,
    reader: BufReader<TcpStream>,
}

impl QmpClient {
    fn connect(port: u16) -> Result<Self, String> {
        let addr = format!("127.0.0.1:{port}")
            .parse()
            .map_err(|_| "Port QMP không hợp lệ".to_string())?;
        let stream = TcpStream::connect_timeout(&addr, Duration::from_millis(350))
            .map_err(|e| format!("Không kết nối được QMP :{port}: {e}"))?;
        let _ = stream.set_read_timeout(Some(Duration::from_secs(2)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(2)));
        let reader_stream = stream.try_clone().map_err(|e| e.to_string())?;
        let mut client = Self {
            writer: stream,
            reader: BufReader::new(reader_stream),
        };
        // Read QMP greeting line
        let mut line = String::new();
        client
            .reader
            .read_line(&mut line)
            .map_err(|e| format!("QMP greeting lỗi: {e}"))?;
        // Enter command mode
        client.exec(&json!({ "execute": "qmp_capabilities" }))?;
        Ok(client)
    }

    fn exec(&mut self, cmd: &Value) -> Result<(), String> {
        let payload = format!("{}\r\n", cmd);
        self.writer
            .write_all(payload.as_bytes())
            .map_err(|e| format!("QMP gửi lỗi: {e}"))?;
        // Read response lines until we see `return` or `error` (skipping async `event` notifications)
        for _ in 0..8 {
            let mut line = String::new();
            let n = self
                .reader
                .read_line(&mut line)
                .map_err(|e| format!("QMP đọc lỗi: {e}"))?;
            if n == 0 {
                return Err("QMP đóng kết nối".into());
            }
            if let Ok(v) = serde_json::from_str::<Value>(&line) {
                if v.get("return").is_some() {
                    return Ok(());
                }
                if let Some(err) = v.get("error") {
                    return Err(format!("QMP error: {err}"));
                }
            }
        }
        Ok(())
    }
}

fn try_qmp_human_tap(serial: &str, x: i32, y: i32) -> Option<String> {
    let port = qmp_port_from_serial(serial)?;
    let mut qmp = QmpClient::connect(port).ok()?;
    let (sw, sh) = query_screen_size_fast(serial);
    let mut rng = rand::rng();
    let jx = (x as f64) + rng.random_range(-3.0..3.0);
    let jy = (y as f64) + rng.random_range(-3.0..3.0);
    let ax1 = map_to_qmp_abs(jx, sw);
    let ay1 = map_to_qmp_abs(jy, sh);
    let ax2 = map_to_qmp_abs(jx + rng.random_range(-1.5..1.5), sw);
    let ay2 = map_to_qmp_abs(jy + rng.random_range(-1.5..1.5), sh);
    let hold_ms = rng.random_range(65..=135u64);

    qmp.exec(&build_qmp_input_command(None, ax1, ay1, Some(true)))
        .ok()?;
    std::thread::sleep(Duration::from_millis((hold_ms * 55) / 100));
    qmp.exec(&build_qmp_input_command(None, ax2, ay2, None))
        .ok()?;
    std::thread::sleep(Duration::from_millis((hold_ms * 45) / 100));
    qmp.exec(&build_qmp_input_command(None, ax2, ay2, Some(false)))
        .ok()?;
    Some(format!("qmp-virtio-input (127.0.0.1:{port})"))
}

fn try_qmp_human_swipe(
    serial: &str,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    duration_ms: u32,
) -> Option<String> {
    let port = qmp_port_from_serial(serial)?;
    let mut qmp = QmpClient::connect(port).ok()?;
    let (sw, sh) = query_screen_size_fast(serial);
    let pts = generate_human_swipe_points(x1, y1, x2, y2, duration_ms);

    for (idx, pt) in pts.iter().enumerate() {
        let ax = map_to_qmp_abs(pt.x, sw);
        let ay = map_to_qmp_abs(pt.y, sh);
        let btn = if idx == 0 { Some(true) } else { None };
        qmp.exec(&build_qmp_input_command(None, ax, ay, btn))
            .ok()?;
        std::thread::sleep(Duration::from_millis(pt.delay_ms as u64));
    }
    if let Some(last) = pts.last() {
        let ax = map_to_qmp_abs(last.x, sw);
        let ay = map_to_qmp_abs(last.y, sh);
        qmp.exec(&build_qmp_input_command(None, ax, ay, Some(false)))
            .ok()?;
    }
    Some(format!("qmp-virtio-input-bezier (127.0.0.1:{port}, {} pts)", pts.len()))
}

fn try_qmp_human_long_press(serial: &str, x: i32, y: i32, hold_ms: u32) -> Option<String> {
    let port = qmp_port_from_serial(serial)?;
    let mut qmp = QmpClient::connect(port).ok()?;
    let (sw, sh) = query_screen_size_fast(serial);
    let dur = hold_ms.clamp(400, 5000);
    let steps = (dur / 120).clamp(4, 32);
    let step_ms = (dur as u64) / (steps as u64);
    let mut rng = rand::rng();

    let mut last_x = map_to_qmp_abs(x as f64, sw);
    let mut last_y = map_to_qmp_abs(y as f64, sh);
    for i in 0..=steps {
        let jx = (x as f64) + rng.random_range(-1.4..1.4);
        let jy = (y as f64) + rng.random_range(-1.4..1.4);
        last_x = map_to_qmp_abs(jx, sw);
        last_y = map_to_qmp_abs(jy, sh);
        let btn = if i == 0 { Some(true) } else { None };
        qmp.exec(&build_qmp_input_command(None, last_x, last_y, btn))
            .ok()?;
        std::thread::sleep(Duration::from_millis(step_ms));
    }
    qmp.exec(&build_qmp_input_command(None, last_x, last_y, Some(false)))
        .ok()?;
    Some(format!("qmp-virtio-input-longpress (127.0.0.1:{port}, {dur}ms)"))
}

fn try_ah_touchd_tap(serial: &str, x: i32, y: i32) -> Option<String> {
    let port = phone_frame::touch_port_from_serial(serial)?;
    let (sw, sh) = query_screen_size_fast(serial);
    let nx = phone_frame::map_to_touch_4095(x as f64, sw);
    let ny = phone_frame::map_to_touch_4095(y as f64, sh);
    let hold_ms: u32 = rand::rng().random_range(68..=128);
    phone_frame::send_touch_line(port, &format!("T {nx} {ny} {hold_ms}")).ok()?;
    std::thread::sleep(Duration::from_millis((hold_ms as u64) + 25));
    Some(format!("ah-touchd-uinput (127.0.0.1:{port}, sec_touchscreen)"))
}

fn try_ah_touchd_swipe(
    serial: &str,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    duration_ms: u32,
) -> Option<String> {
    let port = phone_frame::touch_port_from_serial(serial)?;
    let (sw, sh) = query_screen_size_fast(serial);
    let nx1 = phone_frame::map_to_touch_4095(x1 as f64, sw);
    let ny1 = phone_frame::map_to_touch_4095(y1 as f64, sh);
    let nx2 = phone_frame::map_to_touch_4095(x2 as f64, sw);
    let ny2 = phone_frame::map_to_touch_4095(y2 as f64, sh);
    let dur = duration_ms.clamp(80, 3500);
    phone_frame::send_touch_line(port, &format!("S {nx1} {ny1} {nx2} {ny2} {dur}")).ok()?;
    std::thread::sleep(Duration::from_millis((dur as u64) + 35));
    Some(format!("ah-touchd-bezier (127.0.0.1:{port}, sec_touchscreen, {dur}ms)"))
}

fn try_ah_touchd_long_press(serial: &str, x: i32, y: i32, hold_ms: u32) -> Option<String> {
    let port = phone_frame::touch_port_from_serial(serial)?;
    let (sw, sh) = query_screen_size_fast(serial);
    let nx = phone_frame::map_to_touch_4095(x as f64, sw);
    let ny = phone_frame::map_to_touch_4095(y as f64, sh);
    let dur = hold_ms.clamp(400, 5000);
    phone_frame::send_touch_line(port, &format!("T {nx} {ny} {dur}")).ok()?;
    std::thread::sleep(Duration::from_millis((dur as u64) + 35));
    Some(format!("ah-touchd-longpress (127.0.0.1:{port}, {dur}ms)"))
}

fn try_ah_touchd_pinch(
    serial: &str,
    cx: i32,
    cy: i32,
    start_dist: i32,
    end_dist: i32,
    duration_ms: u32,
) -> Option<String> {
    let port = phone_frame::touch_port_from_serial(serial)?;
    let (sw, sh) = query_screen_size_fast(serial);
    let ncx = phone_frame::map_to_touch_4095(cx as f64, sw);
    let ncy = phone_frame::map_to_touch_4095(cy as f64, sh);
    let avg_dim = ((sw + sh) / 2).max(1);
    let r1 = phone_frame::map_to_touch_4095((start_dist as f64) * 0.5, avg_dim);
    let r2 = phone_frame::map_to_touch_4095((end_dist as f64) * 0.5, avg_dim);
    let dur = duration_ms.clamp(160, 2500);
    phone_frame::send_touch_line(port, &format!("P {ncx} {ncy} {r1} {r2} {dur}")).ok()?;
    std::thread::sleep(Duration::from_millis((dur as u64) + 35));
    Some(format!("ah-touchd-pinch (127.0.0.1:{port}, {dur}ms)"))
}

/// Human-like single tap: prefers kernel `ah-touchd` (`sec_touchscreen`), then QMP `virtio-input`, then native evdev MT, then `adb_tap`.
pub fn human_tap(serial: &str, data_root: &Path, x: i32, y: i32) -> Result<String, String> {
    if let Some(mode) = try_ah_touchd_tap(serial, x, y) {
        return Ok(mode);
    }
    if let Some(mode) = try_qmp_human_tap(serial, x, y) {
        return Ok(mode);
    }
    let Ok(caps) = detect_touch_device(serial) else {
        adb::adb_tap(serial, x, y)?;
        return Ok("adb-fallback".into());
    };
    let mut rng = rand::rng();
    let jx = (x as f64) + rng.random_range(-3.0..3.0);
    let jy = (y as f64) + rng.random_range(-3.0..3.0);
    let ex1 = map_to_evdev(jx, caps.screen_w, caps.max_x);
    let ey1 = map_to_evdev(jy, caps.screen_h, caps.max_y);
    let ex2 = map_to_evdev(jx + rng.random_range(-1.5..1.5), caps.screen_w, caps.max_x);
    let ey2 = map_to_evdev(jy + rng.random_range(-1.5..1.5), caps.screen_h, caps.max_y);

    let tid: i32 = rng.random_range(100..60000);
    let hold_us = rng.random_range(65_000..=135_000u64);
    let pressure1 = rng.random_range(220..=360);
    let pressure2 = rng.random_range(440..=620);
    let major = rng.random_range(9..=15);
    let minor = (major - rng.random_range(2..=4)).max(5);
    let orient = rng.random_range(4..=24);

    let mut down = vec![[3, 47, 0], [3, 57, tid], [3, 53, ex1], [3, 54, ey1]];
    if caps.has_touch_major {
        down.extend_from_slice(&[[3, 48, major], [3, 49, minor], [3, 52, orient]]);
    }
    if caps.has_pressure {
        down.push([3, 58, pressure1]);
    }
    down.extend_from_slice(&[[1, 330, 1], [0, 0, 0]]);

    let mut roll = vec![[3, 53, ex2], [3, 54, ey2]];
    if caps.has_pressure {
        roll.push([3, 58, pressure2]);
    }
    roll.push([0, 0, 0]);

    let up = vec![[3, 57, -1], [1, 330, 0], [0, 0, 0]];
    let frames = vec![
        TouchFrame { delay_us: 0, events: down },
        TouchFrame { delay_us: (hold_us * 55) / 100, events: roll },
        TouchFrame { delay_us: (hold_us * 45) / 100, events: up },
    ];

    match execute_evdev_frames(serial, data_root, &caps.event_path, &frames) {
        Ok(mode) => Ok(format!("{mode} ({})", caps.event_path)),
        Err(_) => {
            adb::adb_tap(serial, jx.round() as i32, jy.round() as i32)?;
            Ok("adb-fallback".into())
        }
    }
}

/// Human-like curved Bezier swipe: prefers host-side QEMU QMP `virtio-input`, then native evdev MT.
pub fn human_swipe(
    serial: &str,
    data_root: &Path,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    duration_ms: u32,
) -> Result<String, String> {
    if let Some(mode) = try_ah_touchd_swipe(serial, x1, y1, x2, y2, duration_ms) {
        return Ok(mode);
    }
    if let Some(mode) = try_qmp_human_swipe(serial, x1, y1, x2, y2, duration_ms) {
        return Ok(mode);
    }
    let Ok(caps) = detect_touch_device(serial) else {
        adb::adb_swipe(serial, x1, y1, x2, y2, duration_ms)?;
        return Ok("adb-fallback".into());
    };
    let pts = generate_human_swipe_points(x1, y1, x2, y2, duration_ms);
    let mut rng = rand::rng();
    let tid: i32 = rng.random_range(100..60000);
    let orient = rng.random_range(6..=28);

    let mut frames = Vec::with_capacity(pts.len() + 1);
    for (idx, pt) in pts.iter().enumerate() {
        let ex = map_to_evdev(pt.x, caps.screen_w, caps.max_x);
        let ey = map_to_evdev(pt.y, caps.screen_h, caps.max_y);
        let mut evs = Vec::with_capacity(10);
        if idx == 0 {
            evs.push([3, 47, 0]);
            evs.push([3, 57, tid]);
        }
        evs.push([3, 53, ex]);
        evs.push([3, 54, ey]);
        if caps.has_touch_major {
            evs.extend_from_slice(&[[3, 48, pt.major], [3, 49, pt.minor], [3, 52, orient]]);
        }
        if caps.has_pressure {
            evs.push([3, 58, pt.pressure]);
        }
        if idx == 0 {
            evs.push([1, 330, 1]);
        }
        evs.push([0, 0, 0]);
        let delay_us = if idx == 0 { 0 } else { (pts[idx - 1].delay_ms as u64) * 1000 };
        frames.push(TouchFrame { delay_us, events: evs });
    }
    frames.push(TouchFrame {
        delay_us: 12_000,
        events: vec![[3, 57, -1], [1, 330, 0], [0, 0, 0]],
    });

    match execute_evdev_frames(serial, data_root, &caps.event_path, &frames) {
        Ok(mode) => Ok(format!("{mode}-bezier ({}, {} pts)", caps.event_path, pts.len())),
        Err(_) => {
            adb::adb_swipe(serial, x1, y1, x2, y2, duration_ms)?;
            Ok("adb-fallback".into())
        }
    }
}

/// Human-like long press: prefers host-side QEMU QMP `virtio-input`, then native evdev MT.
pub fn human_long_press(
    serial: &str,
    data_root: &Path,
    x: i32,
    y: i32,
    hold_ms: u32,
) -> Result<String, String> {
    if let Some(mode) = try_ah_touchd_long_press(serial, x, y, hold_ms) {
        return Ok(mode);
    }
    if let Some(mode) = try_qmp_human_long_press(serial, x, y, hold_ms) {
        return Ok(mode);
    }
    let dur = hold_ms.clamp(400, 5000);
    let Ok(caps) = detect_touch_device(serial) else {
        adb::adb_swipe(serial, x, y, x, y, dur)?;
        return Ok("adb-fallback".into());
    };
    let mut rng = rand::rng();
    let tid: i32 = rng.random_range(100..60000);
    let steps = (dur / 120).clamp(4, 32);
    let step_us = ((dur as u64) * 1000) / (steps as u64);

    let mut frames = Vec::with_capacity((steps as usize) + 2);
    for i in 0..=steps {
        let jx = (x as f64) + rng.random_range(-1.4..1.4);
        let jy = (y as f64) + rng.random_range(-1.4..1.4);
        let ex = map_to_evdev(jx, caps.screen_w, caps.max_x);
        let ey = map_to_evdev(jy, caps.screen_h, caps.max_y);
        let mut evs = Vec::with_capacity(8);
        if i == 0 {
            evs.push([3, 47, 0]);
            evs.push([3, 57, tid]);
        }
        evs.push([3, 53, ex]);
        evs.push([3, 54, ey]);
        if caps.has_touch_major {
            evs.push([3, 48, rng.random_range(11..=15)]);
        }
        if caps.has_pressure {
            evs.push([3, 58, rng.random_range(460..=590)]);
        }
        if i == 0 {
            evs.push([1, 330, 1]);
        }
        evs.push([0, 0, 0]);
        frames.push(TouchFrame {
            delay_us: if i == 0 { 0 } else { step_us },
            events: evs,
        });
    }
    frames.push(TouchFrame {
        delay_us: 15_000,
        events: vec![[3, 57, -1], [1, 330, 0], [0, 0, 0]],
    });

    match execute_evdev_frames(serial, data_root, &caps.event_path, &frames) {
        Ok(mode) => Ok(format!("{mode}-longpress ({}, {dur}ms)", caps.event_path)),
        Err(_) => {
            adb::adb_swipe(serial, x, y, x, y, dur)?;
            Ok("adb-fallback".into())
        }
    }
}

/// True 2-finger pinch-to-zoom using simultaneous ABS_MT_SLOT 0 and ABS_MT_SLOT 1.
pub fn human_pinch(
    serial: &str,
    data_root: &Path,
    cx: i32,
    cy: i32,
    start_dist: i32,
    end_dist: i32,
    duration_ms: u32,
) -> Result<String, String> {
    if let Some(mode) = try_ah_touchd_pinch(serial, cx, cy, start_dist, end_dist, duration_ms) {
        return Ok(mode);
    }
    let caps = detect_touch_device(serial)?;
    let dur = duration_ms.clamp(180, 2500);
    let steps = (dur / 18).clamp(10, 48);
    let step_us = ((dur as u64) * 1000) / (steps as u64);
    let mut rng = rand::rng();
    let tid0: i32 = rng.random_range(100..30000);
    let tid1: i32 = tid0 + 1;

    let mut frames = Vec::with_capacity((steps as usize) + 2);
    for i in 0..=steps {
        let t = smoothstep((i as f64) / (steps as f64));
        let half = ((start_dist as f64) + ((end_dist - start_dist) as f64) * t) * 0.5;
        let x0 = map_to_evdev((cx as f64) - half * 0.7, caps.screen_w, caps.max_x);
        let y0 = map_to_evdev((cy as f64) - half * 0.7, caps.screen_h, caps.max_y);
        let x1 = map_to_evdev((cx as f64) + half * 0.7, caps.screen_w, caps.max_x);
        let y1 = map_to_evdev((cy as f64) + half * 0.7, caps.screen_h, caps.max_y);

        let mut evs = Vec::with_capacity(14);
        evs.push([3, 47, 0]);
        if i == 0 {
            evs.push([3, 57, tid0]);
        }
        evs.push([3, 53, x0]);
        evs.push([3, 54, y0]);
        if caps.has_pressure {
            evs.push([3, 58, 460]);
        }
        evs.push([3, 47, 1]);
        if i == 0 {
            evs.push([3, 57, tid1]);
        }
        evs.push([3, 53, x1]);
        evs.push([3, 54, y1]);
        if caps.has_pressure {
            evs.push([3, 58, 450]);
        }
        if i == 0 {
            evs.push([1, 330, 1]);
        }
        evs.push([0, 0, 0]);
        frames.push(TouchFrame {
            delay_us: if i == 0 { 0 } else { step_us },
            events: evs,
        });
    }
    frames.push(TouchFrame {
        delay_us: 15_000,
        events: vec![[3, 47, 0], [3, 57, -1], [3, 47, 1], [3, 57, -1], [1, 330, 0], [0, 0, 0]],
    });

    let mode = execute_evdev_frames(serial, data_root, &caps.event_path, &frames)?;
    Ok(format!("{mode}-pinch ({}, {steps} pts)", caps.event_path))
}

/// Human-cadence typing (~6–11 chars/sec with organic per-character delay).
pub fn human_text(serial: &str, text: &str) -> Result<usize, String> {
    let clean: Vec<char> = text
        .chars()
        .take(300)
        .filter(|c| c.is_ascii() && !c.is_control())
        .collect();
    let mut rng = rand::rng();
    for ch in &clean {
        if *ch == ' ' {
            let _ = adb::adb_shell_timeout(serial, &["input", "keyevent", "62"], 6);
        } else {
            let token = ch.to_string();
            let _ = adb::adb_text(serial, &token);
        }
        let delay = rng.random_range(85..=175);
        std::thread::sleep(std::time::Duration::from_millis(delay));
    }
    Ok(clean.len())
}
