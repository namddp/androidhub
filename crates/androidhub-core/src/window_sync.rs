use crate::{adb, human_touch, phones, AppState};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicUsize, Ordering};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowItem {
    pub hwnd: isize,
    pub title: String,
}

#[cfg(windows)]
pub fn list_phone_windows() -> Vec<WindowItem> {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetClassNameW, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible,
    };

    struct EnumCtx {
        self_pid: u32,
        list: Vec<WindowItem>,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let ctx = &mut *(lparam.0 as *mut EnumCtx);
        let mut cls_buf = [0u16; 128];
        let cls_len = GetClassNameW(hwnd, &mut cls_buf);
        let cls = String::from_utf16_lossy(&cls_buf[..cls_len as usize]);

        let mut buf = [0u16; 512];
        let len = GetWindowTextW(hwnd, &mut buf);
        if len > 0 {
            let title = String::from_utf16_lossy(&buf[..len as usize]);
            let lower = title.to_lowercase();
            let mut wpid: u32 = 0;
            GetWindowThreadProcessId(hwnd, Some(&mut wpid));

            // Strictly match ONLY AndroidHub's own phone windows (never third-party apps like QTV Hub!)
            let is_own_frame = cls == "AndroidHubPhoneFrame" && wpid == ctx.self_pid;
            let is_avd_or_ah = lower.starts_with("ah_") || lower.contains("android emulator");
            if is_own_frame || is_avd_or_ah {
                ctx.list.push(WindowItem {
                    hwnd: hwnd.0 as isize,
                    title,
                });
            }
        }
        BOOL(1)
    }

    let mut ctx = EnumCtx {
        self_pid: std::process::id(),
        list: Vec::new(),
    };
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut EnumCtx as isize));
    }
    ctx.list.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
    ctx.list
}

#[cfg(not(windows))]
pub fn list_phone_windows() -> Vec<WindowItem> {
    vec![]
}

/// Computes clean portrait aspect-fitted (9:20 phone + 48px QTV sidebar) window size for grid tiling.
pub fn compute_portrait_tile_size(work_w: i32, work_h: i32, cols: i32, rows: i32) -> (i32, i32) {
    let cols = cols.clamp(1, 6);
    let rows = rows.max(1);
    let gap_x = 12;
    let gap_y = 12;
    let pad_x = 16;
    let pad_y = 12;

    let avail_w = (work_w - pad_x * 2 - gap_x * (cols - 1)).max(260);
    let avail_h = (work_h - pad_y * 2 - gap_y * (rows - 1)).max(420);
    let cell_w = (avail_w / cols).max(260);
    let cell_h = (avail_h / rows).max(420);

    // Keep single-row phone frames sleek & comfortable (~760px tall max on 1080p); multi-row fills evenly.
    let target_h = if rows == 1 {
        cell_h.min(760)
    } else {
        cell_h
    };
    let phone_aspect = 1080.0 / 2400.0;
    let chrome_w = 48 + 16; // QTV sidebar (48px) + Win32 frame borders
    let chrome_h = 39; // Win32 caption + borders

    let ideal_w = (((target_h - chrome_h).max(200) as f64) * phone_aspect).round() as i32 + chrome_w;
    if ideal_w <= cell_w {
        (ideal_w.max(260), target_h.max(420))
    } else {
        let w = cell_w.max(260);
        let fitted_h = (((w - chrome_w).max(160) as f64) / phone_aspect).round() as i32 + chrome_h;
        (w, fitted_h.min(cell_h).max(420))
    }
}

#[cfg(windows)]
pub fn arrange_phone_windows(columns: i32) -> Result<usize, String> {
    use windows::Win32::Foundation::{HWND, RECT};
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SetWindowPos, ShowWindow, SystemParametersInfoW, SM_CXSCREEN, SM_CYSCREEN,
        SPI_GETWORKAREA, SWP_NOZORDER, SW_RESTORE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    };

    let list = list_phone_windows();
    if list.is_empty() {
        return Ok(0);
    }

    let mut work = RECT {
        left: 0,
        top: 0,
        right: unsafe { GetSystemMetrics(SM_CXSCREEN) },
        bottom: unsafe { GetSystemMetrics(SM_CYSCREEN) } - 48,
    };
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some(&mut work as *mut RECT as *mut _),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }

    let work_w = (work.right - work.left).max(640);
    let work_h = (work.bottom - work.top).max(480);
    let cols = columns.clamp(1, 6);
    let rows = ((list.len() as i32) + cols - 1) / cols;
    let (win_w, win_h) = compute_portrait_tile_size(work_w, work_h, cols, rows);

    let gap_x = 12;
    let gap_y = 12;
    let start_x = work.left + 16;
    let start_y = work.top + 12;

    for (idx, win) in list.iter().enumerate() {
        let c = (idx as i32) % cols;
        let r = (idx as i32) / cols;
        let x = start_x + c * (win_w + gap_x);
        let y = start_y + r * (win_h + gap_y);
        let hwnd = HWND(win.hwnd as *mut core::ffi::c_void);
        unsafe {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetWindowPos(hwnd, None, x, y, win_w, win_h, SWP_NOZORDER);
        }
    }
    Ok(list.len())
}

#[cfg(not(windows))]
pub fn arrange_phone_windows(_columns: i32) -> Result<usize, String> {
    Ok(0)
}

/// Executes a batch synchronized action across multiple phones **in parallel** with organic
/// per-device micro-stagger (20..95ms) so phones react simultaneously without robotic lockstep.
pub fn execute_sync_action(
    state: &AppState,
    phone_ids: &[String],
    action: &str,
    value: &str,
) -> Result<usize, String> {
    let targets: Vec<phones::PhoneProfile> = {
        let conn = state.db.lock().unwrap();
        phones::list_phones(&conn)?
            .into_iter()
            .filter(|x| phone_ids.contains(&x.id))
            .collect()
    };
    if targets.is_empty() {
        return Ok(0);
    }

    let ok_count = AtomicUsize::new(0);
    let data_root = state.data_root.clone();
    std::thread::scope(|scope| {
        for (idx, p) in targets.into_iter().enumerate() {
            let ok_ref = &ok_count;
            let root_ref = &data_root;
            scope.spawn(move || {
                if idx > 0 {
                    let seed = p.id.bytes().fold(idx as u64 * 31, |acc, b| acc.wrapping_add(b as u64));
                    let stagger_ms = 20 + ((idx as u64) * 22).min(120) + (seed % 45);
                    std::thread::sleep(std::time::Duration::from_millis(stagger_ms));
                }
                if let Ok(serial) = adb::resolve_online_serial(&p.runtime, &p.adb_serial) {
                    let res = match action {
                        "key" => adb::adb_key(&serial, value),
                        "text" => adb::adb_text(&serial, value),
                        "human-text" => human_touch::human_text(&serial, value).map(|_| ()),
                        "open-url" => adb::adb_open_url(&serial, value),
                        "tap" => {
                            let parts: Vec<i32> = value
                                .split(',')
                                .filter_map(|v| v.trim().parse().ok())
                                .collect();
                            if parts.len() == 2 {
                                adb::adb_tap(&serial, parts[0], parts[1])
                            } else {
                                Err("Tọa độ tap không hợp lệ".into())
                            }
                        }
                        "human-tap" => {
                            let parts: Vec<i32> = value
                                .split(',')
                                .filter_map(|v| v.trim().parse().ok())
                                .collect();
                            if parts.len() == 2 {
                                human_touch::human_tap(&serial, root_ref, parts[0], parts[1]).map(|_| ())
                            } else {
                                Err("Tọa độ human-tap không hợp lệ".into())
                            }
                        }
                        "human-swipe" => {
                            let parts: Vec<i32> = value
                                .split(',')
                                .filter_map(|v| v.trim().parse().ok())
                                .collect();
                            if parts.len() >= 4 {
                                let dur = parts.get(4).copied().unwrap_or(340) as u32;
                                human_touch::human_swipe(
                                    &serial,
                                    root_ref,
                                    parts[0],
                                    parts[1],
                                    parts[2],
                                    parts[3],
                                    dur,
                                )
                                .map(|_| ())
                            } else {
                                Err("Tọa độ human-swipe cần x1,y1,x2,y2".into())
                            }
                        }
                        _ => Err("Lệnh không hỗ trợ".into()),
                    };
                    if res.is_ok() {
                        ok_ref.fetch_add(1, Ordering::Relaxed);
                    }
                }
            });
        }
    });

    Ok(ok_count.load(Ordering::Relaxed))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portrait_tile_size_preserves_phone_aspect() {
        let (w, h) = compute_portrait_tile_size(1920, 1032, 3, 1);
        assert!(w >= 340 && w <= 430, "expected sleek portrait width, got {w}");
        assert_eq!(h, 760);
        let (w2, h2) = compute_portrait_tile_size(1920, 1032, 4, 2);
        assert!(w2 >= 260 && w2 <= 320, "2-row portrait width={w2}");
        assert!(h2 >= 460 && h2 <= 520, "2-row portrait height={h2}");
    }
}
