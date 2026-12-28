//! Administrator terminals inside the normal window. Windows gives rights to a whole program, so
//! this program starts itself again as administrator (Windows asks), without a window. That helper
//! runs the shell and the two talk over a named pipe, one helper for each terminal.
//!
//! Neither side trusts the pipe's name alone: each checks the other's process id. The helper runs
//! only the shells listed in `winsys::LOCAL_SHELLS`, and ends together with the terminal.

#[cfg(any(windows, test))]
use crate::session::{Cmd, READ_CHUNK, Shared, feed, spawn_shell};
#[cfg(any(windows, test))]
use std::io::{Read, Write};
#[cfg(any(windows, test))]
use std::sync::{Arc, Mutex};
#[cfg(any(windows, test))]
use std::time::Duration;
#[cfg(any(windows, test))]
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
#[cfg(any(windows, test))]
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

/// `--admin-host <pipe> <process id of the window> <shell id>`: run as the helper.
pub const HOST_ARG: &str = "--admin-host";

#[cfg(windows)]
pub use win::{host_main, run};

#[cfg(not(windows))]
pub fn host_main(_args: &[String]) {}

#[cfg(any(windows, test))]
mod kind {
    // Window to helper.
    pub const INPUT: u8 = b'I';
    pub const RESIZE: u8 = b'R';
    // Helper to window.
    pub const OUTPUT: u8 = b'O';
    pub const EXIT: u8 = b'X';
    pub const ERROR: u8 = b'E';
}

/// The most one message carries; longer input goes as several.
#[cfg(any(windows, test))]
const MAX: usize = 1 << 16;

/// A message: its kind, the length (4 bytes, little endian), the data.
#[cfg(any(windows, test))]
async fn send(w: &mut (impl AsyncWrite + Unpin), kind: u8, data: &[u8]) -> std::io::Result<()> {
    let mut rest = data;
    loop {
        let (part, after) = rest.split_at(rest.len().min(MAX));
        let mut m = Vec::with_capacity(part.len() + 5);
        m.push(kind);
        m.extend_from_slice(&(part.len() as u32).to_le_bytes());
        m.extend_from_slice(part);
        w.write_all(&m).await?;
        rest = after;
        if rest.is_empty() {
            return w.flush().await;
        }
    }
}

#[cfg(any(windows, test))]
async fn receive(r: &mut (impl AsyncRead + Unpin)) -> std::io::Result<(u8, Vec<u8>)> {
    let mut head = [0u8; 5];
    r.read_exact(&mut head).await?;
    let len = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
    if len > MAX {
        return Err(std::io::ErrorKind::InvalidData.into());
    }
    let mut data = vec![0u8; len];
    r.read_exact(&mut data).await?;
    Ok((head[0], data))
}

/// The window's side: until the shell ends or the terminal is closed.
#[cfg(any(windows, test))]
async fn window_side(
    pipe: impl AsyncRead + AsyncWrite,
    sh: &Arc<Mutex<Shared>>,
    rx: &mut UnboundedReceiver<Cmd>,
    answer_tx: &UnboundedSender<Cmd>,
    ctx: &egui::Context,
) -> Result<(), String> {
    let (mut r, mut w) = tokio::io::split(pipe);
    let output = async {
        loop {
            match receive(&mut r).await {
                Ok((kind::OUTPUT, data)) => {
                    let answer = feed(sh, &data);
                    if !answer.is_empty() {
                        let _ = answer_tx.send(Cmd::Input(answer));
                    }
                    ctx.request_repaint();
                }
                Ok((kind::EXIT, _)) => return Ok(()),
                Ok((kind::ERROR, e)) => return Err(String::from_utf8_lossy(&e).into_owned()),
                _ => return Err("Yönetici kabuğu beklenmedik biçimde kapandı".to_string()),
            }
        }
    };
    let input = async {
        while let Some(cmd) = rx.recv().await {
            let sent = match cmd {
                Cmd::Input(data) => send(&mut w, kind::INPUT, &data).await,
                Cmd::Resize(rows, cols) => {
                    let [a, b] = rows.to_le_bytes();
                    let [c, d] = cols.to_le_bytes();
                    send(&mut w, kind::RESIZE, &[a, b, c, d]).await
                }
                Cmd::Close => return,
            };
            if sent.is_err() {
                // The helper is gone: its last message, still to be read, says why.
                std::future::pending::<()>().await;
            }
        }
    };
    tokio::select! {
        r = output => r,
        _ = input => Ok(()),
    }
}

/// The helper's side: runs `shell` until it ends or the window lets go of the pipe.
#[cfg(any(windows, test))]
async fn helper_side(pipe: impl AsyncRead + AsyncWrite, shell: &str) {
    use portable_pty::PtySize;
    let (mut r, mut w) = tokio::io::split(pipe);
    let mut local = match spawn_shell(shell, 24, 80) {
        Ok(l) => l,
        Err(e) => return last_word(r, w, kind::ERROR, &format!("Kabuk başlatılamadı: {e}")).await,
    };
    let mut killer = local.child.clone_killer();
    let (out_tx, mut out_rx) = tokio::sync::mpsc::channel::<Vec<u8>>(16);
    std::thread::spawn(move || {
        let mut buf = vec![0u8; READ_CHUNK];
        while let Ok(n @ 1..) = local.reader.read(&mut buf) {
            if out_tx.blocking_send(buf[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    let (end_tx, end_rx) = tokio::sync::oneshot::channel::<()>();
    std::thread::spawn(move || {
        let _ = local.child.wait();
        let _ = end_tx.send(());
    });
    // Writing to the shell can block, so it has its own thread.
    let (in_tx, in_rx) = std::sync::mpsc::channel::<Cmd>();
    std::thread::spawn(move || {
        while let Ok(cmd) = in_rx.recv() {
            match cmd {
                Cmd::Input(data) => {
                    let _ = local.writer.write_all(&data);
                    let _ = local.writer.flush();
                }
                Cmd::Resize(rows, cols) => {
                    let _ = local.master.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
                }
                Cmd::Close => break,
            }
        }
    });

    let input = async {
        while let Ok((k, data)) = receive(&mut r).await {
            let cmd = match (k, data.as_slice()) {
                (kind::INPUT, _) => Cmd::Input(data),
                (kind::RESIZE, &[a, b, c, d]) => Cmd::Resize(u16::from_le_bytes([a, b]).max(1), u16::from_le_bytes([c, d]).max(1)),
                _ => break,
            };
            if in_tx.send(cmd).is_err() {
                break;
            }
        }
    };
    let output = async {
        while let Some(data) = out_rx.recv().await {
            if send(&mut w, kind::OUTPUT, &data).await.is_err() {
                return;
            }
        }
        // No more output, but the shell itself decides when it is over.
        std::future::pending::<()>().await;
    };
    let ended = tokio::select! {
        _ = input => false,
        _ = output => false,
        _ = end_rx => true,
    };
    let _ = killer.kill();
    if ended {
        last_word(r, w, kind::EXIT, "").await;
    }
}

/// Sends the closing message and waits for the window to let go: ending at once could lose it.
#[cfg(any(windows, test))]
async fn last_word(mut r: impl AsyncRead + Unpin, mut w: impl AsyncWrite + Unpin, kind: u8, text: &str) {
    let _ = tokio::time::timeout(Duration::from_secs(3), async {
        if send(&mut w, kind, text.as_bytes()).await.is_ok() {
            let mut buf = [0u8; 256];
            while let Ok(1..) = r.read(&mut buf).await {}
        }
    })
    .await;
}

#[cfg(windows)]
mod win {
    use super::*;
    use crate::session::{Status, runtime};
    use crate::winsys;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use tokio::net::windows::named_pipe::{ClientOptions, ServerOptions};
    use windows_sys::Win32::Foundation::ERROR_CANCELLED;
    use windows_sys::Win32::System::Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId};
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    use windows_sys::Win32::System::Threading::GetProcessId;
    use windows_sys::Win32::UI::Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW};
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    fn pipe_path(name: &str) -> String {
        format!(r"\\.\pipe\termhub-admin-{name}")
    }

    /// Runs the administrator shell `id` for one terminal, on the calling thread, until it is over.
    pub fn run(
        id: &str,
        window: isize,
        sh: &Arc<Mutex<Shared>>,
        mut rx: UnboundedReceiver<Cmd>,
        answer_tx: &UnboundedSender<Cmd>,
        ctx: &egui::Context,
    ) -> Result<(), String> {
        let failed = |e: std::io::Error| format!("Yönetici kabuğuna bağlanılamadı: {e}");
        let mut raw = [0u8; 16];
        getrandom::fill(&mut raw).map_err(|e| e.to_string())?;
        let name: String = raw.iter().map(|b| format!("{b:02x}")).collect();
        let rt = runtime()?;
        let pipe = {
            let _in_runtime = rt.enter();
            // One client, from this computer only, and never a pipe somebody else made first.
            ServerOptions::new().first_pipe_instance(true).reject_remote_clients(true).max_instances(1).create(pipe_path(&name)).map_err(failed)?
        };
        let helper = start_helper(&format!("{HOST_ARG} {name} {} {id}", std::process::id()), window)?;
        let helper_id = unsafe { GetProcessId(helper.as_raw_handle()) };
        rt.block_on(async {
            tokio::time::timeout(Duration::from_secs(30), pipe.connect())
                .await
                .map_err(|_| "Yönetici kabuğu yanıt vermedi".to_string())?
                .map_err(failed)?;
            let mut client = 0u32;
            let known = unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle(), &mut client) } != 0;
            if !known || helper_id == 0 || client != helper_id {
                return Err("Yönetici kabuğu doğrulanamadı".to_string());
            }
            if let Ok(mut s) = sh.lock() {
                s.status = Status::Connected;
            }
            ctx.request_repaint();
            window_side(pipe, sh, &mut rx, answer_tx, ctx).await
        })
    }

    /// Starts this program as administrator, with nothing to see. Returns after the person answers.
    fn start_helper(params: &str, window: isize) -> Result<OwnedHandle, String> {
        use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize};
        let exe = std::env::current_exe().map_err(|e| e.to_string())?;
        let (verb, file, params) = (winsys::wide("runas"), winsys::wide(&exe.to_string_lossy()), winsys::wide(params));
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            hwnd: window as _,
            lpVerb: verb.as_ptr(),
            lpFile: file.as_ptr(),
            lpParameters: params.as_ptr(),
            nShow: SW_HIDE,
            ..Default::default()
        };
        let error = unsafe {
            let com = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).is_ok();
            let error = if ShellExecuteExW(&mut info) == 0 { Some(std::io::Error::last_os_error()) } else { None };
            if com {
                CoUninitialize();
            }
            error
        };
        match error {
            Some(e) if e.raw_os_error() == Some(ERROR_CANCELLED as i32) => Err("Yönetici izni verilmedi".into()),
            Some(e) => Err(format!("Yönetici olarak başlatılamadı: {e}")),
            None if info.hProcess.is_null() => Err("Yönetici olarak başlatılamadı".into()),
            None => Ok(unsafe { OwnedHandle::from_raw_handle(info.hProcess) }),
        }
    }

    /// The shell by its full path: the search path belongs to the person, not to administrators.
    fn shell_path(id: &str) -> Option<String> {
        let shell = winsys::admin_shell(id)?;
        let mut buf = [0u16; 260];
        let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
        let system = String::from_utf16(buf.get(..n).filter(|b| !b.is_empty())?).ok()?;
        Some(match shell.command {
            "powershell.exe" => format!(r"{system}\WindowsPowerShell\v1.0\powershell.exe"),
            other => format!(r"{system}\{other}"),
        })
    }

    /// The helper program: `args` are what follows `HOST_ARG`.
    pub fn host_main(args: &[String]) {
        let [name, window, id] = args else { return };
        let Ok(window) = window.parse::<u32>() else { return };
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_hexdigit()) {
            return;
        }
        let (Some(shell), Ok(rt)) = (shell_path(id), runtime()) else { return };
        rt.block_on(async {
            let Ok(pipe) = ClientOptions::new().open(pipe_path(name)) else { return };
            let mut server = 0u32;
            if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut server) } == 0 || server != window {
                return;
            }
            if !winsys::is_admin() {
                let (r, w) = tokio::io::split(pipe);
                return last_word(r, w, kind::ERROR, "Yönetici izni alınamadı").await;
            }
            helper_side(pipe, &shell).await;
        });
        // Threads still waiting on the shell must not keep the helper alive; what is left of the
        // shell closes together with its console.
        std::process::exit(0);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::session::{Session, runtime};
    use std::time::Instant;
    use tokio::sync::mpsc::unbounded_channel;

    struct Run {
        sh: Arc<Mutex<Shared>>,
        tx: UnboundedSender<Cmd>,
        window: std::thread::JoinHandle<Result<(), String>>,
        helper: std::thread::JoinHandle<()>,
    }

    fn start(shell: &'static str) -> Run {
        let sh = Session::new_shared(24, 80, 100);
        let (tx, mut rx) = unbounded_channel();
        let (a, b) = tokio::io::duplex(1024);
        let helper = std::thread::spawn(move || runtime().unwrap().block_on(helper_side(b, shell)));
        let (sh2, tx2) = (sh.clone(), tx.clone());
        let window = std::thread::spawn(move || {
            runtime().unwrap().block_on(window_side(a, &sh2, &mut rx, &tx2, &egui::Context::default()))
        });
        Run { sh, tx, window, helper }
    }

    fn wait_for(run: &Run, text: &str) {
        let start = Instant::now();
        loop {
            let screen = run.sh.lock().unwrap().parser.screen().contents();
            if screen.contains(text) {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "no {text:?} in:\n{screen}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn admin_shell_over_the_pipe() {
        let run = start("/bin/sh");
        let line = |s: &str| run.tx.send(Cmd::Input(format!("{s}\r").into_bytes())).unwrap();
        run.tx.send(Cmd::Resize(31, 97)).unwrap();
        line("echo sum=$((40+2)); stty size");
        wait_for(&run, "sum=42");
        wait_for(&run, "31 97");
        // More than one message's worth, both through the pipe and onto the screen.
        line("head -c 300000 /dev/zero | tr '\\0' x | wc -c; seq 1 20000 | tail -n 1");
        wait_for(&run, "300000");
        wait_for(&run, "20000");
        line("exit");
        assert_eq!(run.window.join().unwrap(), Ok(()));
        run.helper.join().unwrap();
    }

    #[test]
    fn closing_the_terminal_ends_the_shell() {
        let run = start("/bin/sh");
        run.tx.send(Cmd::Input(b"echo pid=$$.\r".to_vec())).unwrap();
        // The typed line is on the screen too, so look for the answer: the one with a number.
        let start = Instant::now();
        let pid = loop {
            let screen = run.sh.lock().unwrap().parser.screen().contents();
            if let Some(p) = screen.lines().find_map(|l| l.split_once("pid=")?.1.split_once('.')?.0.parse::<u32>().ok()) {
                break p;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "no answer in:\n{screen}");
            std::thread::sleep(Duration::from_millis(20));
        };
        assert!(std::path::Path::new(&format!("/proc/{pid}")).exists());
        run.tx.send(Cmd::Close).unwrap();
        assert_eq!(run.window.join().unwrap(), Ok(()));
        run.helper.join().unwrap();
        let start = Instant::now();
        while std::path::Path::new(&format!("/proc/{pid}")).exists() {
            assert!(start.elapsed() < Duration::from_secs(5), "shell {pid} still runs");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_shell_that_cannot_start_says_so() {
        let run = start("/no/such/shell");
        assert!(run.window.join().unwrap().unwrap_err().starts_with("Kabuk başlatılamadı"));
    }

    #[test]
    fn long_input_is_split_and_oversized_messages_refused() {
        runtime().unwrap().block_on(async {
            let (mut a, mut b) = tokio::io::duplex(4096);
            let data: Vec<u8> = (0..MAX * 2 + 7).map(|i| i as u8).collect();
            let sent = data.clone();
            let t = tokio::spawn(async move { send(&mut a, kind::INPUT, &sent).await.map(|_| a) });
            let mut got = Vec::new();
            while got.len() < data.len() {
                let (k, d) = receive(&mut b).await.unwrap();
                assert!(k == kind::INPUT && d.len() <= MAX);
                got.extend(d);
            }
            assert_eq!(got, data);
            let mut a = t.await.unwrap().unwrap();
            a.write_all(&[kind::OUTPUT, 0xff, 0xff, 0xff, 0xff]).await.unwrap();
            assert!(receive(&mut b).await.is_err());
        });
    }
}
