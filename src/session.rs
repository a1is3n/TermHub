//! Terminal sessions: SSH (russh, pure Rust: curve25519/ECDH key exchange, ed25519/ECDSA/RSA
//! host keys, ChaCha20/AES-GCM) and the local shell (ConPTY). Each runs on its own thread;
//! output goes straight into a shared vt100 screen and the UI only reads it when it draws.

use crate::store::KnownHost;
use russh::client::{self, Handle, KeyboardInteractiveAuthResponse};
use russh::keys::{HashAlg, PrivateKeyWithHashAlg, PublicKey, PublicKeyOrCertificate};
use russh::{ChannelMsg, MethodKind};
use std::io::{Read, Write};
use std::num::NonZeroU16;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

pub const TERM_TYPE: &str = "xterm-256color";
/// Channel output is read 0x4000 bytes at a time and handed over as one batch.
pub const READ_CHUNK: usize = 16384;

#[derive(Clone, Debug)]
pub enum Prompt {
    HostKey { host: String, key_type: String, fingerprint: String, changed: bool },
    /// `note`: why the saved key was not enough (unreadable file, wrong passphrase, refused).
    Password { who: String, retry: bool, note: Option<String> },
}

pub enum Reply {
    Accept(bool),
    Password(Option<String>),
}

#[derive(Clone, Debug)]
pub enum Status {
    Connecting,
    Prompt(Prompt),
    Connected,
    Closed(String),
}

pub enum Cmd {
    Input(Vec<u8>),
    Resize(u16, u16),
    Close,
}

pub struct Shared {
    pub parser: vt100::Parser,
    pub status: Status,
    pub new_known: Vec<KnownHost>,
    pub events: Vec<String>,
    pub bytes_in: u64,
    /// The shell ended on its own (`exit`, logout): the pane closes itself.
    pub exited: bool,
    /// The start of a terminal query cut off at the end of the last read, kept for the next one.
    carry: Vec<u8>,
}

pub struct Session {
    pub shared: Arc<Mutex<Shared>>,
    tx: UnboundedSender<Cmd>,
    reply_tx: Sender<Reply>,
    pub size: (u16, u16),
}

#[derive(Clone)]
pub struct SshTarget {
    pub address: String,
    pub port: u16,
    pub username: String,
    pub password: Option<String>,
    pub key_path: Option<String>,
    pub key_pass: Option<String>,
    pub keepalive: u32,
    pub known: Vec<KnownHost>,
}

fn nz(v: u16) -> NonZeroU16 {
    NonZeroU16::new(v.max(1)).unwrap()
}

/// A small runtime per connection thread: the SSH machinery runs on one worker thread while
/// the connection thread itself may wait for the person's answers.
pub fn runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .map_err(|e| e.to_string())
}

impl Session {
    pub(crate) fn new_shared(rows: u16, cols: u16, scrollback: usize) -> Arc<Mutex<Shared>> {
        Arc::new(Mutex::new(Shared {
            parser: vt100::Parser::new(nz(rows), nz(cols), scrollback),
            status: Status::Connecting,
            new_known: Vec::new(),
            events: Vec::new(),
            bytes_in: 0,
            exited: false,
            carry: Vec::new(),
        }))
    }

    pub fn ssh(target: SshTarget, scrollback: usize, ctx: egui::Context) -> Self {
        let (rows, cols) = (24, 80);
        let shared = Self::new_shared(rows, cols, scrollback);
        let (tx, rx) = unbounded_channel();
        let (reply_tx, reply_rx) = mpsc::channel();
        let sh = shared.clone();
        std::thread::spawn(move || {
            let who = format!("{}@{}", target.username, target.address);
            let result = runtime().and_then(|rt| rt.block_on(ssh_task(&target, &sh, rx, &reply_rx, &ctx, rows, cols)));
            let clean = result.is_ok();
            let msg = match result {
                Ok(()) => "Bağlantı kapandı".to_string(),
                Err(e) => e,
            };
            if let Ok(mut s) = sh.lock() {
                s.exited = clean;
                s.events.push(format!("{who}: {msg}"));
                s.status = Status::Closed(msg);
            }
            ctx.request_repaint();
        });
        Session { shared, tx, reply_tx, size: (rows, cols) }
    }

    pub fn local(shell: &str, scrollback: usize, ctx: egui::Context) -> Self {
        let (rows, cols) = (24, 80);
        let shared = Self::new_shared(rows, cols, scrollback);
        let (tx, rx) = unbounded_channel();
        let (reply_tx, _reply_rx) = mpsc::channel();
        if let Err(e) = start_local(shell, rows, cols, shared.clone(), rx, tx.clone(), ctx.clone())
            && let Ok(mut s) = shared.lock() {
                s.status = Status::Closed(format!("Kabuk başlatılamadı: {e}"));
            }
        Session { shared, tx, reply_tx, size: (rows, cols) }
    }

    /// The administrator shell `id` (see `winsys::LOCAL_SHELLS`). `window` is where Windows shows
    /// its question.
    #[cfg(windows)]
    pub fn admin(id: &'static str, window: isize, scrollback: usize, ctx: egui::Context) -> Self {
        let (rows, cols) = (24, 80);
        let shared = Self::new_shared(rows, cols, scrollback);
        let (tx, rx) = unbounded_channel();
        let (reply_tx, _reply_rx) = mpsc::channel();
        let (sh, answer_tx) = (shared.clone(), tx.clone());
        std::thread::spawn(move || {
            let result = crate::elevate::run(id, window, &sh, rx, &answer_tx, &ctx);
            if let Ok(mut s) = sh.lock() {
                s.exited = result.is_ok();
                s.status = Status::Closed(result.err().unwrap_or_else(|| "Kabuk kapandı".into()));
            }
            ctx.request_repaint();
        });
        Session { shared, tx, reply_tx, size: (rows, cols) }
    }

    #[cfg(not(windows))]
    pub fn admin(_id: &'static str, _window: isize, scrollback: usize, _ctx: egui::Context) -> Self {
        let (rows, cols) = (24, 80);
        let shared = Self::new_shared(rows, cols, scrollback);
        if let Ok(mut s) = shared.lock() {
            s.status = Status::Closed("Yönetici terminali yalnız Windows'ta açılır".into());
        }
        Session { shared, tx: unbounded_channel().0, reply_tx: mpsc::channel().0, size: (rows, cols) }
    }

    pub fn send(&self, bytes: Vec<u8>) {
        let _ = self.tx.send(Cmd::Input(bytes));
    }

    pub fn resize(&mut self, rows: u16, cols: u16) {
        if self.size == (rows, cols) {
            return;
        }
        self.size = (rows, cols);
        if let Ok(mut s) = self.shared.lock() {
            s.parser.set_size(nz(rows), nz(cols));
        }
        let _ = self.tx.send(Cmd::Resize(rows, cols));
    }

    pub fn reply(&self, r: Reply) {
        if let Ok(mut s) = self.shared.lock() {
            s.status = Status::Connecting;
        }
        let _ = self.reply_tx.send(r);
    }

    pub fn close(&self) {
        let _ = self.tx.send(Cmd::Close);
        let _ = self.reply_tx.send(Reply::Accept(false));
    }

    pub fn status(&self) -> Status {
        self.shared.lock().map(|s| s.status.clone()).unwrap_or(Status::Closed(String::new()))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.close();
    }
}

// ---------- SSH ----------

/// Remembers the server's key; the decision is made after the handshake, before any login
/// data is sent.
pub struct Client {
    key: Arc<Mutex<Option<PublicKey>>>,
}

impl client::Handler for Client {
    type Error = russh::Error;

    async fn check_server_key(&mut self, server_public_key: &PublicKeyOrCertificate) -> Result<bool, Self::Error> {
        let key = match server_public_key {
            PublicKeyOrCertificate::PublicKey { key, .. } => key.clone(),
            PublicKeyOrCertificate::Certificate(cert) => PublicKey::from(cert.public_key().clone()),
        };
        if let Ok(mut k) = self.key.lock() {
            *k = Some(key);
        }
        Ok(true)
    }
}

pub type SshHandle = Handle<Client>;

pub fn known_host_name(host: &str, port: u16) -> String {
    if port == 22 { host.to_string() } else { format!("[{host}]:{port}") }
}

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// Modern algorithms first; old ones (ssh-rsa/ssh-dss host keys, SHA-1 key exchange, CBC ciphers,
/// hmac-sha1) only at the end, so old servers and network devices still connect.
fn legacy_friendly() -> russh::Preferred {
    use russh::keys::{Algorithm, EcdsaCurve};
    use russh::{cipher, kex, mac};
    use std::borrow::Cow;
    let d = russh::Preferred::default();
    let mut kexes = d.kex.to_vec();
    // Keep the extension markers last.
    let ext: Vec<_> = kexes.iter().filter(|k| k.as_ref().starts_with("ext-info") || k.as_ref().starts_with("kex-strict")).cloned().collect();
    kexes.retain(|k| !ext.contains(k));
    kexes.extend([kex::DH_GEX_SHA1, kex::DH_G14_SHA1, kex::DH_G1_SHA1]);
    kexes.extend(ext);
    let mut ciphers = d.cipher.to_vec();
    ciphers.extend([cipher::AES_128_CBC, cipher::AES_192_CBC, cipher::AES_256_CBC, cipher::TRIPLE_DES_CBC]);
    let mut macs = d.mac.to_vec();
    macs.extend([mac::HMAC_SHA1_ETM, mac::HMAC_SHA1]);
    let keys = vec![
        Algorithm::Ed25519,
        Algorithm::Ecdsa { curve: EcdsaCurve::NistP256 },
        Algorithm::Ecdsa { curve: EcdsaCurve::NistP384 },
        Algorithm::Ecdsa { curve: EcdsaCurve::NistP521 },
        Algorithm::Rsa { hash: Some(HashAlg::Sha512) },
        Algorithm::Rsa { hash: Some(HashAlg::Sha256) },
        Algorithm::Rsa { hash: None },
        Algorithm::Dsa,
    ];
    russh::Preferred {
        kex: Cow::Owned(kexes),
        key: Cow::Owned(keys),
        cipher: Cow::Owned(ciphers),
        mac: Cow::Owned(macs),
        ..d
    }
}

/// Connect, check the host key and log in.
/// `ask` is called for prompts (host key, password) and must return the reply.
pub async fn connect_ssh(
    t: &SshTarget,
    mut ask: impl FnMut(Prompt) -> Option<Reply>,
    mut learned: impl FnMut(KnownHost),
) -> Result<SshHandle, String> {
    let config = client::Config {
        nodelay: true,
        inactivity_timeout: None,
        // Keep-alive is sent by our own loop without wanting a reply.
        keepalive_interval: None,
        preferred: legacy_friendly(),
        ..Default::default()
    };
    let key_slot = Arc::new(Mutex::new(None));
    let handler = Client { key: key_slot.clone() };
    let addr = (t.address.clone(), t.port);
    let mut handle = match tokio::time::timeout(Duration::from_secs(15), client::connect(Arc::new(config), addr, handler)).await {
        Err(_) => return Err(format!("Bağlanılamadı ({}:{}): zaman aşımı", t.address, t.port)),
        Ok(Err(e)) => return Err(format!("Bağlanılamadı ({}:{}): {e}", t.address, t.port)),
        Ok(Ok(h)) => h,
    };

    // Host key check (trust on first use, warn when it changes).
    let key = key_slot.lock().ok().and_then(|k| k.clone()).ok_or("Sunucu anahtarı alınamadı")?;
    let key_type = key.algorithm().to_string();
    let fingerprint = key.fingerprint(HashAlg::Sha256).to_string();
    let host_id = known_host_name(&t.address, t.port);
    match t.known.iter().find(|k| k.host == host_id) {
        Some(k) if k.fingerprint == fingerprint => {}
        other => {
            let changed = other.is_some();
            let p = Prompt::HostKey { host: host_id.clone(), key_type: key_type.clone(), fingerprint: fingerprint.clone(), changed };
            match ask(p) {
                Some(Reply::Accept(true)) => learned(KnownHost { host: host_id, key_type, fingerprint }),
                _ => {
                    let _ = handle.disconnect(russh::Disconnect::ByApplication, "", "").await;
                    return Err("Sunucu anahtarı reddedildi".into());
                }
            }
        }
    }

    // Login: first a "none" request to learn the allowed methods,
    // then key, password and keyboard-interactive.
    let user = t.username.clone();
    let mut methods: Vec<MethodKind> = vec![MethodKind::PublicKey, MethodKind::Password, MethodKind::KeyboardInteractive];
    match handle.authenticate_none(user.clone()).await.map_err(err)? {
        client::AuthResult::Success => return Ok(handle),
        client::AuthResult::Failure { remaining_methods, .. } => {
            if !remaining_methods.is_empty() {
                methods = remaining_methods.iter().cloned().collect();
            }
        }
    }
    let allows = |m: MethodKind| methods.contains(&m);

    let mut key_note: Option<String> = None;
    if let Some(path) = &t.key_path {
        if !allows(MethodKind::PublicKey) {
            key_note = Some("Sunucu anahtarla girişe izin vermiyor.".into());
        } else {
            match russh::keys::load_secret_key(path, t.key_pass.as_deref()) {
                Ok(k) => {
                    let hash = handle.best_supported_rsa_hash().await.ok().flatten().flatten();
                    let k = PrivateKeyWithHashAlg::new(Arc::new(k), hash);
                    match handle.authenticate_publickey(user.clone(), k).await {
                        Ok(client::AuthResult::Success) => return Ok(handle),
                        Ok(_) => key_note = Some("Sunucu anahtarı kabul etmedi.".into()),
                        Err(e) => key_note = Some(format!("Anahtarla giriş hatası: {e}")),
                    }
                }
                // Tell the person why the key wasn't used; a password prompt follows.
                Err(e) => key_note = Some(format!("Anahtar kullanılamadı ({path}): {e}")),
            }
        }
    }
    if let Some(pw) = &t.password
        && try_password(&mut handle, &user, pw, &allows).await {
            return Ok(handle);
        }
    if !allows(MethodKind::Password) && !allows(MethodKind::KeyboardInteractive) {
        return Err(match key_note {
            Some(n) => format!("Sunucu parola ile girişe izin vermiyor. {n}"),
            None => "Sunucu parola ile girişe izin vermiyor; bir anahtar ekleyin".into(),
        });
    }
    for tries in 0..3 {
        let who = format!("{}@{}", user, t.address);
        let note = if tries == 0 { key_note.take() } else { None };
        match ask(Prompt::Password { who, retry: tries > 0 || t.password.is_some(), note }) {
            Some(Reply::Password(Some(pw))) => {
                if try_password(&mut handle, &user, &pw, &allows).await {
                    return Ok(handle);
                }
            }
            _ => return Err("Kimlik doğrulama iptal edildi".into()),
        }
    }
    Err("Kimlik doğrulama başarısız".into())
}

async fn try_password(handle: &mut SshHandle, user: &str, pw: &str, allows: &impl Fn(MethodKind) -> bool) -> bool {
    if allows(MethodKind::Password)
        && let Ok(client::AuthResult::Success) = handle.authenticate_password(user, pw).await {
            return true;
        }
    if allows(MethodKind::KeyboardInteractive) {
        let mut resp = handle.authenticate_keyboard_interactive_start(user, None).await;
        for _ in 0..5 {
            match resp {
                Ok(KeyboardInteractiveAuthResponse::Success) => return true,
                Ok(KeyboardInteractiveAuthResponse::InfoRequest { prompts, .. }) => {
                    // Hidden (password-type) questions get the password, visible ones nothing.
                    let answers = prompts.iter().map(|p| if p.echo { String::new() } else { pw.to_string() }).collect();
                    resp = handle.authenticate_keyboard_interactive_respond(answers).await;
                }
                _ => return false,
            }
        }
    }
    false
}

async fn ssh_task(
    t: &SshTarget,
    sh: &Arc<Mutex<Shared>>,
    mut rx: UnboundedReceiver<Cmd>,
    reply_rx: &Receiver<Reply>,
    ctx: &egui::Context,
    rows: u16,
    cols: u16,
) -> Result<(), String> {
    let ask = |p: Prompt| -> Option<Reply> {
        if let Ok(mut s) = sh.lock() {
            s.status = Status::Prompt(p);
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
    let mut ch = handle.channel_open_session().await.map_err(err)?;
    // Use the latest size if the window was resized while connecting.
    let (mut r, mut c) = (rows, cols);
    while let Ok(cmd) = rx.try_recv() {
        match cmd {
            Cmd::Resize(nr, nc) => (r, c) = (nr, nc),
            Cmd::Close => return Ok(()),
            Cmd::Input(_) => {}
        }
    }
    // Size in characters, pixel size 0.
    ch.request_pty(false, TERM_TYPE, c as u32, r as u32, 0, 0, &[]).await.map_err(err)?;
    ch.request_shell(false).await.map_err(err)?;
    if let Ok(mut s) = sh.lock() {
        s.status = Status::Connected;
        s.events.push(format!("{}@{}: bağlandı", t.username, t.address));
    }
    ctx.request_repaint();

    // Keep-alive only when the setting is on, without wanting a reply.
    let keepalive_on = t.keepalive > 0;
    let mut tick = tokio::time::interval(Duration::from_secs(t.keepalive.max(1) as u64));
    tick.tick().await;
    let mut batch: Vec<u8> = Vec::with_capacity(READ_CHUNK);
    loop {
        tokio::select! {
            msg = ch.wait() => {
                batch.clear();
                let mut closed = false;
                let mut next = msg;
                // Gather everything that is already here, then hand it over as one batch.
                loop {
                    match next {
                        Some(ChannelMsg::Data { data }) => batch.extend_from_slice(&data),
                        Some(ChannelMsg::ExtendedData { data, .. }) => batch.extend_from_slice(&data),
                        Some(ChannelMsg::Eof) | Some(ChannelMsg::Close) => { closed = true; break; }
                        // The connection dropped (not a logout): keep the pane with a reconnect button.
                        None => return Err("Bağlantı koptu".to_string()),
                        _ => {}
                    }
                    match tokio::time::timeout(Duration::ZERO, ch.wait()).await {
                        Ok(m) => next = m,
                        Err(_) => break,
                    }
                }
                if !batch.is_empty() {
                    let answer = feed(sh, &batch);
                    if !answer.is_empty() {
                        ch.data_bytes(answer).await.map_err(err)?;
                    }
                    ctx.request_repaint();
                }
                if closed {
                    return Ok(());
                }
            }
            cmd = rx.recv() => match cmd {
                Some(Cmd::Input(data)) => ch.data_bytes(data).await.map_err(err)?,
                Some(Cmd::Resize(r, c)) => { let _ = ch.window_change(c as u32, r as u32, 0, 0).await; }
                Some(Cmd::Close) | None => {
                    let _ = ch.eof().await;
                    let _ = handle.disconnect(russh::Disconnect::ByApplication, "", "").await;
                    return Ok(());
                }
            },
            _ = tick.tick(), if keepalive_on => {
                handle.send_keepalive(false).await.map_err(err)?;
            }
        }
    }
}

/// Feed program output into the screen and build the answers to terminal queries
/// (cursor position, status, device attributes) that the screen parser doesn't answer itself.
/// Windows' console layer asks for the cursor position at start and waits for the answer.
pub(crate) fn feed(sh: &Arc<Mutex<Shared>>, data: &[u8]) -> Vec<u8> {
    let Ok(mut s) = sh.lock() else { return Vec::new() };
    s.bytes_in += data.len() as u64;
    let joined;
    let mut data = data;
    if !s.carry.is_empty() {
        let mut v = std::mem::take(&mut s.carry);
        v.extend_from_slice(data);
        joined = v;
        data = &joined;
    }
    // A query split over two reads: hold its first bytes back until the rest arrives.
    let cut = [&b"\x1b[0"[..], b"\x1b[5", b"\x1b[6", b"\x1b[", b"\x1b"].iter().find(|p| data.ends_with(p)).map(|p| p.len()).unwrap_or(0);
    let (data, held) = data.split_at(data.len() - cut);
    s.carry = held.to_vec();
    let mut answer = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i + 2 < data.len() {
        if data[i] == 0x1b && data[i + 1] == b'[' {
            let rest = &data[i + 2..];
            let query: Option<(usize, u8)> = if rest.starts_with(b"6n") {
                Some((4, b'6'))
            } else if rest.starts_with(b"5n") {
                Some((4, b'5'))
            } else if rest.starts_with(b"c") {
                Some((3, b'c'))
            } else if rest.starts_with(b"0c") {
                Some((4, b'c'))
            } else {
                None
            };
            if let Some((len, kind)) = query {
                // Process everything up to the query so the cursor position is current.
                s.parser.process(&data[start..i + len]);
                start = i + len;
                match kind {
                    b'6' => {
                        let (r, c) = s.parser.screen().cursor_position();
                        answer.extend_from_slice(format!("\x1b[{};{}R", r + 1, c + 1).as_bytes());
                    }
                    b'5' => answer.extend_from_slice(b"\x1b[0n"),
                    _ => answer.extend_from_slice(b"\x1b[?1;2c"),
                }
                i += len;
                continue;
            }
        }
        i += 1;
    }
    s.parser.process(&data[start..]);
    answer
}

// ---------- local shell ----------

/// A shell started in a new console of its own.
pub(crate) struct LocalShell {
    pub child: Box<dyn portable_pty::Child + Send + Sync>,
    pub master: Box<dyn portable_pty::MasterPty + Send>,
    pub reader: Box<dyn Read + Send>,
    pub writer: Box<dyn Write + Send>,
}

pub(crate) fn spawn_shell(shell: &str, rows: u16, cols: u16) -> Result<LocalShell, String> {
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};
    let pty = native_pty_system();
    let pair = pty
        .openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })
        .map_err(|e| e.to_string())?;
    let mut parts = shell.split_whitespace();
    let prog = parts.next().unwrap_or("powershell.exe");
    let mut cmd = CommandBuilder::new(prog);
    let mut has_args = false;
    for a in parts {
        cmd.arg(a);
        has_args = true;
    }
    // PowerShell: Ctrl+D on an empty line exits (as in Linux shells); otherwise it deletes a character.
    // Done through PowerShell's own line editor, so programs running inside still get Ctrl+D.
    let name = std::path::Path::new(prog).file_stem().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !has_args && (name == "powershell" || name == "pwsh") {
        cmd.arg("-NoExit");
        cmd.arg("-Command");
        cmd.arg("Set-PSReadLineKeyHandler -Chord Ctrl+d -Function DeleteCharOrExit -ErrorAction Ignore");
    }
    if let Some(home) = dirs::home_dir() {
        cmd.cwd(home);
    }
    cmd.env("TERM", TERM_TYPE);
    let child = pair.slave.spawn_command(cmd).map_err(|e| e.to_string())?;
    drop(pair.slave);
    let reader = pair.master.try_clone_reader().map_err(|e| e.to_string())?;
    let writer = pair.master.take_writer().map_err(|e| e.to_string())?;
    Ok(LocalShell { child, master: pair.master, reader, writer })
}

fn start_local(
    shell: &str,
    rows: u16,
    cols: u16,
    sh: Arc<Mutex<Shared>>,
    mut rx: UnboundedReceiver<Cmd>,
    answer_tx: UnboundedSender<Cmd>,
    ctx: egui::Context,
) -> Result<(), String> {
    use portable_pty::PtySize;
    let LocalShell { mut child, master, mut reader, mut writer } = spawn_shell(shell, rows, cols)?;
    let mut killer = child.clone_killer();
    if let Ok(mut s) = sh.lock() {
        s.status = Status::Connected;
    }

    let sh2 = sh.clone();
    let ctx2 = ctx.clone();
    std::thread::spawn(move || {
        let mut buf = vec![0u8; READ_CHUNK];
        loop {
            match reader.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let answer = feed(&sh2, &buf[..n]);
                    if !answer.is_empty() {
                        let _ = answer_tx.send(Cmd::Input(answer));
                    }
                    ctx2.request_repaint();
                }
            }
        }
        if let Ok(mut s) = sh2.lock() {
            s.status = Status::Closed("Kabuk kapandı".into());
        }
        ctx2.request_repaint();
    });

    std::thread::spawn(move || {
        while let Some(cmd) = rx.blocking_recv() {
            match cmd {
                Cmd::Input(data) => {
                    let _ = writer.write_all(&data);
                    let _ = writer.flush();
                }
                Cmd::Resize(r, c) => {
                    let _ = master.resize(PtySize { rows: r, cols: c, pixel_width: 0, pixel_height: 0 });
                }
                Cmd::Close => break,
            }
        }
        let _ = killer.kill();
    });

    // On Windows the output pipe stays open after the shell quits, so watch the process itself.
    let sh3 = sh.clone();
    let ctx3 = ctx.clone();
    std::thread::spawn(move || {
        let _ = child.wait();
        if let Ok(mut s) = sh3.lock() {
            s.exited = true;
            s.status = Status::Closed("Kabuk kapandı".into());
        }
        ctx3.request_repaint();
    });
    Ok(())
}
