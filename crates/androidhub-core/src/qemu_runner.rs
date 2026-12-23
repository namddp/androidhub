use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VmEnvironmentStatus {
    pub data_drive: String,
    pub free_gb_c: f64,
    pub free_gb_f: f64,
    pub qemu_ready: bool,
    pub qemu_path: String,
    pub qemu_img_path: String,
    pub singbox_ready: bool,
    pub singbox_path: String,
    pub vm_pack_dir: String,
    pub kernel_ready: bool,
    pub initrd_ready: bool,
    pub rootfs_ready: bool,
    pub scrcpy_ready: bool,
    pub scrcpy_path: String,
}

pub fn preferred_vm_pack_dir() -> PathBuf {
    let f_dir = PathBuf::from(r"F:\AndroidHubData\vm-pack");
    if Path::new(r"F:\").exists() {
        return f_dir;
    }
    if let Ok(local_app) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(local_app).join("AndroidHub").join("vm-pack");
    }
    PathBuf::from("./vm-pack")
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

pub fn inspect_vm_environment() -> VmEnvironmentStatus {
    let pack_dir = preferred_vm_pack_dir();
    let local_app = std::env::var("LOCALAPPDATA").unwrap_or_default();
    let search_dirs = vec![
        pack_dir.join("qemu"),
        PathBuf::from(r"F:\AndroidHubData\bin"),
        PathBuf::from(&local_app).join("AndroidHub").join("bin"),
        PathBuf::from(r"C:\Program Files\qemu"),
    ];

    let qemu = find_bin_in_dirs("qemu-system-x86_64.exe", &search_dirs);
    let qemu_img = find_bin_in_dirs("qemu-img.exe", &search_dirs);
    let singbox = find_bin_in_dirs("sing-box.exe", &search_dirs);
    let scrcpy = find_bin_in_dirs("scrcpy.exe", &search_dirs);

    VmEnvironmentStatus {
        data_drive: if Path::new(r"F:\").exists() { "F:\\".into() } else { "C:\\".into() },
        free_gb_c: 0.0,
        free_gb_f: 0.0,
        qemu_ready: qemu.is_some(),
        qemu_path: qemu.map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
        qemu_img_path: qemu_img.map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
        singbox_ready: singbox.is_some(),
        singbox_path: singbox.map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
        vm_pack_dir: pack_dir.to_string_lossy().to_string(),
        kernel_ready: pack_dir.join("bzImage").exists(),
        initrd_ready: pack_dir.join("initrd.img").exists(),
        rootfs_ready: pack_dir.join("rootfs.img").exists(),
        scrcpy_ready: scrcpy.is_some(),
        scrcpy_path: scrcpy.map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
    }
}

pub fn create_qcow2_overlay(
    qemu_img: &Path,
    base_data_img: &Path,
    phone_overlay: &Path,
) -> Result<(), String> {
    if phone_overlay.exists() {
        return Ok(());
    }
    if let Some(parent) = phone_overlay.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let out = Command::new(qemu_img)
        .args([
            "create",
            "-f",
            "qcow2",
            "-F",
            "raw",
            "-b",
            &base_data_img.to_string_lossy(),
            &phone_overlay.to_string_lossy(),
        ])
        .output()
        .map_err(|e| format!("Lỗi chạy qemu-img: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).trim().to_string());
    }
    Ok(())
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
    let (w, h, mfg, model, family) = match preset {
        "poco-f6" => (1220, 2712, "Xiaomi", "24069PC21G", "peridot"),
        "lab-d" => (1080, 2400, "samsung", "SM-S918B", "GalaxyS23Ultra"),
        _ => (1080, 2400, "samsung", "SM-A526B", "GalaxyA52"),
    };

    let kernel = pack_dir.join("bzImage").to_string_lossy().to_string();
    let initrd = pack_dir.join("initrd.img").to_string_lossy().to_string();
    let rootfs = pack_dir.join("rootfs.img").to_string_lossy().to_string();
    let data_qcow = phone_dir.join("data.qcow2").to_string_lossy().to_string();

    vec![
        "-M".into(), "q35,i8042=off".into(),
        "-no-reboot".into(),
        "-accel".into(), "whpx".into(),
        "-cpu".into(), "Haswell-noTSX,-tsc-deadline".into(),
        "-smp".into(), "4".into(),
        "-m".into(), "4096".into(),
        "-kernel".into(), kernel,
        "-initrd".into(), initrd,
        "-append".into(),
        format!("console=ttyS0 androidboot.hardware=qcom androidboot.serialno={serial} androidboot.redroid_width={w} androidboot.redroid_height={h}"),
        "-drive".into(), format!("file={rootfs},if=virtio,format=raw,readonly=on"),
        "-drive".into(), format!("file={data_qcow},if=virtio,format=qcow2"),
        "-netdev".into(), format!("user,id=n0,hostfwd=tcp:127.0.0.1:{adb_port}-:5555"),
        "-device".into(), format!("virtio-net-pci,netdev=n0,mac={mac}"),
        "-vga".into(), "none".into(),
        "-device".into(), format!("virtio-gpu-gl-pci,xres={w},yres={h}"),
        "-display".into(), "sdl,gl=on".into(),
        "-smbios".into(), format!("type=1,manufacturer={mfg},product={model},version=1.0,family={family}"),
        "-chardev".into(), format!("socket,id=mdm,host=127.0.0.1,port={modem_port},server=off,reconnect-ms=1000"),
        "-device".into(), "virtserialport,chardev=mdm,name=ah.modem".into(),
    ]
}
