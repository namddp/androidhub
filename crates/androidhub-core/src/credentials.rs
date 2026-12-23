#[cfg(windows)]
pub fn save_proxy_secret(account: &str, secret: &str) -> Result<(), String> {
    use windows::core::PWSTR;
    use windows::Win32::Security::Credentials::{
        CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
    };

    let target = format!("org.androidhub.proxy/{account}");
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

#[cfg(not(windows))]
pub fn save_proxy_secret(_account: &str, _secret: &str) -> Result<(), String> {
    Ok(())
}
