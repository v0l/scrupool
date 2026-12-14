use std::net::SocketAddr;
use std::sync::atomic::{AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkMode {
    Pass,
    Trickle,
    Blackhole,
}

impl LinkMode {
    fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Trickle,
            2 => Self::Blackhole,
            _ => Self::Pass,
        }
    }
}

pub struct LinkProxy {
    pub addr: SocketAddr,
    mode: Arc<AtomicU8>,
    trickle_gap_micros: Arc<AtomicU64>,
    pub to_upstream: Arc<AtomicU64>,
    pub to_client: Arc<AtomicU64>,
}

impl LinkProxy {
    pub async fn start(upstream: SocketAddr, trickle_gap: Duration) -> LinkProxy {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let mode = Arc::new(AtomicU8::new(0));
        let trickle_gap_micros = Arc::new(AtomicU64::new(trickle_gap.as_micros() as u64));
        let to_upstream = Arc::new(AtomicU64::new(0));
        let to_client = Arc::new(AtomicU64::new(0));
        let (m, g, up, down) = (
            Arc::clone(&mode),
            Arc::clone(&trickle_gap_micros),
            Arc::clone(&to_upstream),
            Arc::clone(&to_client),
        );
        tokio::spawn(async move {
            loop {
                let Ok((client, _)) = listener.accept().await else {
                    return;
                };
                let Ok(server) = TcpStream::connect(upstream).await else {
                    continue;
                };
                let _ = client.set_nodelay(true);
                let _ = server.set_nodelay(true);
                let (cr, cw) = client.into_split();
                let (sr, sw) = server.into_split();
                tokio::spawn(pump(
                    cr,
                    sw,
                    Arc::clone(&m),
                    Arc::clone(&g),
                    Arc::clone(&up),
                ));
                tokio::spawn(pump(
                    sr,
                    cw,
                    Arc::clone(&m),
                    Arc::clone(&g),
                    Arc::clone(&down),
                ));
            }
        });
        LinkProxy {
            addr,
            mode,
            trickle_gap_micros,
            to_upstream,
            to_client,
        }
    }

    pub fn set_mode(&self, mode: LinkMode) {
        let v = match mode {
            LinkMode::Pass => 0,
            LinkMode::Trickle => 1,
            LinkMode::Blackhole => 2,
        };
        self.mode.store(v, Ordering::SeqCst);
    }

    pub fn trickle_gap(&self) -> Duration {
        Duration::from_micros(self.trickle_gap_micros.load(Ordering::Relaxed))
    }
}

async fn pump(
    mut from: tokio::net::tcp::OwnedReadHalf,
    mut to: tokio::net::tcp::OwnedWriteHalf,
    mode: Arc<AtomicU8>,
    gap: Arc<AtomicU64>,
    forwarded: Arc<AtomicU64>,
) {
    let mut buf = vec![0u8; 16 * 1024];
    loop {
        let n = match from.read(&mut buf).await {
            Ok(0) | Err(_) => {
                let _ = to.shutdown().await;
                return;
            }
            Ok(n) => n,
        };
        if LinkMode::from_u8(mode.load(Ordering::SeqCst)) == LinkMode::Pass {
            if to.write_all(&buf[..n]).await.is_err() {
                return;
            }
            forwarded.fetch_add(n as u64, Ordering::Relaxed);
            continue;
        }
        for byte in &buf[..n] {
            match LinkMode::from_u8(mode.load(Ordering::SeqCst)) {
                LinkMode::Blackhole => continue,
                LinkMode::Trickle => {
                    tokio::time::sleep(Duration::from_micros(gap.load(Ordering::Relaxed))).await;
                    if to.write_all(std::slice::from_ref(byte)).await.is_err() {
                        return;
                    }
                    forwarded.fetch_add(1, Ordering::Relaxed);
                }
                LinkMode::Pass => {
                    if to.write_all(std::slice::from_ref(byte)).await.is_err() {
                        return;
                    }
                    forwarded.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }
}

pub fn soak() -> Duration {
    std::env::var("LINK_SOAK_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .map_or(Duration::from_secs(20), Duration::from_secs)
}
