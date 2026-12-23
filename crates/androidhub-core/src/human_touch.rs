use crate::adb;
use rand::Rng;
use serde::{Deserialize, Serialize};
use std::path::Path;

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
    let steps = ((dur / 16) as usize).clamp(10, 48);
    let step_ms = (dur / (steps as u32)).max(8);

    let dx = (x2 - x1) as f64;
    let dy = (y2 - y1) as f64;
    let dist = (dx * dx + dy * dy).sqrt().max(1.0);
    // Perpendicular unit vector for natural thumb arc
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
        // Bell-curve pressure: gentle touchdown -> full press -> gentle lift
        let bell = (std::f64::consts::PI * raw_t).sin().max(0.25);
        let pressure = ((peak_pressure as f64) * bell) as i32;
        let major = (base_major as f64 * (0.85 + 0.3 * bell)) as i32;
        let minor = (base_minor as f64 * (0.85 + 0.3 * bell)) as i32;
        let jitter_ms = rng.random_range(0..=5);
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

/// Executes a multi-event touch script atomically in a single ADB shell call (fast & clean).
fn run_evdev_script(serial: &str, data_root: &Path, script_body: &str) -> Result<(), String> {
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

    let run_res = adb::adb_shell_timeout(serial, &["sh", &remote_sh], 15);
    let _ = adb::adb_shell_timeout(serial, &["rm", "-f", &remote_sh], 5);
    run_res.map(|_| ())
}

/// Human-like single tap via kernel evdev Multi-Touch Protocol B (falls back to `adb_tap` if no evdev access).
pub fn human_tap(serial: &str, data_root: &Path, x: i32, y: i32) -> Result<String, String> {
    let Ok(caps) = detect_touch_device(serial) else {
        adb::adb_tap(serial, x, y)?;
        return Ok("adb-fallback".into());
    };
    let mut rng = rand::rng();
    let jx = (x as f64) + rng.random_range(-3.0..3.0);
    let jy = (y as f64) + rng.random_range(-3.0..3.0);
    let ex1 = map_to_evdev(jx, caps.screen_w, caps.max_x);
    let ey1 = map_to_evdev(jy, caps.screen_h, caps.max_y);
    // Tiny realistic 1-2px finger roll before lift
    let ex2 = map_to_evdev(jx + rng.random_range(-1.5..1.5), caps.screen_w, caps.max_x);
    let ey2 = map_to_evdev(jy + rng.random_range(-1.5..1.5), caps.screen_h, caps.max_y);

    let tid: i32 = rng.random_range(100..60000);
    let hold_sec = (rng.random_range(65..=135) as f64) / 1000.0;
    let pressure1 = rng.random_range(220..=360);
    let pressure2 = rng.random_range(440..=620);
    let major = rng.random_range(9..=15);
    let minor = (major - rng.random_range(2..=4)).max(5);
    let orient = rng.random_range(4..=24);

    let dev = &caps.event_path;
    let mut s = format!(
        "#!/system/bin/sh\nD={dev}\n\
         sendevent $D 3 47 0\n\
         sendevent $D 3 57 {tid}\n\
         sendevent $D 3 53 {ex1}\n\
         sendevent $D 3 54 {ey1}\n"
    );
    if caps.has_touch_major {
        s.push_str(&format!("sendevent $D 3 48 {major}\nsendevent $D 3 49 {minor}\nsendevent $D 3 52 {orient}\n"));
    }
    if caps.has_pressure {
        s.push_str(&format!("sendevent $D 3 58 {pressure1}\n"));
    }
    s.push_str(&format!(
        "sendevent $D 1 330 1\nsendevent $D 0 0 0\n\
         sleep {:.3}\n\
         sendevent $D 3 53 {ex2}\n\
         sendevent $D 3 54 {ey2}\n",
        hold_sec * 0.55
    ));
    if caps.has_pressure {
        s.push_str(&format!("sendevent $D 3 58 {pressure2}\n"));
    }
    s.push_str(&format!(
        "sendevent $D 0 0 0\n\
         sleep {:.3}\n\
         sendevent $D 3 57 -1\n\
         sendevent $D 1 330 0\n\
         sendevent $D 0 0 0\n",
        hold_sec * 0.45
    ));

    if run_evdev_script(serial, data_root, &s).is_ok() {
        Ok(format!("evdev-mt ({dev})"))
    } else {
        adb::adb_tap(serial, jx.round() as i32, jy.round() as i32)?;
        Ok("adb-fallback".into())
    }
}

/// Human-like curved Bezier swipe with S-curve velocity and pressure profile via kernel evdev MT.
pub fn human_swipe(
    serial: &str,
    data_root: &Path,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    duration_ms: u32,
) -> Result<String, String> {
    let Ok(caps) = detect_touch_device(serial) else {
        adb::adb_swipe(serial, x1, y1, x2, y2, duration_ms)?;
        return Ok("adb-fallback".into());
    };
    let pts = generate_human_swipe_points(x1, y1, x2, y2, duration_ms);
    let mut rng = rand::rng();
    let tid: i32 = rng.random_range(100..60000);
    let orient = rng.random_range(6..=28);
    let dev = &caps.event_path;

    let mut s = format!("#!/system/bin/sh\nD={dev}\n");
    for (idx, pt) in pts.iter().enumerate() {
        let ex = map_to_evdev(pt.x, caps.screen_w, caps.max_x);
        let ey = map_to_evdev(pt.y, caps.screen_h, caps.max_y);
        if idx == 0 {
            s.push_str(&format!(
                "sendevent $D 3 47 0\nsendevent $D 3 57 {tid}\n"
            ));
        }
        s.push_str(&format!(
            "sendevent $D 3 53 {ex}\nsendevent $D 3 54 {ey}\n"
        ));
        if caps.has_touch_major {
            s.push_str(&format!(
                "sendevent $D 3 48 {}\nsendevent $D 3 49 {}\nsendevent $D 3 52 {orient}\n",
                pt.major, pt.minor
            ));
        }
        if caps.has_pressure {
            s.push_str(&format!("sendevent $D 3 58 {}\n", pt.pressure));
        }
        if idx == 0 {
            s.push_str("sendevent $D 1 330 1\n");
        }
        s.push_str("sendevent $D 0 0 0\n");
        if idx + 1 < pts.len() {
            s.push_str(&format!("sleep {:.3}\n", (pt.delay_ms as f64) / 1000.0));
        }
    }
    s.push_str("sendevent $D 3 57 -1\nsendevent $D 1 330 0\nsendevent $D 0 0 0\n");

    if run_evdev_script(serial, data_root, &s).is_ok() {
        Ok(format!("evdev-bezier ({}, {} pts)", dev, pts.len()))
    } else {
        adb::adb_swipe(serial, x1, y1, x2, y2, duration_ms)?;
        Ok("adb-fallback".into())
    }
}

/// Human-like long press with subtle finger tremor and steady pressure drift.
pub fn human_long_press(
    serial: &str,
    data_root: &Path,
    x: i32,
    y: i32,
    hold_ms: u32,
) -> Result<String, String> {
    let dur = hold_ms.clamp(400, 5000);
    let Ok(caps) = detect_touch_device(serial) else {
        adb::adb_swipe(serial, x, y, x, y, dur)?;
        return Ok("adb-fallback".into());
    };
    let mut rng = rand::rng();
    let tid: i32 = rng.random_range(100..60000);
    let dev = &caps.event_path;
    let steps = (dur / 140).clamp(3, 25);
    let step_sec = (dur as f64) / (steps as f64) / 1000.0;

    let mut s = format!("#!/system/bin/sh\nD={dev}\n");
    for i in 0..=steps {
        let jx = (x as f64) + rng.random_range(-1.4..1.4);
        let jy = (y as f64) + rng.random_range(-1.4..1.4);
        let ex = map_to_evdev(jx, caps.screen_w, caps.max_x);
        let ey = map_to_evdev(jy, caps.screen_h, caps.max_y);
        if i == 0 {
            s.push_str(&format!("sendevent $D 3 47 0\nsendevent $D 3 57 {tid}\n"));
        }
        s.push_str(&format!("sendevent $D 3 53 {ex}\nsendevent $D 3 54 {ey}\n"));
        if caps.has_touch_major {
            s.push_str(&format!("sendevent $D 3 48 {}\n", rng.random_range(11..=15)));
        }
        if caps.has_pressure {
            s.push_str(&format!("sendevent $D 3 58 {}\n", rng.random_range(460..=590)));
        }
        if i == 0 {
            s.push_str("sendevent $D 1 330 1\n");
        }
        s.push_str("sendevent $D 0 0 0\n");
        if i < steps {
            s.push_str(&format!("sleep {:.3}\n", step_sec));
        }
    }
    s.push_str("sendevent $D 3 57 -1\nsendevent $D 1 330 0\nsendevent $D 0 0 0\n");

    if run_evdev_script(serial, data_root, &s).is_ok() {
        Ok(format!("evdev-longpress ({dev}, {dur}ms)"))
    } else {
        adb::adb_swipe(serial, x, y, x, y, dur)?;
        Ok("adb-fallback".into())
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
    let caps = detect_touch_device(serial)?;
    let dur = duration_ms.clamp(180, 2500);
    let steps = (dur / 24).clamp(8, 30);
    let step_sec = (dur as f64) / (steps as f64) / 1000.0;
    let mut rng = rand::rng();
    let tid0: i32 = rng.random_range(100..30000);
    let tid1: i32 = tid0 + 1;
    let dev = &caps.event_path;

    let mut s = format!("#!/system/bin/sh\nD={dev}\n");
    for i in 0..=steps {
        let t = smoothstep((i as f64) / (steps as f64));
        let half = ((start_dist as f64) + ((end_dist - start_dist) as f64) * t) * 0.5;
        let x0 = map_to_evdev((cx as f64) - half * 0.7, caps.screen_w, caps.max_x);
        let y0 = map_to_evdev((cy as f64) - half * 0.7, caps.screen_h, caps.max_y);
        let x1 = map_to_evdev((cx as f64) + half * 0.7, caps.screen_w, caps.max_x);
        let y1 = map_to_evdev((cy as f64) + half * 0.7, caps.screen_h, caps.max_y);

        s.push_str("sendevent $D 3 47 0\n");
        if i == 0 {
            s.push_str(&format!("sendevent $D 3 57 {tid0}\n"));
        }
        s.push_str(&format!("sendevent $D 3 53 {x0}\nsendevent $D 3 54 {y0}\n"));
        if caps.has_pressure {
            s.push_str("sendevent $D 3 58 460\n");
        }

        s.push_str("sendevent $D 3 47 1\n");
        if i == 0 {
            s.push_str(&format!("sendevent $D 3 57 {tid1}\n"));
        }
        s.push_str(&format!("sendevent $D 3 53 {x1}\nsendevent $D 3 54 {y1}\n"));
        if caps.has_pressure {
            s.push_str("sendevent $D 3 58 450\n");
        }
        if i == 0 {
            s.push_str("sendevent $D 1 330 1\n");
        }
        s.push_str("sendevent $D 0 0 0\n");
        if i < steps {
            s.push_str(&format!("sleep {:.3}\n", step_sec));
        }
    }
    s.push_str(
        "sendevent $D 3 47 0\nsendevent $D 3 57 -1\n\
         sendevent $D 3 47 1\nsendevent $D 3 57 -1\n\
         sendevent $D 1 330 0\nsendevent $D 0 0 0\n",
    );
    run_evdev_script(serial, data_root, &s)?;
    Ok(format!("evdev-pinch ({dev}, {steps} pts)"))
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
            adb::adb_shell_timeout(serial, &["input", "keyevent", "KEYCODE_SPACE"], 8)?;
            std::thread::sleep(std::time::Duration::from_millis(rng.random_range(110..=210)));
        } else {
            let s = ch.to_string();
            adb::adb_shell_timeout(serial, &["input", "text", &s], 8)?;
            std::thread::sleep(std::time::Duration::from_millis(rng.random_range(65..=155)));
        }
    }
    Ok(clean.len())
}
