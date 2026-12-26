use crate::{adb, credentials, db};
use rand::Rng;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmEnvironmentStatus {
    pub data_drive: String,
    pub qemu_ready: bool,
    pub qemu_path: String,
    pub qemu_img_path: String,
    pub singbox_ready: bool,
    pub singbox_path: String,
    pub vm_pack_dir: String,
    pub kernel_ready: bool,
    pub initrd_ready: bool,
    pub rootfs_ready: bool,
    pub iso_ready: bool,
    pub iso_path: String,
    pub scrcpy_ready: bool,
    pub scrcpy_path: String,
    pub resetprop_ready: bool,
    pub luks_overlay_ready: bool,
    pub luks_overlay_path: String,
    pub luks_cipher: String,
    pub kernel_kit_source_present: bool,
    pub qemu_redroid_bootable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LuksOverlayInfo {
    pub exists: bool,
    pub path: String,
    pub format: String,
    pub encrypted: bool,
    pub cipher: String,
    pub hash: String,
    pub virtual_size: String,
    pub key_storage: String,
}

pub fn preferred_vm_pack_dir() -> PathBuf {
    if Path::new(r"L:\").exists() {
        return PathBuf::from(r"L:\AndroidHubData\vm-pack");
    }
    if Path::new(r"F:\").exists() {
        return PathBuf::from(r"F:\AndroidHubData\vm-pack");
    }
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(local_app).join("AndroidHub").join("vm-pack");
    }
    PathBuf::from("./vm-pack")
}

pub fn default_luks_overlay_path() -> PathBuf {
    preferred_vm_pack_dir().join("overlay-ah-mask.img")
}

fn find_bin_in_dirs(name: &str, extra_dirs: &[PathBuf]) -> Option<PathBuf> {
    for dir in extra_dirs {
        let p = dir.join(name);
        if p.exists() {
            return Some(p);
        }
    }
    if let Ok(path_env) = std::env::var("PATH") {
        for part in std::env::split_paths(&path_env) {
            let p = part.join(name);
            if p.exists() {
                return Some(p);
            }
        }
    }
    None
}

fn find_iso_in_dir(dir: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for e in entries.flatten() {
        let p = e.path();
        if p.extension()
            .and_then(|s| s.to_str())
            .map(|s| s.eq_ignore_ascii_case("iso"))
            .unwrap_or(false)
        {
            return Some(p);
        }
    }
    None
}

fn find_kernel_kit_dir() -> Option<PathBuf> {
    let mut candidates = vec![
        PathBuf::from("runtime/kernel/build_vm_pack.sh"),
        PathBuf::from(r"F:\MMO\android-hub\runtime\kernel\build_vm_pack.sh"),
    ];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("kernel").join("build_vm_pack.sh"));
            if let Some(parent) = dir.parent() {
                candidates.push(parent.join("runtime").join("kernel").join("build_vm_pack.sh"));
            }
        }
    }
    candidates.into_iter().find(|p| p.exists())
}

pub fn inspect_vm_environment() -> VmEnvironmentStatus {
    let pack_dir = preferred_vm_pack_dir();
    let local_app = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let search_dirs = vec![
        pack_dir.join("qemu"),
        PathBuf::from(r"L:\AndroidHubData\bin"),
        PathBuf::from(r"F:\AndroidHubData\bin"),
        PathBuf::from(&local_app).join("AndroidHub").join("bin"),
        PathBuf::from(r"C:\Program Files\qemu"),
    ];

    let qemu = find_bin_in_dirs("qemu-system-x86_64.exe", &search_dirs);
    let qemu_img = find_bin_in_dirs("qemu-img.exe", &search_dirs);
    let singbox = find_bin_in_dirs("sing-box.exe", &search_dirs);
    let scrcpy = find_bin_in_dirs("scrcpy.exe", &search_dirs);
    let resetprop = find_bin_in_dirs("resetprop", &search_dirs);
    let iso = find_iso_in_dir(&pack_dir);
    let luks_path = default_luks_overlay_path();
    let luks_ready = luks_path.exists();

    VmEnvironmentStatus {
        data_drive: if Path::new(r"L:\").exists() {
            "L:\\".into()
        } else if Path::new(r"F:\").exists() {
            "F:\\".into()
        } else {
            "C:\\".into()
        },
        qemu_ready: qemu.is_some(),
        qemu_path: qemu.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
        qemu_img_path: qemu_img
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
        singbox_ready: singbox.is_some(),
        singbox_path: singbox
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
        vm_pack_dir: pack_dir.to_string_lossy().to_string(),
        kernel_ready: pack_dir.join("bzImage").exists(),
        initrd_ready: pack_dir.join("initrd.img").exists(),
        rootfs_ready: pack_dir.join("rootfs.img").exists(),
        iso_ready: iso.is_some(),
        iso_path: iso.as_ref().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
        scrcpy_ready: scrcpy.is_some(),
        scrcpy_path: scrcpy
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default(),
        resetprop_ready: resetprop.is_some(),
        luks_overlay_ready: luks_ready,
        luks_overlay_path: luks_path.to_string_lossy().to_string(),
        luks_cipher: if luks_ready {
            "aes-256-xts / sha256".into()
        } else {
            String::new()
        },
        kernel_kit_source_present: find_kernel_kit_dir().is_some(),
        qemu_redroid_bootable: qemu.is_some()
            && ((pack_dir.join("bzImage").exists()
                && pack_dir.join("initrd.img").exists()
                && pack_dir.join("rootfs.img").exists())
                || iso.is_some()),
    }
}

pub fn get_or_create_luks_passphrase(conn: &Connection) -> Result<String, String> {
    if let Ok(Some(existing)) = credentials::read_luks_secret("overlay") {
        if !existing.trim().is_empty() {
            return Ok(existing);
        }
    }
    if let Some(fallback_raw) = db::get_setting(conn, "luks_overlay_fallback") {
        if !fallback_raw.trim().is_empty() {
            let decoded = credentials::dpapi_decrypt_string(&fallback_raw).unwrap_or(fallback_raw);
            if !decoded.trim().is_empty() {
                let _ = credentials::save_luks_secret("overlay", &decoded);
                return Ok(decoded);
            }
        }
    }
    let mut rng = rand::rng();
    let bytes: [u8; 32] = rng.random();
    let pass: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    if credentials::save_luks_secret("overlay", &pass).is_err() {
        if let Ok(enc) = credentials::dpapi_encrypt_string(&pass) {
            let _ = db::set_setting(conn, "luks_overlay_fallback", &enc);
        }
    }
    let _ = db::set_setting(conn, "luks_key_storage", "Windows Credential Manager (org.androidhub.luks/overlay)");
    Ok(pass)
}

pub fn inspect_luks_overlay() -> LuksOverlayInfo {
    let status = inspect_vm_environment();
    let path = default_luks_overlay_path();
    let path_str = path.to_string_lossy().to_string();
    if !path.exists() {
        return LuksOverlayInfo {
            exists: false,
            path: path_str,
            format: String::new(),
            encrypted: false,
            cipher: String::new(),
            hash: String::new(),
            virtual_size: String::new(),
            key_storage: "Windows Credential Manager (org.androidhub.luks/overlay)".into(),
        };
    }

    let mut format = "luks".to_string();
    let mut encrypted = false;
    let mut cipher = "aes-256-xts".to_string();
    let mut hash = "sha256".to_string();
    let mut virtual_size = String::new();

    if !status.qemu_img_path.is_empty() {
        if let Ok(out) = adb::hidden_command(&PathBuf::from(&status.qemu_img_path))
            .args(["info", &path_str])
            .output()
        {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                let l = line.trim();
                if let Some(v) = l.strip_prefix("file format:") {
                    format = v.trim().to_string();
                } else if l.starts_with("encrypted:") && l.contains("yes") {
                    encrypted = true;
                } else if let Some(v) = l.strip_prefix("virtual size:") {
                    virtual_size = v.trim().to_string();
                } else if let Some(v) = l.strip_prefix("cipher alg:") {
                    cipher = format!("{}-xts", v.trim());
                } else if let Some(v) = l.strip_prefix("hash alg:") {
                    hash = v.trim().to_string();
                }
            }
        }
    }

    LuksOverlayInfo {
        exists: true,
        path: path_str,
        format,
        encrypted,
        cipher,
        hash,
        virtual_size,
        key_storage: "Windows Credential Manager + Named Pipe (RAM)".into(),
    }
}

pub fn create_luks_overlay_image(
    conn: &Connection,
    overlay_path: &Path,
    size_mb: u32,
) -> Result<LuksOverlayInfo, String> {
    create_luks_overlay_from_raw(conn, overlay_path, size_mb, None)
}

/// Creates a LUKS AES-256-XTS overlay image (either blank or converted from a formatted ext4 raw image)
/// using the passphrase stored in Windows Credential Manager (`org.androidhub.luks/overlay`).
pub fn create_luks_overlay_from_raw(
    conn: &Connection,
    overlay_path: &Path,
    size_mb: u32,
    raw_ext4_source: Option<&Path>,
) -> Result<LuksOverlayInfo, String> {
    let status = inspect_vm_environment();
    if status.qemu_img_path.is_empty() {
        return Err(format!(
            "Chưa tìm thấy qemu-img.exe trong {}\\qemu",
            status.vm_pack_dir
        ));
    }
    if let Some(parent) = overlay_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let passphrase = get_or_create_luks_passphrase(conn)?;
    let size_clamped = size_mb.clamp(8, 2048);

    // Write short-lived key file, invoke qemu-img, immediately zero-wipe & delete
    let temp_key = std::env::temp_dir().join(format!("ah_luks_{}.key", uuid::Uuid::new_v4()));
    std::fs::write(&temp_key, passphrase.as_bytes()).map_err(|e| e.to_string())?;

    let mut cmd = adb::hidden_command(&PathBuf::from(&status.qemu_img_path));
    if let Some(raw_src) = raw_ext4_source.filter(|p| p.exists()) {
        cmd.args([
            "convert",
            "-f",
            "raw",
            "-O",
            "luks",
            "--object",
            &format!("secret,id=sec0,file={}", temp_key.display()),
            "-o",
            "key-secret=sec0,cipher-alg=aes-256,cipher-mode=xts,hash-alg=sha256,iter-time=10",
            &raw_src.to_string_lossy(),
            &overlay_path.to_string_lossy(),
        ]);
    } else {
        cmd.args([
            "create",
            "-f",
            "luks",
            "--object",
            &format!("secret,id=sec0,file={}", temp_key.display()),
            "-o",
            "key-secret=sec0,cipher-alg=aes-256,cipher-mode=xts,hash-alg=sha256,iter-time=10",
            &overlay_path.to_string_lossy(),
            &format!("{size_clamped}M"),
        ]);
    }
    let out = cmd.output();

    // Zero-overwrite and remove temporary secret file
    let _ = std::fs::write(&temp_key, vec![0u8; 64]);
    let _ = std::fs::remove_file(&temp_key);

    let out = out.map_err(|e| format!("Lỗi chạy qemu-img LUKS: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    let mode_tag = if raw_ext4_source.map(|p| p.exists()).unwrap_or(false) {
        "ext4-formatted"
    } else {
        "blank"
    };
    db::log_event(
        conn,
        "INFO",
        "luks",
        &format!(
            "Created LUKS AES-256-XTS {mode_tag} overlay ({size_clamped} MB) at {}",
            overlay_path.display()
        ),
    );
    Ok(inspect_luks_overlay())
}

#[cfg(windows)]
pub fn spawn_luks_secret_pipe(passphrase: &str) -> Result<String, String> {
    spawn_luks_secret_pipe_with_retries(passphrase, 1, 20)
}

#[cfg(windows)]
pub fn spawn_luks_secret_pipe_with_retries(
    passphrase: &str,
    max_opens: usize,
    timeout_secs: u64,
) -> Result<String, String> {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows::Win32::Storage::FileSystem::{FlushFileBuffers, WriteFile, PIPE_ACCESS_DUPLEX};
    use windows::Win32::System::Pipes::{
        ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
        PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
    };

    let pipe_name = format!(r"\\.\pipe\ah-ovl-{}", uuid::Uuid::new_v4().simple());
    let wide: Vec<u16> = pipe_name.encode_utf16().chain(Some(0)).collect();
    let create_instance = |w: &[u16]| unsafe {
        CreateNamedPipeW(
            PCWSTR(w.as_ptr()),
            PIPE_ACCESS_DUPLEX,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
            PIPE_UNLIMITED_INSTANCES,
            512,
            512,
            15000,
            None,
        )
    };

    let first_handle = create_instance(&wide);
    if first_handle == INVALID_HANDLE_VALUE {
        return Err("Không tạo được Windows Named Pipe cho LUKS key".into());
    }

    let first_raw = first_handle.0 as isize;
    let secret_bytes = passphrase.as_bytes().to_vec();
    let opens = max_opens.clamp(1, 3);
    let done = Arc::new(AtomicBool::new(false));
    let done_wd = done.clone();
    let pipe_wd = pipe_name.clone();

    // Watchdog unblocks ConnectNamedPipe cleanly if QEMU exits before opening the pipe
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(timeout_secs.clamp(5, 60)));
        if !done_wd.load(Ordering::SeqCst) {
            done_wd.store(true, Ordering::SeqCst);
            for _ in 0..opens {
                let _ = std::fs::File::open(&pipe_wd);
            }
        }
    });

    std::thread::spawn(move || {
        let mut current = HANDLE(first_raw as *mut core::ffi::c_void);
        for attempt in 0..opens {
            if done.load(Ordering::SeqCst) {
                unsafe {
                    let _ = CloseHandle(current);
                }
                break;
            }
            unsafe {
                let _ = ConnectNamedPipe(current, None);
                if !done.load(Ordering::SeqCst) {
                    let mut written = 0u32;
                    let _ = WriteFile(current, Some(&secret_bytes), Some(&mut written), None);
                    let _ = FlushFileBuffers(current);
                }
                let _ = CloseHandle(current);
            }
            if attempt + 1 < opens && !done.load(Ordering::SeqCst) {
                let next_h = create_instance(&wide);
                if next_h == INVALID_HANDLE_VALUE {
                    break;
                }
                current = next_h;
            }
        }
        done.store(true, Ordering::SeqCst);
    });

    Ok(pipe_name)
}

/// Real execution test: unlocks the LUKS AES-256-XTS image over our Windows Named Pipe using QEMU's own driver.
pub fn verify_luks_named_pipe_unlock(conn: &Connection) -> Result<String, String> {
    let status = inspect_vm_environment();
    if status.qemu_img_path.is_empty() {
        return Err("Chưa có qemu-img.exe".into());
    }
    let path = default_luks_overlay_path();
    if !path.exists() {
        return Err("Chưa tạo overlay-ah-mask.img".into());
    }
    let pass = get_or_create_luks_passphrase(conn)?;
    let pipe = spawn_luks_secret_pipe(&pass)?;
    let img_opts = format!(
        "driver=luks,file.filename={},key-secret=ovlsec",
        path.to_string_lossy().replace(',', ",,")
    );
    let mut cmd = adb::hidden_command(&PathBuf::from(&status.qemu_img_path));
    cmd.args([
        "info",
        "--object",
        &format!("secret,id=ovlsec,file={pipe}"),
        "--image-opts",
        &img_opts,
    ]);
    let out = adb::run_command_with_timeout(&mut cmd, 15)?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

#[cfg(not(windows))]
pub fn spawn_luks_secret_pipe(_passphrase: &str) -> Result<String, String> {
    Err("Named pipe chỉ hỗ trợ trên Windows".into())
}

pub fn find_modem_sim_script() -> Option<PathBuf> {
    let mut candidates = vec![
        PathBuf::from("runtime/net/modem_sim.py"),
        PathBuf::from(r"F:\MMO\android-hub\runtime\net\modem_sim.py"),
        PathBuf::from(r"L:\AndroidHubData\bin\modem_sim.py"),
        PathBuf::from(r"F:\AndroidHubData\bin\modem_sim.py"),
    ];
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("modem_sim.py"));
            candidates.push(dir.join("runtime").join("net").join("modem_sim.py"));
        }
    }
    candidates.into_iter().find(|p| p.exists())
}

pub fn spawn_modem_sim(data_root: &Path, phone_id: &str, modem_port: u16) -> Option<u32> {
    let script = find_modem_sim_script()?;
    let identity_path = data_root.join("phones").join(phone_id).join("modem.json");
    let mut args = vec![
        script.to_string_lossy().to_string(),
        "--port".to_string(),
        modem_port.to_string(),
    ];
    if identity_path.exists() {
        args.push("--identity".to_string());
        args.push(identity_path.to_string_lossy().to_string());
    }
    for py in ["python", "python3", "py"] {
        if let Ok(child) = adb::hidden_command(&PathBuf::from(py)).args(&args).spawn() {
            return Some(child.id());
        }
    }
    None
}

/// Returns the sparse virtual `data.qcow2` size (GiB) so Settings -> Storage reports authentic retail flash
/// (with `/system` statfs isolated to 2.4 GB via read-only overlay so `/system + /data` is never double-counted):
/// - `110` GiB (~108 GiB usable ext4; `116 GB + 2.4 GB = 118.4 GB <= 128 GB`) -> **`128 GB`** (~17 GB System)
/// - `180` GiB (~177 GiB usable ext4; `190 GB + 2.4 GB = 192.4 GB <= 256 GB`) -> **`256 GB`**
///   Note: `180 GiB` (47,185,920 4K blocks) stays safely below Linux 6.6's 48,758,784-block (~186 GiB)
///   online `resize_inode` -> `meta_bg` transition cliff (`fs/ext4/resize.c:549` kernel BUG) when growing
///   the 4 GiB base `data-template.img` online on first boot.
pub fn preset_storage_gib(preset: &str) -> u64 {
    match preset {
        "galaxy-s23-ultra" | "galaxy-s24-ultra" | "s23-ultra" | "s24-ultra" | "poco-f6"
        | "xiaomi-14" | "oneplus-12" | "pixel-8-pro" | "lab-d" => 180,
        _ => 110,
    }
}

pub fn create_qcow2_disk(
    qemu_img: &Path,
    disk_path: &Path,
    base_img: Option<&Path>,
) -> Result<(), String> {
    create_qcow2_disk_sized(qemu_img, disk_path, base_img, 110)
}

pub fn create_qcow2_disk_sized(
    qemu_img: &Path,
    disk_path: &Path,
    base_img: Option<&Path>,
    target_gib: u64,
) -> Result<(), String> {
    let min_gib = target_gib.max(16);
    if disk_path.exists() {
        let _ = ensure_qcow2_min_size(qemu_img, disk_path, min_gib);
        return Ok(());
    }
    if let Some(parent) = disk_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let size_arg = format!("{min_gib}G");
    let qemu_img_buf = qemu_img.to_path_buf();
    let mut cmd = adb::hidden_command(&qemu_img_buf);
    if let Some(base) = base_img {
        cmd.args([
            "create",
            "-f",
            "qcow2",
            "-F",
            "raw",
            "-b",
            &base.to_string_lossy(),
            &disk_path.to_string_lossy(),
            &size_arg,
        ]);
    } else {
        cmd.args(["create", "-f", "qcow2", &disk_path.to_string_lossy(), &size_arg]);
    }
    let out = cmd.output().map_err(|e| format!("Lỗi chạy qemu-img: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(())
}

/// Safely grows an existing sparse qcow2 disk to at least `min_gib` GiB (zero host bytes until written)
/// so Play Store + TikTok split APKs and video cache never hit `INSTALL_FAILED_INSUFFICIENT_STORAGE`.
pub fn ensure_qcow2_min_size(qemu_img: &Path, disk_path: &Path, min_gib: u64) -> Result<bool, String> {
    if !disk_path.exists() || !qemu_img.exists() {
        return Ok(false);
    }
    let qemu_img_buf = qemu_img.to_path_buf();
    let info = adb::hidden_command(&qemu_img_buf)
        .args(["info", "--output=json", &disk_path.to_string_lossy()])
        .output()
        .map_err(|e| e.to_string())?;
    if !info.status.success() {
        return Ok(false);
    }
    let val: serde_json::Value = serde_json::from_slice(&info.stdout).unwrap_or(serde_json::Value::Null);
    let cur_bytes = val.get("virtual-size").and_then(|v| v.as_u64()).unwrap_or(0);
    let min_bytes = min_gib.saturating_mul(1024 * 1024 * 1024);
    if cur_bytes == 0 || cur_bytes >= min_bytes {
        return Ok(false);
    }
    let out = adb::hidden_command(&qemu_img_buf)
        .args(["resize", &disk_path.to_string_lossy(), &format!("{min_gib}G")])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(true)
}

/// Picks optimal VM memory (6144 MiB on hosts with >= 16 GiB RAM, else 4096 MiB)
/// so heavy ARM64 video apps like TikTok (~2.5 GiB across processes) never trigger OOM/SIGBUS.
#[cfg(windows)]
pub fn recommended_vm_memory_mb() -> u32 {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    let mut ms = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    unsafe {
        if GlobalMemoryStatusEx(&mut ms).is_ok() {
            let total_gib = ms.ullTotalPhys / (1024 * 1024 * 1024);
            if total_gib >= 16 {
                return 6144;
            }
        }
    }
    4096
}

#[cfg(not(windows))]
pub fn recommended_vm_memory_mb() -> u32 {
    4096
}

/// Picks optimal VM vCPU count (`6` on hosts with >= 10 logical CPUs so parallel Android boot,
/// APK scanning, and Codec2 decode run ~30% faster while leaving ample host threads free; `4` otherwise).
pub fn recommended_vm_vcpus() -> u32 {
    let host_threads = std::thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(4);
    if host_threads >= 10 {
        6
    } else {
        4
    }
}

pub fn build_qemu_iso_launch_args(
    iso_path: &Path,
    disk_qcow: &Path,
    adb_port: u16,
    preset: &str,
    mac: &str,
    title: &str,
) -> Vec<String> {
    let (w, h, mfg, model, family) = match preset {
        "poco-f6" => (1220, 2712, "Xiaomi", "24069PC21G", "peridot"),
        "lab-d" => (1080, 2400, "samsung", "SM-S918B", "GalaxyS23Ultra"),
        _ => (1080, 2400, "samsung", "SM-A526B", "GalaxyA52"),
    };
    vec![
        "-M".into(), "q35".into(),
        "-accel".into(), "whpx".into(),
        "-cpu".into(), "Haswell-noTSX,-tsc-deadline".into(),
        "-smp".into(), "4".into(),
        "-m".into(), "4096".into(),
        "-cdrom".into(), iso_path.to_string_lossy().to_string(),
        "-drive".into(), format!("file={},if=virtio,format=qcow2", disk_qcow.to_string_lossy()),
        "-netdev".into(), format!("user,id=n0,hostfwd=tcp:127.0.0.1:{adb_port}-:5555"),
        "-device".into(), format!("virtio-net-pci,netdev=n0,mac={mac}"),
        "-vga".into(), "none".into(),
        "-device".into(), format!("virtio-gpu-pci,xres={w},yres={h}"),
        "-device".into(), "qemu-xhci".into(),
        "-device".into(), "usb-tablet".into(),
        "-device".into(), "usb-kbd".into(),
        "-smbios".into(), format!("type=1,manufacturer={mfg},product={model},version=1.0,family={family}"),
        "-name".into(), title.to_string(),
    ]
}

pub fn build_qemu_launch_args(
    pack_dir: &Path,
    phone_dir: &Path,
    adb_port: u16,
    modem_port: u16,
    preset: &str,
    serial: &str,
    mac: &str,
) -> Vec<String> {
    build_qemu_launch_args_with_luks(
        pack_dir,
        phone_dir,
        adb_port,
        modem_port,
        preset,
        serial,
        mac,
        18 * 86400,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_qemu_launch_args_with_luks(
    pack_dir: &Path,
    phone_dir: &Path,
    adb_port: u16,
    modem_port: u16,
    preset: &str,
    serial: &str,
    mac: &str,
    uptime_offset_secs: u64,
    luks_overlay: Option<&Path>,
    luks_pipe: Option<&str>,
) -> Vec<String> {
    let mono_offset_secs = (uptime_offset_secs * 62) / 100;
    build_qemu_launch_args_full(
        pack_dir,
        phone_dir,
        adb_port,
        modem_port,
        preset,
        serial,
        mac,
        uptime_offset_secs,
        mono_offset_secs,
        luks_overlay,
        luks_pipe,
    )
}

/// Deterministic localhost QMP monitor port paired with a QEMU-Redroid ADB port (`6300..6499` -> `44000..44199`).
pub fn default_qmp_port_for_adb(adb_port: u16) -> u16 {
    44000u16.saturating_add(adb_port.saturating_sub(6300))
}

/// Deterministic localhost virtio-serial touch port paired with a QEMU-Redroid ADB port (`6300..6499` -> `34100..34299`).
pub fn default_touch_port_for_adb(adb_port: u16) -> u16 {
    34100u16.saturating_add(adb_port.saturating_sub(6300))
}

#[allow(clippy::too_many_arguments)]
pub fn build_qemu_launch_args_full(
    pack_dir: &Path,
    phone_dir: &Path,
    adb_port: u16,
    modem_port: u16,
    preset: &str,
    serial: &str,
    mac: &str,
    uptime_offset_secs: u64,
    mono_offset_secs: u64,
    luks_overlay: Option<&Path>,
    luks_pipe: Option<&str>,
) -> Vec<String> {
    build_qemu_launch_args_with_gpu_mode(
        pack_dir,
        phone_dir,
        adb_port,
        modem_port,
        preset,
        serial,
        mac,
        uptime_offset_secs,
        mono_offset_secs,
        luks_overlay,
        luks_pipe,
        true,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_qemu_launch_args_with_gpu_mode(
    pack_dir: &Path,
    phone_dir: &Path,
    adb_port: u16,
    modem_port: u16,
    preset: &str,
    serial: &str,
    mac: &str,
    uptime_offset_secs: u64,
    mono_offset_secs: u64,
    luks_overlay: Option<&Path>,
    luks_pipe: Option<&str>,
    host_virgl_gpu: bool,
) -> Vec<String> {
    let (w, h, dpi, mfg, model, family, bios_vendor, bios_ver, bios_date) = match preset {
        "poco-f6" => (
            1220,
            2712,
            480,
            "Xiaomi",
            "24069PC21G",
            "peridot",
            "Xiaomi",
            "OS2.0.102.0.VNPMIXM",
            "04/01/2025",
        ),
        "lab-d" => (
            1080,
            2400,
            420,
            "samsung",
            "SM-S918B",
            "GalaxyS23Ultra",
            "Samsung",
            "S918BXXS8CYBD",
            "03/06/2025",
        ),
        _ => (
            1080,
            2400,
            420,
            "samsung",
            "SM-A526B",
            "GalaxyA52",
            "Samsung",
            "A526BXXS9GYC1",
            "03/01/2025",
        ),
    };

    let kernel = pack_dir.join("bzImage").to_string_lossy().to_string();
    let initrd = pack_dir.join("initrd.img").to_string_lossy().to_string();
    let rootfs = pack_dir.join("rootfs.img").to_string_lossy().to_string();
    let data_qcow = phone_dir.join("data.qcow2").to_string_lossy().to_string();

    let boot_log = phone_dir.join("boot.log").to_string_lossy().to_string();
    let clamped_mono = mono_offset_secs.min(uptime_offset_secs);
    let qmp_port = default_qmp_port_for_adb(adb_port);
    let touch_port = default_touch_port_for_adb(adb_port);
    let vm_mem_mb = recommended_vm_memory_mb();
    let vm_vcpus = recommended_vm_vcpus();
    let gpu_cmdline = if host_virgl_gpu {
        // Hardware VirGL 3D (Mesa over /dev/dri/renderD128) + 64-bit Codec2 (c2.android.avc/hevc/av1)
        // fixes ANGLE/SwiftShader YUV AHardwareBuffer EGLImage crash (0x300c / AutoBackendTextureRelease)
        // in video apps like TikTok and enables smooth 64-bit video encode/decode for scrcpy & apps.
        "androidboot.redroid_gpu_mode=host androidboot.redroid_gpu_node=/dev/dri/renderD128 androidboot.use_redroid_c2=1"
    } else {
        "androidboot.redroid_gpu_mode=guest androidboot.use_redroid_c2=1"
    };

    let mut args = vec![
        "-M".into(), "q35,i8042=off".into(),
        "-no-reboot".into(),
        "-accel".into(), "whpx".into(),
        "-cpu".into(), "Haswell-noTSX,-tsc-deadline".into(),
        "-smp".into(), vm_vcpus.to_string(),
        "-m".into(), vm_mem_mb.to_string(),
        "-kernel".into(), kernel,
        "-initrd".into(), initrd,
        "-append".into(),
        format!(
            "console=ttyS0 androidboot.hardware=redroid androidboot.use_memfd=1 androidboot.serialno={serial} {gpu_cmdline} androidboot.redroid_width={w} androidboot.redroid_height={h} androidboot.redroid_dpi={dpi} androidboot.redroid_fps=60 androidboot.redroid_net_ndns=1 androidboot.use_redroid_omx=0 androidboot.veritymode=disabled androidhub.boot_offset_sec={uptime_offset_secs} androidhub.mono_offset_sec={clamped_mono} androidhub.mask_x86=1"
        ),
        "-object".into(), "iothread,id=io0".into(),
        "-device".into(), "virtio-scsi-pci,id=scsi0,iothread=io0".into(),
        "-drive".into(), format!("file={rootfs},if=none,id=sys0,format=raw,readonly=on,cache=writeback,aio=threads"),
        "-device".into(), "scsi-hd,drive=sys0,bus=scsi0.0,vendor=SAMSUNG,product=KLUG8UHDB-B0E1,ver=0300,opt_io_size=65536".into(),
        "-drive".into(), format!("file={data_qcow},if=virtio,format=qcow2,cache=writeback,aio=threads,discard=unmap"),
    ];

    if let (Some(ovl), Some(pipe)) = (luks_overlay, luks_pipe) {
        args.push("-object".into());
        args.push(format!("secret,id=ovlsec,file={pipe}"));
        args.push("-drive".into());
        args.push(format!(
            "file={},if=virtio,format=luks,key-secret=ovlsec,readonly=on",
            ovl.to_string_lossy()
        ));
    }

    let (gpu_dev, display_arg) = if host_virgl_gpu {
        (
            format!("virtio-gpu-gl-pci,xres={w},yres={h},max_hostmem=1073741824"),
            "sdl,gl=on,window-close=off".to_string(),
        )
    } else {
        (
            format!("virtio-gpu-pci,xres={w},yres={h}"),
            "none".to_string(),
        )
    };

    args.extend([
        "-netdev".into(), format!("user,id=n0,net=10.0.2.0/24,dhcpstart=10.0.2.15,hostfwd=tcp:127.0.0.1:{adb_port}-10.0.2.15:5555"),
        "-device".into(), format!("virtio-net-pci,netdev=n0,mac={mac}"),
        "-vga".into(), "none".into(),
        "-device".into(), gpu_dev,
        "-device".into(), "virtio-tablet-pci,id=ah_tablet".into(),
        "-device".into(), "virtio-multitouch-pci,id=ah_mt".into(),
        "-device".into(), "virtio-keyboard-pci".into(),
        "-device".into(), "virtio-rng-pci".into(),
        "-qmp".into(), format!("tcp:127.0.0.1:{qmp_port},server=on,wait=off"),
        "-monitor".into(), "none".into(),
        "-parallel".into(), "none".into(),
        "-display".into(), display_arg,
        "-name".into(), format!("ah-gpu-{adb_port}"),
        "-serial".into(), format!("file:{boot_log}"),
        "-smbios".into(), format!("type=0,vendor={bios_vendor},version={bios_ver},date={bios_date}"),
        "-smbios".into(), format!("type=1,manufacturer={mfg},product={model},version=1.0,family={family}"),
        "-device".into(), "virtio-serial-pci".into(),
        "-chardev".into(), format!("socket,id=mdm,host=127.0.0.1,port={modem_port},server=off,reconnect=1"),
        "-device".into(), "virtserialport,chardev=mdm,name=ah.modem".into(),
        "-chardev".into(), format!("socket,id=tch,host=127.0.0.1,port={touch_port},server=on,wait=off"),
        "-device".into(), "virtserialport,chardev=tch,name=ah.touch".into(),
    ]);
    args
}

/// Hides the background SDL OpenGL helper window created by QEMU `-display sdl,gl=on`
/// while preserving its WGL context so VirGL 3D renders silently for scrcpy without cluttering the desktop.
#[cfg(windows)]
pub fn hide_qemu_helper_window_async(pid: u32) {
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsWindowVisible, ShowWindow, SW_HIDE,
    };

    struct HideCtx {
        target_pid: u32,
        hid_any: bool,
    }

    unsafe extern "system" fn enum_cb(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let ctx = &mut *(lparam.0 as *mut HideCtx);
        let mut wpid: u32 = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut wpid));
        if wpid == ctx.target_pid && IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_HIDE);
            ctx.hid_any = true;
        }
        BOOL(1)
    }

    std::thread::spawn(move || {
        let mut hidden_seen = false;
        for _ in 0..60 {
            let mut ctx = HideCtx {
                target_pid: pid,
                hid_any: false,
            };
            unsafe {
                let _ = EnumWindows(Some(enum_cb), LPARAM(&mut ctx as *mut HideCtx as isize));
            }
            if ctx.hid_any {
                hidden_seen = true;
            } else if hidden_seen {
                // Keep monitoring briefly in case SDL recreates window on first GL scanout
                std::thread::sleep(std::time::Duration::from_millis(250));
                continue;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    });
}

#[cfg(not(windows))]
pub fn hide_qemu_helper_window_async(_pid: u32) {}
