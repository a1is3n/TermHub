//! SFTP: a worker thread with its own SSH connection, and a two-pane (this computer / server) view.

use crate::session::{Prompt, Reply, SshTarget, connect_ssh};
use crate::store::KnownHost;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};

#[derive(Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
}

pub enum Job {
    List(String),
    /// `name` comes from the server: checked with [`safe_local_name`] before use.
    Download { remote: String, local_dir: PathBuf, name: String },
    Upload { local: PathBuf, remote: String },
    Mkdir(String),
    Delete { path: String, is_dir: bool },
}

pub struct SftpShared {
    pub connected: bool,
    pub prompt: Option<Prompt>,
    pub closed: Option<String>,
    pub cwd: String,
    pub entries: Vec<Entry>,
    pub busy: Option<String>,
    pub message: String,
    pub new_known: Vec<KnownHost>,
    pub refresh_local: bool,
}

pub struct Sftp {
    pub shared: Arc<Mutex<SftpShared>>,
    tx: Sender<Job>,
    reply_tx: Sender<Reply>,
}

impl Sftp {
    pub fn start(target: SshTarget, ctx: egui::Context) -> Self {
        let shared = Arc::new(Mutex::new(SftpShared {
            connected: false,
            prompt: None,
            closed: None,
            cwd: String::new(),
            entries: Vec::new(),
            busy: Some("Bağlanıyor…".into()),
            message: String::new(),
            new_known: Vec::new(),
            refresh_local: false,
        }));
        let (tx, rx) = mpsc::channel();
        let (reply_tx, reply_rx) = mpsc::channel();
        let sh = shared.clone();
        std::thread::spawn(move || {
            let r = crate::session::runtime().and_then(|rt| rt.block_on(worker(&target, &sh, &rx, &reply_rx, &ctx)));
            if let Err(e) = r
                && let Ok(mut s) = sh.lock() {
                    s.closed = Some(e);
                    s.busy = None;
                    s.connected = false;
                }
            ctx.request_repaint();
        });
        Sftp { shared, tx, reply_tx }
    }

    pub fn job(&self, j: Job) {
        let _ = self.tx.send(j);
    }

    pub fn reply(&self, r: Reply) {
        if let Ok(mut s) = self.shared.lock() {
            s.prompt = None;
        }
        let _ = self.reply_tx.send(r);
    }
}

impl Drop for Sftp {
    fn drop(&mut self) {
        let _ = self.reply_tx.send(Reply::Accept(false));
    }
}

/// New remote folders get mode 493 (0o755).
pub const NEW_DIR_MODE: u32 = 493;

/// Suffix for a file that is still being transferred; renamed to the real name when complete.
const PART: &str = ".termhub-part";

/// Whether a file name sent by the server can be used as a file name here: one plain name,
/// nothing that climbs out of the folder (`..`, `/`, `\`, a drive), no NTFS stream (`:`),
/// no control characters, no reserved Windows device name.
pub fn safe_local_name(name: &str) -> bool {
    if name.is_empty() || name == "." || name == ".." || name.len() > 255 {
        return false;
    }
    if name.chars().any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|')) {
        return false;
    }
    // Windows quietly drops trailing dots and spaces ("x." is "x").
    if name.ends_with('.') || name.ends_with(' ') {
        return false;
    }
    let stem = name.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit());
    !reserved
}

fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('/') { format!("{dir}{name}") } else { format!("{dir}/{name}") }
}

pub fn parent(dir: &str) -> String {
    let t = dir.trim_end_matches('/');
    match t.rfind('/') {
        Some(0) | None => "/".into(),
        Some(i) => t[..i].to_string(),
    }
}

async fn list_remote(sftp: &russh_sftp::client::SftpSession, dir: String) -> Result<Vec<Entry>, String> {
    let rd = sftp.read_dir(dir).await.map_err(|e| format!("Klasör okunamadı: {e}"))?;
    let mut v: Vec<Entry> = rd
        .filter_map(|e| {
            let name = e.file_name();
            if name == "." || name == ".." {
                return None;
            }
            let size = e.metadata().size.unwrap_or(0);
            Some(Entry { name, is_dir: e.file_type().is_dir(), size })
        })
        .collect();
    v.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    Ok(v)
}

async fn worker(
    t: &SshTarget,
    sh: &Arc<Mutex<SftpShared>>,
    rx: &Receiver<Job>,
    reply_rx: &Receiver<Reply>,
    ctx: &egui::Context,
) -> Result<(), String> {
    use russh_sftp::client::SftpSession;
    use tokio::io::AsyncWriteExt;
    let ask = |p: Prompt| -> Option<Reply> {
        if let Ok(mut s) = sh.lock() {
            s.prompt = Some(p);
        }
        ctx.request_repaint();
        reply_rx.recv().ok()
    };
    let learned = |k: KnownHost| {
        if let Ok(mut s) = sh.lock() {
            s.new_known.push(k);
        }
    };
    let handle = connect_ssh(t, ask, learned).await?;
    let ch = handle.channel_open_session().await.map_err(|e| e.to_string())?;
    ch.request_subsystem(true, "sftp").await.map_err(|e| format!("SFTP açılamadı: {e}"))?;
    let sftp = SftpSession::new(ch.into_stream()).await.map_err(|e| format!("SFTP açılamadı: {e}"))?;
    let home = sftp.canonicalize(".").await.unwrap_or_else(|_| "/".into());
    if let Ok(mut s) = sh.lock() {
        s.connected = true;
        s.busy = None;
    }
    let set_list = |cwd: &str, r: Result<Vec<Entry>, String>| {
        if let Ok(mut s) = sh.lock() {
            match r {
                Ok(v) => {
                    s.cwd = cwd.to_string();
                    s.entries = v;
                }
                Err(e) => s.message = e,
            }
            s.busy = None;
        }
        ctx.request_repaint();
    };
    let busy = |text: String| {
        if let Ok(mut s) = sh.lock() {
            s.busy = Some(text);
            s.message.clear();
        }
        ctx.request_repaint();
    };
    let done = |msg: String, local: bool| {
        if let Ok(mut s) = sh.lock() {
            s.message = msg;
            s.busy = None;
            s.refresh_local |= local;
        }
        ctx.request_repaint();
    };
    let mut cwd = home;
    set_list(&cwd, list_remote(&sftp, cwd.clone()).await);

    // Jobs arrive from the window; waiting here doesn't hold up the SSH machinery,
    // which runs on its own worker thread.
    while let Ok(job) = rx.recv() {
        match job {
            Job::List(dir) => {
                busy("Yükleniyor…".into());
                match list_remote(&sftp, dir.clone()).await {
                    Ok(v) => {
                        cwd = dir;
                        set_list(&cwd, Ok(v));
                    }
                    Err(e) => set_list(&cwd, Err(e)),
                }
            }
            Job::Download { remote, local_dir, name } => {
                if !safe_local_name(&name) {
                    done(format!("İndirilmedi: “{name}” bu bilgisayarda geçerli bir dosya adı değil"), false);
                    continue;
                }
                let local = local_dir.join(&name);
                // Written next to the target under a temporary name: an interrupted download
                // leaves neither a half file nor a damaged older copy.
                let part = local_dir.join(format!("{name}{PART}"));
                busy(format!("İndiriliyor: {remote}"));
                let r = async {
                    let mut f = sftp.open(remote.clone()).await.map_err(|e| e.to_string())?;
                    let mut out = tokio::fs::File::create(&part).await.map_err(|e| e.to_string())?;
                    let n = tokio::io::copy(&mut f, &mut out).await.map_err(|e| e.to_string())?;
                    out.flush().await.map_err(|e| e.to_string())?;
                    drop(out);
                    tokio::fs::rename(&part, &local).await.map_err(|e| e.to_string())?;
                    Ok::<u64, String>(n)
                }
                .await;
                match r {
                    Ok(n) => done(format!("İndirildi ({}): {}", human(n), local.display()), true),
                    Err(e) => {
                        let _ = tokio::fs::remove_file(&part).await;
                        done(format!("İndirme hatası: {e}"), true)
                    }
                }
            }
            Job::Upload { local, remote } => {
                busy(format!("Yükleniyor: {}", local.display()));
                let part = format!("{remote}{PART}");
                let r = async {
                    let mut f = tokio::fs::File::open(&local).await.map_err(|e| e.to_string())?;
                    let mut out = sftp.create(part.clone()).await.map_err(|e| e.to_string())?;
                    let n = tokio::io::copy(&mut f, &mut out).await.map_err(|e| e.to_string())?;
                    out.shutdown().await.map_err(|e| e.to_string())?;
                    drop(out);
                    // SFTP v3 rename does not replace: the old file goes only once the new one is complete.
                    if sftp.rename(part.clone(), remote.clone()).await.is_err() {
                        let _ = sftp.remove_file(remote.clone()).await;
                        sftp.rename(part.clone(), remote.clone()).await.map_err(|e| e.to_string())?;
                    }
                    Ok::<u64, String>(n)
                }
                .await;
                match r {
                    Ok(n) => done(format!("Yüklendi ({}): {remote}", human(n)), false),
                    Err(e) => {
                        let _ = sftp.remove_file(part.clone()).await;
                        done(format!("Yükleme hatası: {e}"), false)
                    }
                }
                set_list(&cwd, list_remote(&sftp, cwd.clone()).await);
            }
            Job::Mkdir(name) => {
                let p = join(&cwd, &name);
                let made = match sftp.create_dir(p.clone()).await {
                    Ok(()) => {
                        // Mode 0o755 for new folders.
                        let mut attrs = russh_sftp::protocol::FileAttributes::empty();
                        attrs.permissions = Some(NEW_DIR_MODE);
                        let _ = sftp.set_metadata(p.clone(), attrs).await;
                        Ok(())
                    }
                    Err(e) => Err(e),
                };
                match made {
                    Ok(()) => done(format!("Klasör oluşturuldu: {p}"), false),
                    Err(e) => done(format!("Klasör oluşturulamadı: {e}"), false),
                }
                set_list(&cwd, list_remote(&sftp, cwd.clone()).await);
            }
            Job::Delete { path, is_dir } => {
                busy(format!("Siliniyor: {path}"));
                let r = if is_dir { remove_tree(&sftp, &path).await } else { sftp.remove_file(path.clone()).await.map(|_| 1).map_err(|e| e.to_string()) };
                match r {
                    Ok(n) if is_dir => done(format!("Silindi: {path} ({n} dosya)"), false),
                    Ok(_) => done(format!("Silindi: {path}"), false),
                    Err(e) => done(format!("Silinemedi: {e}"), false),
                }
                set_list(&cwd, list_remote(&sftp, cwd.clone()).await);
            }
        }
    }
    let _ = handle.disconnect(russh::Disconnect::ByApplication, "", "").await;
    Ok(())
}

/// Delete a remote folder with everything in it. Links are removed, never followed.
/// Returns how many files were deleted.
async fn remove_tree(sftp: &russh_sftp::client::SftpSession, root: &str) -> Result<usize, String> {
    let mut todo = vec![root.to_string()];
    let mut folders = Vec::new();
    let mut files = 0;
    while let Some(dir) = todo.pop() {
        let rd = sftp.read_dir(dir.clone()).await.map_err(|e| format!("{dir}: {e}"))?;
        for e in rd {
            let name = e.file_name();
            if name == "." || name == ".." {
                continue;
            }
            let p = join(&dir, &name);
            if e.file_type().is_dir() {
                todo.push(p);
            } else {
                sftp.remove_file(p.clone()).await.map_err(|e| format!("{p}: {e}"))?;
                files += 1;
            }
        }
        folders.push(dir);
    }
    // Deepest folders first.
    for dir in folders.into_iter().rev() {
        sftp.remove_dir(dir.clone()).await.map_err(|e| format!("{dir}: {e}"))?;
    }
    Ok(files)
}

pub fn human(n: u64) -> String {
    let f = n as f64;
    if f >= 1e9 {
        format!("{:.1} GB", f / 1e9)
    } else if f >= 1e6 {
        format!("{:.1} MB", f / 1e6)
    } else if f >= 1e3 {
        format!("{:.1} KB", f / 1e3)
    } else {
        format!("{n} B")
    }
}

pub fn remote_join(dir: &str, name: &str) -> String {
    join(dir, name)
}

pub fn list_local(dir: &Path) -> Vec<Entry> {
    let mut v: Vec<Entry> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .map(|e| {
                    let md = e.metadata().ok();
                    Entry {
                        name: e.file_name().to_string_lossy().to_string(),
                        is_dir: md.as_ref().map(|m| m.is_dir()).unwrap_or(false),
                        size: md.map(|m| m.len()).unwrap_or(0),
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    v
}

#[cfg(test)]
mod tests {
    use super::safe_local_name;

    #[test]
    fn server_names_cannot_leave_the_folder() {
        for n in ["rapor.pdf", ".bashrc", "a b.txt", "çıktı-2026.tar.gz", "CONFIG.SYS", "com10"] {
            assert!(safe_local_name(n), "{n}");
        }
        for n in ["", ".", "..", "../x", "..\\x", "a/b", "C:x", "C:\\Windows\\x", "x:stream", "nul", "NUL.txt",
                  "com1", "LPT9.log", "x.", "x ", "a\nb", "a*b"] {
            assert!(!safe_local_name(n), "{n}");
        }
    }
}
