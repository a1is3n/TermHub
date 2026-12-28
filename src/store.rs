//! Saved data: hosts, keys, snippets, port forwarding rules, known hosts, logs and settings.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Host {
    pub id: u64,
    pub label: String,
    pub group: String,
    pub address: String,
    pub port: u16,
    pub username: String,
    /// Password protected with Windows DPAPI (hex). Empty = ask when connecting.
    pub password_enc: String,
    pub key_id: Option<u64>,
    pub color: usize,
    /// How to connect: SSH in a tab, or Windows Remote Desktop (mstsc) in its own window.
    pub kind: HostKind,
}

/// The connection type of a saved host.
#[derive(Serialize, Deserialize, Clone, Copy, Default, Debug, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum HostKind {
    #[default]
    Ssh,
    Rdp,
}

pub const RDP_PORT: u16 = 3389;

impl Host {
    pub fn is_rdp(&self) -> bool {
        self.kind == HostKind::Rdp
    }

    pub fn title(&self) -> String {
        if self.label.trim().is_empty() {
            self.address.clone()
        } else {
            self.label.clone()
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct SshKey {
    pub id: u64,
    pub label: String,
    pub path: String,
    pub passphrase_enc: String,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
#[serde(default)]
pub struct Snippet {
    pub id: u64,
    pub name: String,
    pub script: String,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
#[serde(default)]
pub struct Forward {
    pub id: u64,
    pub label: String,
    pub host_id: Option<u64>,
    pub bind_port: u16,
    pub dest_host: String,
    pub dest_port: u16,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug, PartialEq)]
#[serde(default)]
pub struct KnownHost {
    pub host: String,
    pub key_type: String,
    pub fingerprint: String,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct LogEntry {
    pub time: String,
    pub host: String,
    pub message: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// Default font size 14, range 4..=40.
    pub font_size: f32,
    /// Default scrollback 40000 lines.
    pub scrollback: usize,
    /// Keep-alive 60 s.
    pub keepalive: u32,
    pub scheme: usize,
    /// Terminal font (name from theme::TERMINAL_FONTS).
    pub font: String,
    pub local_shell: String,
    /// Open a local terminal tab when the program starts.
    pub local_on_start: bool,
}

pub const DEFAULT_FONT_SIZE: f32 = 14.0;
pub const MIN_FONT_SIZE: f32 = 4.0;
pub const MAX_FONT_SIZE: f32 = 40.0;
pub const DEFAULT_SCROLLBACK: usize = 40_000;
pub const DEFAULT_KEEPALIVE: u32 = 60;
pub const DEFAULT_PORT: u16 = 22;

impl Default for Settings {
    fn default() -> Self {
        Self {
            font_size: DEFAULT_FONT_SIZE,
            scrollback: DEFAULT_SCROLLBACK,
            keepalive: DEFAULT_KEEPALIVE,
            scheme: 0,
            font: "Consolas".into(),
            local_shell: if cfg!(windows) {
                "powershell.exe".into()
            } else {
                std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".into())
            },
            local_on_start: true,
        }
    }
}

/// Backups of the vault to a folder (see `backup.rs`). Never itself part of a backup.
#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct BackupConfig {
    /// Folder the backup file is written to, e.g. "G:\My Drive\TermHub". Empty = none.
    pub dir: String,
    /// The backup password, DPAPI-protected like the others, so automatic backups can run.
    pub pass_enc: String,
    /// Write a new backup a few seconds after each change.
    pub auto: bool,
    /// Include colours, font and terminal settings.
    pub with_settings: bool,
    /// When the last backup was written (shown in Settings).
    pub last: String,
}

#[derive(Serialize, Deserialize, Clone, Default, Debug)]
#[serde(default)]
pub struct Store {
    pub hosts: Vec<Host>,
    pub keys: Vec<SshKey>,
    pub snippets: Vec<Snippet>,
    pub forwards: Vec<Forward>,
    pub known_hosts: Vec<KnownHost>,
    pub logs: Vec<LogEntry>,
    pub settings: Settings,
    pub next_id: u64,
    /// Quick connections typed without saving a host ("user@host:port"), newest first.
    pub recent: Vec<String>,
    pub backup: BackupConfig,
    /// Logos of the headings in the host list: heading ("rdp", "ssh", "ssh/Group") to the PNG's
    /// name in `icon_dir`.
    pub icons: std::collections::BTreeMap<String, String>,
    /// Keyboard shortcuts changed by the person: action to keys ("Ctrl+Shift+T"), empty for none.
    pub shortcuts: std::collections::BTreeMap<String, String>,
    /// Quick Remote Desktop connections, newest first.
    pub recent_rdp: Vec<String>,
    #[serde(skip)]
    pub demo: bool,
    /// Goes up at every save: the automatic backup watches it.
    #[serde(skip)]
    pub revision: std::cell::Cell<u64>,
    /// Set when `data.json` could not be read: shown to the person once. If the file could not be
    /// read at all (not missing, not broken), nothing is saved so it is never overwritten.
    #[serde(skip)]
    pub load_error: Option<String>,
    #[serde(skip)]
    read_only: bool,
}

/// Where imported key files are written.
pub fn key_dir() -> PathBuf {
    data_path().with_file_name("keys")
}

/// Where the headings' logos are kept.
pub fn icon_dir() -> PathBuf {
    data_path().with_file_name("icons")
}

pub fn data_path() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("TermHub").join("data.json")
}

impl Store {
    pub fn load() -> Self {
        let path = data_path();
        match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str(&text) {
                Ok(store) => store,
                Err(e) => {
                    // Broken file: keep it aside under a new name instead of overwriting it with
                    // an empty vault at the next save.
                    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
                    let backup = path.with_extension(format!("json.bozuk-{stamp}"));
                    let msg = match std::fs::rename(&path, &backup) {
                        Ok(()) => format!("data.json okunamadı ({e}); dosya {} olarak saklandı, boş kasa ile açıldı.", backup.display()),
                        Err(re) => {
                            return Store {
                                load_error: Some(format!("data.json okunamadı ({e}) ve yedeklenemedi ({re}); değişiklikler kaydedilmeyecek.")),
                                read_only: true,
                                ..Default::default()
                            };
                        }
                    };
                    Store { load_error: Some(msg), ..Default::default() }
                }
            },
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Store::default(),
            Err(e) => Store {
                load_error: Some(format!("data.json okunamadı ({e}); değişiklikler kaydedilmeyecek.")),
                read_only: true,
                ..Default::default()
            },
        }
    }

    /// False when `save` does nothing here.
    pub fn can_save(&self) -> bool {
        !self.demo && !self.read_only
    }

    pub fn save(&self) {
        if !self.can_save() {
            return;
        }
        self.revision.set(self.revision.get() + 1);
        let path = data_path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let tmp = path.with_extension("json.tmp");
            if std::fs::write(&tmp, text).is_ok() {
                let _ = std::fs::rename(&tmp, &path);
            }
        }
    }

    pub fn new_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    pub fn log(&mut self, host: &str, message: impl Into<String>) {
        self.logs.push(LogEntry {
            time: chrono::Local::now().format("%d.%m.%Y %H:%M:%S").to_string(),
            host: host.to_string(),
            message: message.into(),
        });
        if self.logs.len() > 2000 {
            let extra = self.logs.len() - 2000;
            self.logs.drain(0..extra);
        }
    }

    pub fn host(&self, id: u64) -> Option<&Host> {
        self.hosts.iter().find(|h| h.id == id)
    }

    pub fn key(&self, id: u64) -> Option<&SshKey> {
        self.keys.iter().find(|k| k.id == id)
    }

    /// Sample data shown only in screenshot mode; never saved.
    pub fn demo() -> Self {
        let mut s = Store { demo: true, ..Default::default() };
        let rows = [
            ("Web sunucusu", "Üretim", "192.168.1.20", "deploy", 2),
            ("Veritabanı", "Üretim", "192.168.1.30", "postgres", 4),
            ("Yedekleme", "Üretim", "10.0.0.15", "backup", 1),
            ("Test makinesi", "Geliştirme", "test.local", "dev", 0),
            ("Raspberry Pi", "Ev", "raspberrypi.local", "pi", 5),
            ("NAS", "Ev", "192.168.0.50", "admin", 3),
        ];
        for (label, group, addr, user, color) in rows {
            let id = s.new_id();
            s.hosts.push(Host {
                id,
                label: label.into(),
                group: group.into(),
                address: addr.into(),
                port: DEFAULT_PORT,
                username: user.into(),
                color,
                ..Default::default()
            });
        }
        for (name, script) in [
            ("Disk durumu", "df -h"),
            ("Sistem güncelle", "sudo apt update && sudo apt upgrade -y"),
            ("Bellek", "free -m"),
        ] {
            let id = s.new_id();
            s.snippets.push(Snippet { id, name: name.into(), script: script.into() });
        }
        s
    }
}

// ---------- secrets ----------

#[cfg(windows)]
mod dpapi {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CryptProtectData, CryptUnprotectData,
    };

    pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
        unsafe {
            let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
            let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
            let ok = CryptProtectData(
                &input,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                &mut out,
            );
            if ok == 0 || out.pbData.is_null() {
                return None;
            }
            let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            LocalFree(out.pbData as _);
            Some(v)
        }
    }

    pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
        unsafe {
            let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
            let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
            let ok = CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                &mut out,
            );
            if ok == 0 || out.pbData.is_null() {
                return None;
            }
            let v = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
            LocalFree(out.pbData as _);
            Some(v)
        }
    }
}

#[cfg(not(windows))]
mod dpapi {
    pub fn protect(data: &[u8]) -> Option<Vec<u8>> {
        Some(data.to_vec())
    }
    pub fn unprotect(data: &[u8]) -> Option<Vec<u8>> {
        Some(data.to_vec())
    }
}

pub fn protect(secret: &str) -> String {
    if secret.is_empty() {
        return String::new();
    }
    match dpapi::protect(secret.as_bytes()) {
        Some(bytes) => bytes.iter().map(|b| format!("{b:02x}")).collect(),
        None => String::new(),
    }
}

pub fn unprotect(hex: &str) -> Option<String> {
    if hex.is_empty() {
        return None;
    }
    let bytes: Option<Vec<u8>> = (0..hex.len() / 2)
        .map(|i| u8::from_str_radix(hex.get(i * 2..i * 2 + 2)?, 16).ok())
        .collect();
    let plain = dpapi::unprotect(&bytes?)?;
    String::from_utf8(plain).ok()
}
