use base64::Engine;
use rusqlite::{params, Connection};

const DPAPI_PREFIX: &str = "dpapi:";

/// Encrypts a UTF-8 secret with Windows DPAPI (CurrentUser scope) and encodes it as `dpapi:<base64>`.
#[cfg(windows)]
pub fn dpapi_encrypt_string(plaintext: &str) -> Result<String, String> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptProtectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let mut input_bytes = plaintext.as_bytes().to_vec();
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: input_bytes.len() as u32,
        pbData: input_bytes.as_mut_ptr(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptProtectData(
            &in_blob,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("DPAPI CryptProtectData error: {e}"))?;
        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let encoded = base64::engine::general_purpose::STANDARD.encode(slice);
        let _ = LocalFree(Some(HLOCAL(out_blob.pbData as *mut core::ffi::c_void)));
        Ok(format!("{DPAPI_PREFIX}{encoded}"))
    }
}

/// Decrypts a `dpapi:<base64>` string via Windows DPAPI, or returns legacy plaintext transparently.
#[cfg(windows)]
pub fn dpapi_decrypt_string(stored: &str) -> Result<String, String> {
    use windows::Win32::Foundation::{LocalFree, HLOCAL};
    use windows::Win32::Security::Cryptography::{
        CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let Some(b64) = stored.strip_prefix(DPAPI_PREFIX) else {
        return Ok(stored.to_string());
    };
    let mut raw = base64::engine::general_purpose::STANDARD
        .decode(b64.trim())
        .map_err(|e| format!("DPAPI base64 decode error: {e}"))?;
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: raw.len() as u32,
        pbData: raw.as_mut_ptr(),
    };
    let mut out_blob = CRYPT_INTEGER_BLOB::default();
    unsafe {
        CryptUnprotectData(
            &in_blob,
            None,
            None,
            None,
            None,
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out_blob,
        )
        .map_err(|e| format!("DPAPI CryptUnprotectData error: {e}"))?;
        let slice = std::slice::from_raw_parts(out_blob.pbData, out_blob.cbData as usize);
        let text = String::from_utf8_lossy(slice).to_string();
        let _ = LocalFree(Some(HLOCAL(out_blob.pbData as *mut core::ffi::c_void)));
        Ok(text)
    }
}

#[cfg(not(windows))]
pub fn dpapi_encrypt_string(plaintext: &str) -> Result<String, String> {
    Ok(plaintext.to_string())
}

#[cfg(not(windows))]
pub fn dpapi_decrypt_string(stored: &str) -> Result<String, String> {
    Ok(stored.strip_prefix(DPAPI_PREFIX).unwrap_or(stored).to_string())
}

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

/// Saves a proxy password in Windows Credential Manager and stores only DPAPI-encrypted ciphertext in SQLite.
pub fn save_proxy_secret_encrypted(conn: &Connection, account: &str, secret: &str) {
    if secret.is_empty() {
        return;
    }
    let _ = save_proxy_secret(account, secret);
    if let Ok(enc) = dpapi_encrypt_string(secret) {
        let _ = conn.execute(
            "INSERT INTO proxy_secrets (account, value) VALUES (?1, ?2)
             ON CONFLICT(account) DO UPDATE SET value = excluded.value",
            params![account, enc],
        );
    }
}

/// Reads a proxy password from Credential Manager first, then decrypts DPAPI fallback from SQLite.
pub fn read_proxy_secret_resolved(conn: &Connection, account: &str) -> String {
    if let Ok(Some(s)) = read_proxy_secret(account) {
        if !s.is_empty() {
            return s;
        }
    }
    let stored: Option<String> = conn
        .query_row(
            "SELECT value FROM proxy_secrets WHERE account = ?1",
            [account],
            |r| r.get(0),
        )
        .ok();
    match stored {
        Some(raw) if !raw.is_empty() => dpapi_decrypt_string(&raw).unwrap_or_default(),
        _ => String::new(),
    }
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
