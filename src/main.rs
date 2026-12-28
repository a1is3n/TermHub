#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod backup;
mod elevate;
mod schemes;
mod forward;
mod rdp;
mod session;
mod sftp;
mod store;
mod term;
mod theme;
mod winsys;

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    // The part that runs an administrator terminal: no window, no vault.
    if args.get(1).is_some_and(|a| a == elevate::HOST_ARG) {
        elevate::host_main(&args[2..]);
        return Ok(());
    }
    let screenshot = args
        .iter()
        .position(|a| a == "--screenshot")
        .and_then(|i| args.get(i + 1))
        .map(std::path::PathBuf::from);

    // Diagnostic: `--probe host port` connects, accepts the host key and stops at the login,
    // printing how far it got. Sends no password.
    if let Some(i) = args.iter().position(|a| a == "--probe") {
        let host = args.get(i + 1).cloned().unwrap_or_default();
        let port = args.get(i + 2).and_then(|p| p.parse().ok()).unwrap_or(22);
        let t = session::SshTarget {
            address: host,
            port,
            username: "probe".into(),
            password: None,
            key_path: None,
            key_pass: None,
            keepalive: 60,
            known: Vec::new(),
        };
        let r = session::runtime().and_then(|rt| {
            rt.block_on(session::connect_ssh(
                &t,
                |p| {
                    println!("prompt: {p:?}");
                    match p {
                        session::Prompt::HostKey { .. } => Some(session::Reply::Accept(true)),
                        session::Prompt::Password { .. } => Some(session::Reply::Password(None)),
                    }
                },
                |_| {},
            ))
            .map(|_| ())
        });
        println!("result: {r:?}");
        return Ok(());
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(if winsys::is_admin() { "TermHub (Yönetici)" } else { "TermHub" })
        .with_inner_size([1280.0, 800.0])
        // Smallest useful window size.
        .with_min_inner_size([720.0, 440.0])
        .with_icon(app_icon())
        .with_app_id("TermHub");
    if screenshot.is_some() {
        viewport = viewport.with_active(false);
        #[cfg(windows)]
        {
            if std::env::var("TERMHUB_NO_BOTTOM").is_err() {
                viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
            }
        }
    }
    let options = eframe::NativeOptions { viewport, ..Default::default() };
    eframe::run_native("TermHub", options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, screenshot)))))
}

/// The window and taskbar icon (same picture as the one inside the program file).
fn app_icon() -> std::sync::Arc<egui::IconData> {
    let bytes = include_bytes!("../assets/icon-256.png");
    match image::load_from_memory(bytes) {
        Ok(img) => {
            let img = img.to_rgba8();
            let (width, height) = img.dimensions();
            std::sync::Arc::new(egui::IconData { rgba: img.into_raw(), width, height })
        }
        Err(_) => std::sync::Arc::new(egui::IconData::default()),
    }
}
