#[cfg(windows)]
pub fn save_generic_secret(target: &str, secret: &str) -> Result<(), String> {
    use windows::core::PWSTR;
    use windows::Win32::Security::Credentials::{
        CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
    };

    let mut target_w: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
    let mut secret_bytes: Vec<u8> = secret.as_bytes().to_vec();

    let cred = CREDENTIALW {
        Flags: Default::default(),
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(target_w.as_mut_ptr()),
        Comment: PWSTR::null(),
        LastWritten: Default::default(),
        CredentialBlobSize: secret_bytes.len() as u32,
        CredentialBlob: secret_bytes.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        AttributeCount: 0,
        Attributes: std::ptr::null_mut(),
        TargetAlias: PWSTR::null(),
        UserName: PWSTR::null(),
    };

    unsafe { CredWriteW(&cred, 0) }.map_err(|e| format!("Windows Credential Manager error: {e}"))
}

#[cfg(windows)]
pub fn read_generic_secret(target: &str) -> Result<Option<String>, String> {
    use windows::core::PCWSTR;
    use windows::Win32::Security::Credentials::{
        CredFree, CredReadW, CREDENTIALW, CRED_TYPE_GENERIC,
    };

    let target_w: Vec<u16> = target.encode_utf16().chain(Some(0)).collect();
    let mut cred_ptr: *mut CREDENTIALW = std::ptr::null_mut();
    let res = unsafe { CredReadW(PCWSTR(target_w.as_ptr()), CRED_TYPE_GENERIC, None, &mut cred_ptr) };
    if res.is_err() || cred_ptr.is_null() {
        return Ok(None);
    }
    let val = unsafe {
        let cred = &*cred_ptr;
        let len = cred.CredentialBlobSize as usize;
        let s = if len > 0 && !cred.CredentialBlob.is_null() {
            let slice = std::slice::from_raw_parts(cred.CredentialBlob, len);
            Some(String::from_utf8_lossy(slice).to_string())
        } else {
            None
        };
        CredFree(cred_ptr as *const core::ffi::c_void);
        s
    };
    Ok(val)
}

#[cfg(not(windows))]
pub fn save_generic_secret(_target: &str, _secret: &str) -> Result<(), String> {
    Ok(())
}

#[cfg(not(windows))]
pub fn read_generic_secret(_target: &str) -> Result<Option<String>, String> {
    Ok(None)
}

pub fn save_proxy_secret(account: &str, secret: &str) -> Result<(), String> {
    save_generic_secret(&format!("org.androidhub.proxy/{account}"), secret)
}

pub fn read_proxy_secret(account: &str) -> Result<Option<String>, String> {
    read_generic_secret(&format!("org.androidhub.proxy/{account}"))
}

pub fn save_luks_secret(name: &str, secret: &str) -> Result<(), String> {
    save_generic_secret(&format!("org.androidhub.luks/{name}"), secret)
}

pub fn read_luks_secret(name: &str) -> Result<Option<String>, String> {
    read_generic_secret(&format!("org.androidhub.luks/{name}"))
}

pub fn save_ai_secret(secret: &str) -> Result<(), String> {
    save_generic_secret("org.androidhub.ai/api_key", secret)
}

pub fn read_ai_secret() -> Result<Option<String>, String> {
    read_generic_secret("org.androidhub.ai/api_key")
}
