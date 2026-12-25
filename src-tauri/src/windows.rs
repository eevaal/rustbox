pub fn wait_for_exit(pid: u32) {
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    unsafe {
        let raw = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if !raw.is_null() {
            let handle = OwnedHandle::from_raw_handle(raw);
            WaitForSingleObject(handle.as_raw_handle(), 15_000);
        }
    }
}

pub fn profile_bytes(input: &mut [u8], encrypt: bool) -> Result<Vec<u8>> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    let src = CRYPT_INTEGER_BLOB {
        cbData: input.len().try_into().map_err(err)?,
        pbData: input.as_mut_ptr(),
    };
    unsafe {
        let mut dst: CRYPT_INTEGER_BLOB = zeroed();
        let ok = if encrypt {
            CryptProtectData(
                &src,
                null(),
                null(),
                null_mut(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut dst,
            )
        } else {
            CryptUnprotectData(
                &src,
                null_mut(),
                null(),
                null_mut(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut dst,
            )
        };
        if ok == 0 {
            return Err(err(io::Error::last_os_error()));
        }
        let bytes = std::slice::from_raw_parts(dst.pbData, dst.cbData as usize).to_vec();
        LocalFree(dst.pbData.cast());
        Ok(bytes)
    }
}

pub fn caption(hwnd: windows_sys::Win32::Foundation::HWND, theme: crate::preferences::Theme) {
    use crate::preferences::COLORS;
    use windows_sys::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DwmSetWindowAttribute,
    };
    // Windows 11 takes COLORREF (BGR). Older desktops keep their system theme.
    for (attribute, color) in [
        (DWMWA_CAPTION_COLOR, COLORS[theme.bg]),
        (DWMWA_TEXT_COLOR, COLORS[theme.text]),
        (DWMWA_BORDER_COLOR, COLORS[theme.line]),
    ] {
        unsafe {
            DwmSetWindowAttribute(hwnd, attribute as u32, (&color as *const u32).cast(), 4);
        }
    }
}

use crate::model::{Result, err};
use std::{
    io,
    mem::{size_of, zeroed},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    process::Child,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Networking::WinInet::{
        INTERNET_OPTION_REFRESH, INTERNET_OPTION_SETTINGS_CHANGED, InternetSetOptionW,
    },
    Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
    System::{
        JobObjects::*,
        Threading::{GetCurrentProcess, OpenProcessToken},
    },
};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, KEY_SET_VALUE},
};

pub fn set_proxy(port: Option<u16>) -> Result<()> {
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(
            r"Software\Microsoft\Windows\CurrentVersion\Internet Settings",
            KEY_SET_VALUE,
        )
        .map_err(err)?;
    if let Some(port) = port {
        key.set_value("ProxyServer", &format!("127.0.0.1:{port}"))
            .map_err(err)?;
    }
    key.set_value("ProxyEnable", &u32::from(port.is_some()))
        .map_err(err)?;
    unsafe {
        for option in [INTERNET_OPTION_SETTINGS_CHANGED, INTERNET_OPTION_REFRESH] {
            if InternetSetOptionW(null_mut(), option, null(), 0) == 0 {
                return Err(err(io::Error::last_os_error()));
            }
        }
    }
    Ok(())
}

pub fn clear_owned_proxy(port: u16) -> Result<()> {
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings")
        .map_err(err)?;
    match key.get_value::<String, _>("ProxyServer") {
        Ok(server) if server == format!("127.0.0.1:{port}") => set_proxy(None),
        Err(e) if e.kind() != io::ErrorKind::NotFound => Err(err(e)),
        _ => Ok(()),
    }
}

pub fn recover_tunnel() -> Result<()> {
    if !elevated()? {
        return Err("Для восстановления сети запустите RustBox от имени администратора".into());
    }
    run_recovery_script(include_str!("recovery.ps1"))
}

fn run_recovery_script(script: &str) -> Result<()> {
    use std::{os::windows::process::CommandExt, process::Command};
    use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
    let root = std::env::var_os("SystemRoot").ok_or("Не найден SystemRoot")?;
    let shell = std::path::Path::new(&root).join(r"System32\WindowsPowerShell\v1.0");
    let output = Command::new(shell.join("powershell.exe"))
        .creation_flags(CREATE_NO_WINDOW)
        .env("PSModulePath", shell.join("Modules"))
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            script,
        ])
        .output()
        .map_err(err)?;
    if !output.status.success() {
        return Err(format!(
            "Восстановление сети — {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(())
}

#[test]
fn tunnel_cleanup_is_scoped_to_our_adapter() {
    run_recovery_script(concat!(
        "$recover = {\n",
        include_str!("recovery.ps1"),
        "\n}\n",
        include_str!("recovery.test.ps1"),
    ))
    .unwrap();
}

pub fn elevated() -> Result<bool> {
    unsafe {
        let mut raw = null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw) == 0 {
            return Err(err(io::Error::last_os_error()));
        }
        let token = OwnedHandle::from_raw_handle(raw);
        let mut elevation: TOKEN_ELEVATION = zeroed();
        let mut len = 0;
        if GetTokenInformation(
            token.as_raw_handle(),
            TokenElevation,
            (&mut elevation as *mut TOKEN_ELEVATION).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        ) == 0
        {
            return Err(err(io::Error::last_os_error()));
        }
        Ok(elevation.TokenIsElevated != 0)
    }
}

pub fn job(child: &Child) -> Result<OwnedHandle> {
    unsafe {
        let raw = CreateJobObjectW(null(), null());
        if raw.is_null() {
            return Err(err(io::Error::last_os_error()));
        }
        let job = OwnedHandle::from_raw_handle(raw);
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        if SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        ) == 0
            || AssignProcessToJobObject(raw, child.as_raw_handle()) == 0
        {
            return Err(err(io::Error::last_os_error()));
        }
        Ok(job)
    }
}

pub fn replace(from: &std::path::Path, to: &std::path::Path) -> Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{
        MOVEFILE_REPLACE_EXISTING, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };
    let wide = |p: &std::path::Path| {
        p.as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>()
    };
    unsafe {
        if MoveFileExW(
            wide(from).as_ptr(),
            wide(to).as_ptr(),
            MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH,
        ) == 0
        {
            return Err(err(io::Error::last_os_error()));
        }
    }
    Ok(())
}
