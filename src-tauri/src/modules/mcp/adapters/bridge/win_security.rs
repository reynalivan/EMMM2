use std::ffi::OsStr;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE, HLOCAL};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
    SetNamedSecurityInfoW, SDDL_REVISION_1, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    GetSecurityDescriptorDacl, GetTokenInformation, TokenUser, ACL, DACL_SECURITY_INFORMATION,
    PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
    TOKEN_USER,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

fn current_user_sid_string() -> Option<String> {
    // SAFETY: Standard Win32 token query with explicit buffer sizing and guaranteed handle cleanup.
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return None;
        }
        let mut needed: u32 = 0;
        let _ = GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut needed);
        if needed == 0 {
            let _ = CloseHandle(token);
            return None;
        }
        let mut buf = vec![0u8; needed as usize];
        let ok = GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr().cast(),
            needed,
            &mut needed,
        );
        let _ = CloseHandle(token);
        if ok == 0 {
            return None;
        }
        let token_user = &*(buf.as_ptr().cast::<TOKEN_USER>());
        let mut sid_ptr: *mut u16 = std::ptr::null_mut();
        if ConvertSidToStringSidW(token_user.User.Sid, &mut sid_ptr) == 0 || sid_ptr.is_null() {
            return None;
        }
        let mut len = 0usize;
        while *sid_ptr.add(len) != 0 {
            len += 1;
        }
        let sid_str = String::from_utf16_lossy(std::slice::from_raw_parts(sid_ptr, len));
        let _ = LocalFree(sid_ptr as HLOCAL);
        Some(sid_str)
    }
}

fn current_user_security_descriptor() -> Option<PSECURITY_DESCRIPTOR> {
    let sid = current_user_sid_string()?;
    // Protected DACL granting generic all strictly to the current Windows user SID.
    let sddl = format!("D:P(A;;GA;;;{sid})");
    let wide: Vec<u16> = OsStr::new(&sddl).encode_wide().chain(Some(0)).collect();
    let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: `wide` is NUL-terminated UTF-16; returned descriptor is freed by caller via LocalFree.
    let ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            wide.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            std::ptr::null_mut(),
        )
    };
    if ok == 0 || sd.is_null() {
        return None;
    }
    Some(sd)
}

/// Creates a local-only Named Pipe restricted to the current Windows user SID when possible.
pub fn create_user_only_named_pipe(
    endpoint: &str,
    first_instance: bool,
) -> std::io::Result<NamedPipeServer> {
    let mut options = ServerOptions::new();
    options.first_pipe_instance(first_instance);
    options.reject_remote_clients(true);

    if let Some(sd) = current_user_security_descriptor() {
        let mut sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        };
        // SAFETY: `sa` and `sd` remain valid for the duration of `create_with_security_attributes_raw`.
        let res = unsafe {
            options.create_with_security_attributes_raw(
                endpoint,
                (&mut sa as *mut SECURITY_ATTRIBUTES).cast(),
            )
        };
        unsafe {
            let _ = LocalFree(sd as HLOCAL);
        }
        return res;
    }

    options.create(endpoint)
}

/// Restricts a file's DACL to the current Windows user SID only (best-effort).
pub fn restrict_file_to_current_user(path: &Path) -> Result<(), String> {
    let sd = current_user_security_descriptor()
        .ok_or_else(|| "Could not build current-user security descriptor".to_string())?;
    let wide_path: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();

    // SAFETY: `sd` is valid from ConvertStringSecurityDescriptorToSecurityDescriptorW and freed below.
    let status = unsafe {
        let mut present = 0;
        let mut defaulted = 0;
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let ok = GetSecurityDescriptorDacl(sd, &mut present, &mut dacl, &mut defaulted);
        if ok == 0 || present == 0 {
            let _ = LocalFree(sd as HLOCAL);
            return Err("Could not extract DACL from security descriptor".to_string());
        }
        let code = SetNamedSecurityInfoW(
            wide_path.as_ptr().cast_mut(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            dacl,
            std::ptr::null(),
        );
        let _ = LocalFree(sd as HLOCAL);
        code
    };

    if status == 0 {
        Ok(())
    } else {
        Err(format!("SetNamedSecurityInfoW failed with error {status}"))
    }
}
