//! Windows helpers: the local shells to offer, an administrator window, and Remote Desktop (mstsc).

/// A local shell that can be opened in a tab: the name shown and the command started.
pub struct Shell {
    pub label: &'static str,
    pub command: &'static str,
}

/// The shells offered in the "+" menu: PowerShell and cmd always, PowerShell 7 when it is installed.
pub fn local_shells() -> Vec<Shell> {
    let mut v = vec![
        Shell { label: "PowerShell", command: "powershell.exe" },
        Shell { label: "Komut İstemi (cmd)", command: "cmd.exe" },
    ];
    if on_path("pwsh.exe") {
        v.push(Shell { label: "PowerShell 7", command: "pwsh.exe" });
    }
    v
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

fn on_path(exe: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|p| std::env::split_paths(&p).any(|d| d.join(exe).is_file()))
}

/// The argument that opens a new window as administrator with a local shell in it.
pub const ADMIN_ARG: &str = "--admin-shell";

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
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Starts this program again as administrator (Windows asks for permission) with `shell` open in it.
#[cfg(windows)]
pub fn open_admin_window(shell: &str) -> Result<(), String> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    if shell.contains('"') {
        return Err("Kabuk adı geçersiz".into());
    }
    let params = format!("{ADMIN_ARG} \"{shell}\"");
    let (verb, file, params) = (wide("runas"), wide(&exe.to_string_lossy()), wide(&params));
    let r = unsafe {
        ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), file.as_ptr(), params.as_ptr(), std::ptr::null(), SW_SHOWNORMAL)
    };
    // Values above 32 mean it started; below, Windows refused or the person said no.
    if r as usize > 32 { Ok(()) } else { Err("Yönetici izni verilmedi".into()) }
}

#[cfg(not(windows))]
pub fn open_admin_window(_shell: &str) -> Result<(), String> {
    Err("Yönetici penceresi yalnız Windows'ta açılır".into())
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
