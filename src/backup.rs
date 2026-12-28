//! Vault backup: everything needed to work from another computer (hosts with their passwords,
//! key files with their passphrases, snippets, port forwarding rules, known hosts and,
//! optionally, the look), in one file sealed with a backup password.
//!
//! Saved passwords are protected with Windows DPAPI, which only this Windows user on this
//! computer can open; a backup therefore opens them and seals the lot with the backup password
//! instead (Argon2id + AES-256-GCM). The file can sit in a synced folder (Google Drive for
//! desktop, OneDrive ...) and be imported on the other computer.

use crate::store::{self, Forward, Host, KnownHost, Settings, Snippet, SshKey, Store};
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// The backup file's name inside the chosen folder.
pub const FILE_NAME: &str = "TermHub-kasa.thbak";
pub const MIN_PASSWORD: usize = 8;

const FORMAT: &str = "termhub-backup";
const VERSION: u32 = 1;
// Argon2id: 64 MiB, 3 passes (OWASP's suggestion is at least 19 MiB / 2 passes).
const M_KIB: u32 = 64 * 1024;
const T_COST: u32 = 3;
const P_COST: u32 = 1;

/// The file on disk: readable header, sealed contents.
#[derive(Serialize, Deserialize)]
struct Envelope {
    format: String,
    version: u32,
    kdf: String,
    m_kib: u32,
    t: u32,
    p: u32,
    salt: String,
    nonce: String,
    data: String,
}

/// What is inside, with secrets in plain text (only ever in memory or sealed).
#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct Payload {
    pub created: String,
    pub hosts: Vec<BHost>,
    pub keys: Vec<BKey>,
    pub snippets: Vec<Snippet>,
    pub forwards: Vec<Forward>,
    pub known_hosts: Vec<KnownHost>,
    pub settings: Option<Settings>,
}

#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct BHost {
    pub id: u64,
    pub label: String,
    pub group: String,
    pub address: String,
    pub port: u16,
    pub username: String,
    pub password: String,
    pub key_id: Option<u64>,
    pub color: usize,
    pub kind: store::HostKind,
}

#[derive(Serialize, Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct BKey {
    pub id: u64,
    pub label: String,
    /// The key file's own name (no folder).
    pub file_name: String,
    /// The key file's contents, hex.
    pub content: String,
    pub passphrase: String,
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    (0..s.len() / 2).map(|i| u8::from_str_radix(s.get(i * 2..i * 2 + 2)?, 16).ok()).collect()
}

fn derive(password: &str, salt: &[u8], m: u32, t: u32, p: u32) -> Result<[u8; 32], String> {
    let params = argon2::Params::new(m, t, p, Some(32)).map_err(|e| e.to_string())?;
    let a = argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params);
    let mut key = [0u8; 32];
    a.hash_password_into(password.as_bytes(), salt, &mut key).map_err(|e| e.to_string())?;
    Ok(key)
}

/// Gather the vault, opening the DPAPI-protected secrets. Returns warnings for anything
/// that could not be included (a key file that is gone, a password this user cannot open).
pub fn collect(s: &Store, with_settings: bool) -> (Payload, Vec<String>) {
    let mut warn = Vec::new();
    let hosts = s
        .hosts
        .iter()
        .map(|h| {
            let password = if h.password_enc.is_empty() {
                String::new()
            } else {
                store::unprotect(&h.password_enc).unwrap_or_else(|| {
                    warn.push(format!("“{}” sunucusunun parolası açılamadı, yedeğe girmedi", h.title()));
                    String::new()
                })
            };
            BHost {
                id: h.id,
                label: h.label.clone(),
                group: h.group.clone(),
                address: h.address.clone(),
                port: h.port,
                username: h.username.clone(),
                password,
                key_id: h.key_id,
                color: h.color,
                kind: h.kind,
            }
        })
        .collect();
    let keys = s
        .keys
        .iter()
        .filter_map(|k| {
            let path = Path::new(k.path.trim());
            let content = match std::fs::read(path) {
                Ok(c) => c,
                Err(e) => {
                    warn.push(format!("“{}” anahtarı okunamadı ({}): {e}", k.label, k.path));
                    return None;
                }
            };
            let passphrase = if k.passphrase_enc.is_empty() {
                String::new()
            } else {
                store::unprotect(&k.passphrase_enc).unwrap_or_else(|| {
                    warn.push(format!("“{}” anahtarının parolası açılamadı", k.label));
                    String::new()
                })
            };
            let file_name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| "id_key".into());
            Some(BKey { id: k.id, label: k.label.clone(), file_name, content: hex(&content), passphrase })
        })
        .collect();
    let p = Payload {
        created: String::new(),
        hosts,
        keys,
        snippets: s.snippets.clone(),
        forwards: s.forwards.clone(),
        known_hosts: s.known_hosts.clone(),
        settings: with_settings.then(|| s.settings.clone()),
    };
    (p, warn)
}

/// Seal a payload with the backup password.
pub fn seal(p: &Payload, password: &str) -> Result<Vec<u8>, String> {
    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 12];
    getrandom::fill(&mut salt).map_err(|e| e.to_string())?;
    getrandom::fill(&mut nonce).map_err(|e| e.to_string())?;
    let key = derive(password, &salt, M_KIB, T_COST, P_COST)?;
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
    let plain = serde_json::to_vec(p).map_err(|e| e.to_string())?;
    let sealed = cipher
        .encrypt(&Nonce::from(nonce), plain.as_slice())
        .map_err(|_| "şifrelenemedi".to_string())?;
    let env = Envelope {
        format: FORMAT.into(),
        version: VERSION,
        kdf: "argon2id".into(),
        m_kib: M_KIB,
        t: T_COST,
        p: P_COST,
        salt: hex(&salt),
        nonce: hex(&nonce),
        data: hex(&sealed),
    };
    serde_json::to_vec_pretty(&env).map_err(|e| e.to_string())
}

/// Open a backup file's bytes with the backup password.
pub fn open(bytes: &[u8], password: &str) -> Result<Payload, String> {
    let env: Envelope = serde_json::from_slice(bytes).map_err(|_| "Bu bir TermHub yedek dosyası değil".to_string())?;
    if env.format != FORMAT || env.kdf != "argon2id" {
        return Err("Bu bir TermHub yedek dosyası değil".into());
    }
    if env.version > VERSION {
        return Err("Yedek, TermHub'ın daha yeni bir sürümüyle alınmış; önce programı güncelleyin".into());
    }
    // Refuse absurd costs so a crafted file cannot ask for gigabytes of memory.
    if env.m_kib > 1024 * 1024 || env.t > 20 || env.p > 16 {
        return Err("Yedek dosyası bozuk".into());
    }
    let bad = || "Yedek dosyası bozuk".to_string();
    let salt = unhex(&env.salt).ok_or_else(bad)?;
    let nonce: [u8; 12] = unhex(&env.nonce).ok_or_else(bad)?.try_into().map_err(|_| bad())?;
    let data = unhex(&env.data).ok_or_else(bad)?;
    let key = derive(password, &salt, env.m_kib, env.t, env.p)?;
    let cipher = Aes256Gcm::new_from_slice(&key).map_err(|e| e.to_string())?;
    let plain = cipher
        .decrypt(&Nonce::from(nonce), data.as_slice())
        .map_err(|_| "Yedek parolası yanlış (ya da dosya bozuk)".to_string())?;
    serde_json::from_slice(&plain).map_err(|e| format!("Yedek okunamadı: {e}"))
}

/// Write a backup into `dir` (atomically: a half-written file never replaces a good one).
/// The folder is made only when `create` is set: an automatic backup must not make a folder
/// out of a path that is still being typed.
pub fn write(dir: &Path, sealed: &[u8], create: bool) -> Result<PathBuf, String> {
    if create {
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    } else if !dir.is_dir() {
        return Err(format!("{} klasörü yok; “Şimdi yedekle” ile oluşturulur", dir.display()));
    }
    let path = dir.join(FILE_NAME);
    let tmp = dir.join(format!("{FILE_NAME}.tmp"));
    std::fs::write(&tmp, sealed).map_err(|e| format!("{}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, &path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(path)
}

/// What an import did, for the message shown afterwards.
#[derive(Default, Debug, PartialEq)]
pub struct Summary {
    pub hosts_new: usize,
    pub hosts_updated: usize,
    pub keys_new: usize,
    pub snippets: usize,
    pub forwards: usize,
    pub known_new: usize,
    /// Known hosts whose key here differs from the backup's: this computer's is kept.
    pub known_conflicts: Vec<String>,
    pub settings: bool,
    pub warnings: Vec<String>,
}

impl Summary {
    pub fn text(&self) -> String {
        let mut parts = vec![format!("{} yeni sunucu, {} güncellendi", self.hosts_new, self.hosts_updated)];
        if self.keys_new > 0 {
            parts.push(format!("{} anahtar", self.keys_new));
        }
        if self.snippets > 0 {
            parts.push(format!("{} komut parçası", self.snippets));
        }
        if self.forwards > 0 {
            parts.push(format!("{} yönlendirme", self.forwards));
        }
        if self.known_new > 0 {
            parts.push(format!("{} bilinen sunucu", self.known_new));
        }
        if self.settings {
            parts.push("görünüm ayarları".into());
        }
        let mut t = parts.join(", ");
        if !self.known_conflicts.is_empty() {
            t.push_str(&format!(
                ". Anahtarı farklı olduğu için bu bilgisayardaki kayıt korundu: {}",
                self.known_conflicts.join(", ")
            ));
        }
        for w in &self.warnings {
            t.push_str(&format!(". {w}"));
        }
        t
    }
}

fn same_host(h: &Host, b: &BHost) -> bool {
    h.kind == b.kind
        && h.address.trim().eq_ignore_ascii_case(b.address.trim())
        && h.username.trim() == b.username.trim()
        && (if h.port == 0 { store::DEFAULT_PORT } else { h.port }) == (if b.port == 0 { store::DEFAULT_PORT } else { b.port })
}

/// A file name for an imported key in `dir` that does not overwrite a different file.
fn key_file(dir: &Path, name: &str, content: &[u8]) -> PathBuf {
    let name = if crate::sftp::safe_local_name(name) { name.to_string() } else { "id_key".to_string() };
    for n in 0.. {
        let candidate = if n == 0 { dir.join(&name) } else { dir.join(format!("{name}-{n}")) };
        match std::fs::read(&candidate) {
            Ok(existing) if existing == content => return candidate,
            Ok(_) => continue,
            Err(_) => return candidate,
        }
    }
    unreachable!()
}

/// Merge a backup into this vault. Nothing here is deleted: hosts are matched by
/// user@address:port and updated, the rest is added when it is not here yet.
/// Key files are written to `key_dir`.
pub fn apply(s: &mut Store, p: Payload, key_dir: &Path) -> Summary {
    let mut sum = Summary::default();
    // Keys first: hosts point at them.
    let mut key_map = std::collections::HashMap::new();
    for k in p.keys {
        let Some(content) = unhex(&k.content) else {
            sum.warnings.push(format!("“{}” anahtarı bozuk, alınmadı", k.label));
            continue;
        };
        // Already here (same file contents)?
        let existing = s.keys.iter().find(|e| std::fs::read(e.path.trim()).is_ok_and(|c| c == content)).map(|e| e.id);
        let id = match existing {
            Some(id) => {
                if !k.passphrase.is_empty()
                    && let Some(e) = s.keys.iter_mut().find(|e| e.id == id)
                {
                    e.passphrase_enc = store::protect(&k.passphrase);
                }
                id
            }
            None => {
                if let Err(e) = std::fs::create_dir_all(key_dir) {
                    sum.warnings.push(format!("{}: {e}", key_dir.display()));
                    continue;
                }
                let path = key_file(key_dir, &k.file_name, &content);
                if !path.exists()
                    && let Err(e) = std::fs::write(&path, &content)
                {
                    sum.warnings.push(format!("{}: {e}", path.display()));
                    continue;
                }
                let id = s.new_id();
                s.keys.push(SshKey {
                    id,
                    label: k.label,
                    path: path.display().to_string(),
                    passphrase_enc: store::protect(&k.passphrase),
                });
                sum.keys_new += 1;
                id
            }
        };
        key_map.insert(k.id, id);
    }
    let mut host_map = std::collections::HashMap::new();
    for b in p.hosts {
        let key_id = b.key_id.and_then(|k| key_map.get(&k).copied());
        let id = match s.hosts.iter_mut().find(|h| same_host(h, &b)) {
            Some(h) => {
                h.label = b.label;
                h.group = b.group;
                h.color = b.color;
                if key_id.is_some() {
                    h.key_id = key_id;
                }
                if !b.password.is_empty() {
                    h.password_enc = store::protect(&b.password);
                }
                sum.hosts_updated += 1;
                h.id
            }
            None => {
                let id = s.new_id();
                s.hosts.push(Host {
                    id,
                    label: b.label,
                    group: b.group,
                    address: b.address,
                    port: b.port,
                    username: b.username,
                    password_enc: store::protect(&b.password),
                    key_id,
                    color: b.color,
                    kind: b.kind,
                });
                sum.hosts_new += 1;
                id
            }
        };
        host_map.insert(b.id, id);
    }
    for sn in p.snippets {
        match s.snippets.iter_mut().find(|e| e.name == sn.name) {
            Some(e) => e.script = sn.script,
            None => {
                let id = s.new_id();
                s.snippets.push(Snippet { id, ..sn });
                sum.snippets += 1;
            }
        }
    }
    for f in p.forwards {
        let host_id = f.host_id.and_then(|h| host_map.get(&h).copied());
        match s.forwards.iter_mut().find(|e| e.bind_port == f.bind_port && e.dest_host == f.dest_host && e.dest_port == f.dest_port) {
            Some(e) => {
                e.label = f.label;
                if host_id.is_some() {
                    e.host_id = host_id;
                }
            }
            None => {
                let id = s.new_id();
                s.forwards.push(Forward { id, host_id, ..f });
                sum.forwards += 1;
            }
        }
    }
    for k in p.known_hosts {
        match s.known_hosts.iter().find(|e| e.host == k.host && e.key_type == k.key_type) {
            Some(e) if e.fingerprint == k.fingerprint => {}
            Some(_) => sum.known_conflicts.push(k.host),
            None => {
                s.known_hosts.push(k);
                sum.known_new += 1;
            }
        }
    }
    if let Some(st) = p.settings {
        s.settings = st;
        sum.settings = true;
    }
    sum
}

/// Google Drive for desktop folders on this computer ("G:\My Drive", "G:\Drive'ım", or the
/// mirrored folder in the user's home), each with a TermHub folder inside.
pub fn drive_folders() -> Vec<PathBuf> {
    const NAMES: [&str; 3] = ["My Drive", "Drive'ım", "Google Drive"];
    let mut roots: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        for l in b'D'..=b'Z' {
            roots.push(PathBuf::from(format!("{}:\\", l as char)));
        }
    }
    if let Some(h) = dirs::home_dir() {
        roots.push(h);
    }
    let mut out = Vec::new();
    for r in roots {
        for n in NAMES {
            let p = r.join(n);
            if p.is_dir() {
                out.push(p.join("TermHub"));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Payload {
        Payload {
            created: "16.12.2026".into(),
            hosts: vec![BHost {
                id: 7,
                label: "Web".into(),
                address: "10.0.0.5".into(),
                port: 22,
                username: "root".into(),
                password: "çok-gizli".into(),
                key_id: Some(3),
                ..Default::default()
            }],
            keys: vec![BKey { id: 3, label: "anahtar".into(), file_name: "id_ed25519".into(), content: hex(b"-----BEGIN-----\nabc\n"), passphrase: "pp".into() }],
            known_hosts: vec![KnownHost { host: "10.0.0.5".into(), key_type: "ssh-ed25519".into(), fingerprint: "SHA256:x".into() }],
            ..Default::default()
        }
    }

    #[test]
    fn seal_and_open() {
        let p = sample();
        let sealed = seal(&p, "yedek-parolasi").unwrap();
        let text = String::from_utf8_lossy(&sealed);
        assert!(!text.contains("çok-gizli") && !text.contains("10.0.0.5"), "secrets must not be readable");
        assert_eq!(open(&sealed, "yedek-parolasi").unwrap(), p);
        assert!(open(&sealed, "yanlis-parola").is_err());
        let mut broken = sealed.clone();
        let i = broken.len() - 10;
        broken[i] = if broken[i] == b'0' { b'1' } else { b'0' };
        assert!(open(&broken, "yedek-parolasi").is_err());
        assert!(open(b"{}", "x").is_err());
    }

    #[test]
    fn import_merges_without_duplicates() {
        let dir = std::env::temp_dir().join(format!("termhub-test-{}", std::process::id()));
        let mut s = Store::default();
        let first = apply(&mut s, sample(), &dir);
        assert_eq!((first.hosts_new, first.keys_new, first.known_new), (1, 1, 1));
        assert_eq!(s.hosts[0].key_id, Some(s.keys[0].id));
        assert_eq!(std::fs::read(&s.keys[0].path).unwrap(), b"-----BEGIN-----\nabc\n");
        // The same backup again: nothing new, the host is updated in place.
        let again = apply(&mut s, sample(), &dir);
        assert_eq!((again.hosts_new, again.hosts_updated, again.keys_new, again.known_new), (0, 1, 0, 0));
        assert_eq!((s.hosts.len(), s.keys.len(), s.known_hosts.len()), (1, 1, 1));
        // A changed host key here is kept, and reported.
        s.known_hosts[0].fingerprint = "SHA256:baska".into();
        let conflict = apply(&mut s, sample(), &dir);
        assert_eq!(conflict.known_conflicts, vec!["10.0.0.5".to_string()]);
        assert_eq!(s.known_hosts[0].fingerprint, "SHA256:baska");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
