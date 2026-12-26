use serde::{Deserialize, Serialize};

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
        EnumWindows, GetClassNameW, GetWindowTextW, IsWindowVisible,
    };

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        if !IsWindowVisible(hwnd).as_bool() {
            return BOOL(1);
        }
        let mut cls_buf = [0u16; 128];
        let cls_len = GetClassNameW(hwnd, &mut cls_buf);
        let cls = String::from_utf16_lossy(&cls_buf[..cls_len as usize]);

        let mut buf = [0u16; 512];
        let len = GetWindowTextW(hwnd, &mut buf);
        if len > 0 {
            let title = String::from_utf16_lossy(&buf[..len as usize]);
            let lower = title.to_lowercase();
            if cls == "AndroidHubPhoneFrame"
                || lower.contains("android emulator")
                || lower.contains("scrcpy")
                || lower.starts_with("ah_")
                || title.contains('✓')
            {
                let list = &mut *(lparam.0 as *mut Vec<WindowItem>);
                list.push(WindowItem {
                    hwnd: hwnd.0 as isize,
                    title,
                });
            }
        }
        BOOL(1)
    }

    let mut windows_list: Vec<WindowItem> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(enum_cb), LPARAM(&mut windows_list as *mut _ as isize));
    }
    windows_list
}

#[cfg(not(windows))]
pub fn list_phone_windows() -> Vec<WindowItem> {
    vec![]
}

#[cfg(windows)]
pub fn arrange_phone_windows(columns: i32) -> Result<usize, String> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, SetWindowPos, ShowWindow, SM_CXSCREEN, SM_CYSCREEN, SWP_NOZORDER, SW_RESTORE,
    };

    let list = list_phone_windows();
    if list.is_empty() {
        return Ok(0);
    }

    let cols = columns.clamp(1, 6);
    let screen_w = unsafe { GetSystemMetrics(SM_CXSCREEN) };
    let screen_h = unsafe { GetSystemMetrics(SM_CYSCREEN) } - 48; // leave taskbar margin
    let rows = ((list.len() as i32) + cols - 1) / cols;
    let cell_w = (screen_w / cols).max(260);
    let cell_h = (screen_h / rows.max(1)).max(360);

    for (idx, win) in list.iter().enumerate() {
        let c = (idx as i32) % cols;
        let r = (idx as i32) / cols;
        let x = c * cell_w;
        let y = r * cell_h;
        let hwnd = HWND(win.hwnd as *mut core::ffi::c_void);
        unsafe {
            let _ = ShowWindow(hwnd, SW_RESTORE);
            let _ = SetWindowPos(hwnd, None, x, y, cell_w, cell_h, SWP_NOZORDER);
        }
    }
    Ok(list.len())
}

#[cfg(not(windows))]
pub fn arrange_phone_windows(_columns: i32) -> Result<usize, String> {
    Ok(0)
}
