//! Windows helpers: the local shells to offer and Remote Desktop (mstsc).

/// A local shell in the "+" menu: the name shown, the command started, and whether it opens as
/// administrator.
pub struct Shell {
    /// Its name among the shortcuts.
    pub id: &'static str,
    pub label: &'static str,
    pub command: &'static str,
    pub admin: bool,
}

pub const LOCAL_SHELLS: [Shell; 4] = [
    Shell { id: "cmd", label: "cmd", command: "cmd.exe", admin: false },
    Shell { id: "cmd-admin", label: "cmd yönetici", command: "cmd.exe", admin: true },
    Shell { id: "powershell", label: "PowerShell", command: "powershell.exe", admin: false },
    Shell { id: "powershell-admin", label: "PowerShell yönetici", command: "powershell.exe", admin: true },
];

/// The administrator shell with this id.
pub fn admin_shell(id: &str) -> Option<&'static Shell> {
    LOCAL_SHELLS.iter().find(|s| s.admin && s.id == id)
}

/// The tab title for a shell command: "PowerShell", "cmd", or the program's name.
pub fn shell_title(command: &str) -> String {
    let prog = command.split_whitespace().next().unwrap_or(command);
    let stem = std::path::Path::new(prog).file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    match stem.as_str() {
        "powershell" => "PowerShell".into(),
        "pwsh" => "PowerShell 7".into(),
        "cmd" => "cmd".into(),
        "" => "Yerel terminal".into(),
        other => other.to_string(),
    }
}

/// Asks for a PNG file with the system's own dialog, on its own thread; `done` gets the choice.
pub fn pick_png(done: impl FnOnce(Option<std::path::PathBuf>) + Send + 'static) {
    std::thread::spawn(move || done(open_dialog()));
}

#[cfg(windows)]
fn open_dialog() -> Option<std::path::PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_HIDEREADONLY, OFN_NOCHANGEDIR, OPENFILENAMEW};
    use windows::core::{PCWSTR, PWSTR, w};
    let mut file = vec![0u16; 4096];
    let filter = wide("PNG resmi (*.png)\0*.png\0");
    let mut o = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: PWSTR(file.as_mut_ptr()),
        nMaxFile: file.len() as u32,
        lpstrTitle: w!("Logo seç (PNG)"),
        Flags: OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_HIDEREADONLY | OFN_NOCHANGEDIR,
        ..Default::default()
    };
    if !unsafe { GetOpenFileNameW(&mut o) }.as_bool() {
        return None;
    }
    let len = file.iter().position(|c| *c == 0).unwrap_or(file.len());
    Some(std::ffi::OsString::from_wide(&file[..len]).into())
}

#[cfg(not(windows))]
fn open_dialog() -> Option<std::path::PathBuf> {
    let out = std::process::Command::new("zenity").args(["--file-selection", "--file-filter=*.png"]).output().ok()?;
    let path = String::from_utf8(out.stdout).ok()?;
    Some(path.trim_end().into()).filter(|_| out.status.success())
}

/// True when this program runs as administrator (elevated).
#[cfg(windows)]
pub fn is_admin() -> bool {
    unsafe { windows_sys::Win32::UI::Shell::IsUserAnAdmin() != 0 }
}

#[cfg(not(windows))]
pub fn is_admin() -> bool {
    false
}

#[cfg(windows)]
pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// The .rdp file for a host: address, port and user name. No password is ever written into it.
pub fn rdp_file(address: &str, port: u16, username: &str) -> String {
    let full = if port == 0 || port == crate::store::RDP_PORT { address.to_string() } else { format!("{address}:{port}") };
    let mut s = format!("full address:s:{full}\r\n");
    if !username.is_empty() {
        s.push_str(&format!("username:s:{username}\r\n"));
    }
    // With a saved password Windows does not ask again; without one mstsc asks as usual.
    s.push_str("prompt for credentials:i:0\r\n");
    s
}

/// A value that cannot break a line of the .rdp file or the credential name.
fn rdp_safe(s: &str) -> bool {
    !s.chars().any(|c| c.is_control())
}

/// Opens Windows Remote Desktop for a host. The password, if given, goes to the Windows credential
/// store for this sign-in session only (as "TERMSRV/address"), never into a file.
#[cfg(windows)]
pub fn open_rdp(id: u64, address: &str, port: u16, username: &str, password: Option<&str>) -> Result<(), String> {
    let address = address.trim();
    let username = username.trim();
    if address.is_empty() || !rdp_safe(address) || address.contains([' ', '/', '\\']) || !rdp_safe(username) {
        return Err("Adres ya da kullanıcı adı geçersiz".into());
    }
    if let (Some(pw), false) = (password, username.is_empty()) {
        save_credential(&format!("TERMSRV/{address}"), username, pw)?;
    }
    let dir = std::env::temp_dir().join("TermHub");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let path = dir.join(format!("rdp-{id}.rdp"));
    // mstsc reads .rdp files as UTF-16 with a byte order mark (Turkish letters in user names).
    let mut bytes = vec![0xFF, 0xFE];
    for u in rdp_file(address, port, username).encode_utf16() {
        bytes.extend_from_slice(&u.to_le_bytes());
    }
    std::fs::write(&path, bytes).map_err(|e| e.to_string())?;
    std::process::Command::new("mstsc.exe").arg(&path).spawn().map(|_| ()).map_err(|e| format!("mstsc başlatılamadı: {e}"))
}

#[cfg(not(windows))]
pub fn open_rdp(_id: u64, _address: &str, _port: u16, _username: &str, _password: Option<&str>) -> Result<(), String> {
    Err("Uzak Masaüstü yalnız Windows'ta açılır".into())
}

#[cfg(windows)]
fn save_credential(target: &str, user: &str, password: &str) -> Result<(), String> {
    use windows_sys::Win32::Security::Credentials::{CRED_PERSIST_SESSION, CRED_TYPE_GENERIC, CREDENTIALW, CredWriteW};
    let mut target = wide(target);
    let mut user = wide(user);
    let mut blob: Vec<u8> = password.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
    let cred = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: target.as_mut_ptr(),
        UserName: user.as_mut_ptr(),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_SESSION,
        ..Default::default()
    };
    let ok = unsafe { CredWriteW(&cred, 0) } != 0;
    blob.iter_mut().for_each(|b| *b = 0);
    if ok { Ok(()) } else { Err("Parola Windows kimlik bilgilerine yazılamadı".into()) }
}

#[cfg(test)]
mod tests {
    use super::{rdp_file, shell_title};

    #[test]
    fn rdp_file_has_no_password() {
        assert_eq!(rdp_file("10.0.0.5", 3389, "ali"), "full address:s:10.0.0.5\r\nusername:s:ali\r\nprompt for credentials:i:0\r\n");
        assert!(rdp_file("h", 3390, "").starts_with("full address:s:h:3390\r\nprompt"));
    }

    #[test]
    fn shell_titles() {
        assert_eq!(shell_title("cmd.exe"), "cmd");
        assert_eq!(shell_title("powershell.exe"), "PowerShell");
        assert_eq!(shell_title("C:\\x\\pwsh.exe -NoLogo"), "PowerShell 7");
    }
}
