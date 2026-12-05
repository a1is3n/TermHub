//! Local port forwarding: listen on 127.0.0.1:<port> and tunnel each connection through SSH
//! (direct-tcpip channels).

use crate::session::{Prompt, Reply, SshTarget, connect_ssh};
use crate::store::KnownHost;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct FwdShared {
    pub state: String,
    pub running: bool,
    pub prompt: Option<Prompt>,
    pub connections: usize,
    pub new_known: Vec<KnownHost>,
}

pub struct Tunnel {
    pub shared: Arc<Mutex<FwdShared>>,
    stop: Arc<AtomicBool>,
    reply_tx: Sender<Reply>,
}

impl Tunnel {
    pub fn start(target: SshTarget, bind_port: u16, dest_host: String, dest_port: u16, ctx: egui::Context) -> Self {
        let shared = Arc::new(Mutex::new(FwdShared {
            state: "Bağlanıyor…".into(),
            running: true,
            prompt: None,
            connections: 0,
            new_known: Vec::new(),
        }));
        let stop = Arc::new(AtomicBool::new(false));
        let (reply_tx, reply_rx) = mpsc::channel::<Reply>();
        let (sh, st) = (shared.clone(), stop.clone());
        std::thread::spawn(move || {
            let task = async {
                let ask = |p: Prompt| {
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
                let handle = Arc::new(connect_ssh(&target, ask, learned).await?);
                let listener = tokio::net::TcpListener::bind(("127.0.0.1", bind_port))
                    .await
                    .map_err(|e| format!("127.0.0.1:{bind_port} dinlenemedi: {e}"))?;
                let open_msg = format!("Açık: 127.0.0.1:{bind_port} → {dest_host}:{dest_port}");
                if let Ok(mut s) = sh.lock() {
                    s.state = open_msg.clone();
                }
                ctx.request_repaint();
                let live = Arc::new(AtomicUsize::new(0));
                let mut tick = tokio::time::interval(Duration::from_millis(200));
                let keepalive = Duration::from_secs(target.keepalive.max(1) as u64);
                let mut last_keepalive = tokio::time::Instant::now();
                while !st.load(Ordering::Relaxed) {
                    tokio::select! {
                        acc = listener.accept() => {
                            let Ok((mut sock, peer)) = acc else {
                                // e.g. too many open sockets: don't spin.
                                tokio::time::sleep(Duration::from_millis(200)).await;
                                continue;
                            };
                            let _ = sock.set_nodelay(true);
                            let (h, dh, live, sh2, ctx2, ok_msg) = (handle.clone(), dest_host.clone(), live.clone(), sh.clone(), ctx.clone(), open_msg.clone());
                            tokio::spawn(async move {
                                // One channel per connection, originator = the incoming peer;
                                // a failure closes only this connection, the forward keeps listening.
                                match h.channel_open_direct_tcpip(dh, dest_port as u32, peer.ip().to_string(), peer.port() as u32).await {
                                    Ok(ch) => {
                                        let n = live.fetch_add(1, Ordering::Relaxed) + 1;
                                        if let Ok(mut s) = sh2.lock() {
                                            s.connections = n;
                                            s.state = ok_msg; // clears an earlier "unreachable"
                                        }
                                        ctx2.request_repaint();
                                        let mut stream = ch.into_stream();
                                        let _ = tokio::io::copy_bidirectional(&mut sock, &mut stream).await;
                                        let n = live.fetch_sub(1, Ordering::Relaxed) - 1;
                                        if let Ok(mut s) = sh2.lock() { s.connections = n; }
                                        ctx2.request_repaint();
                                    }
                                    Err(e) => {
                                        if let Ok(mut s) = sh2.lock() { s.state = format!("Hedefe ulaşılamadı: {e}"); }
                                        ctx2.request_repaint();
                                    }
                                }
                            });
                        }
                        _ = tick.tick() => {
                            if handle.is_closed() {
                                return Err("SSH bağlantısı koptu".to_string());
                            }
                            if target.keepalive > 0 && last_keepalive.elapsed() >= keepalive {
                                last_keepalive = tokio::time::Instant::now();
                                if handle.send_keepalive(false).await.is_err() {
                                    return Err("SSH bağlantısı koptu".to_string());
                                }
                            }
                        }
                    }
                }
                let _ = handle.disconnect(russh::Disconnect::ByApplication, "", "").await;
                Ok::<(), String>(())
            };
            let r = crate::session::runtime().and_then(|rt| rt.block_on(task));
            if let Ok(mut s) = sh.lock() {
                s.running = false;
                s.state = match r {
                    Ok(()) => "Durduruldu".into(),
                    Err(e) => e,
                };
            }
            ctx.request_repaint();
        });
        Tunnel { shared, stop, reply_tx }
    }

    pub fn reply(&self, r: Reply) {
        if let Ok(mut s) = self.shared.lock() {
            s.prompt = None;
        }
        let _ = self.reply_tx.send(r);
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.reply_tx.send(Reply::Accept(false));
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        self.stop();
    }
}
