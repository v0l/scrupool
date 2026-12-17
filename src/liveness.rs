use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use axum::extract::connect_info::Connected;
use axum::serve::{IncomingStream, Listener};
use serde::Serialize;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::{TcpListener, TcpStream};
use tokio::time::Instant;

#[derive(Debug, Default)]
pub struct LinkCounters {
    read: AtomicU64,
    written: AtomicU64,
    closed: AtomicBool,
    app_rtt_micros: AtomicU64,
    peer_ping_gap_micros: AtomicU64,
    #[cfg(target_os = "linux")]
    fd: std::sync::atomic::AtomicI32,
}

impl LinkCounters {
    pub fn bytes_read(&self) -> u64 {
        self.read.load(Ordering::Relaxed)
    }

    pub fn bytes_written(&self) -> u64 {
        self.written.load(Ordering::Relaxed)
    }

    pub fn record_app_rtt(&self, rtt: Duration) {
        self.app_rtt_micros.store(micros(rtt), Ordering::Relaxed);
    }

    pub fn record_peer_ping_gap(&self, gap: Duration) {
        self.peer_ping_gap_micros
            .store(micros(gap), Ordering::Relaxed);
    }

    fn app_rtt(&self) -> Duration {
        Duration::from_micros(self.app_rtt_micros.load(Ordering::Relaxed))
    }

    fn peer_ping_gap(&self) -> Duration {
        Duration::from_micros(self.peer_ping_gap_micros.load(Ordering::Relaxed))
    }

    pub fn kernel(&self) -> Option<KernelTcp> {
        if self.closed.load(Ordering::Acquire) {
            return None;
        }
        #[cfg(target_os = "linux")]
        {
            kernel_tcp(self.fd.load(Ordering::Relaxed))
        }
        #[cfg(not(target_os = "linux"))]
        {
            None
        }
    }
}

fn micros(d: Duration) -> u64 {
    d.as_micros().min(u128::from(u64::MAX)) as u64
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KernelTcp {
    pub bytes_received: u64,
    pub bytes_acked: u64,
    pub rtt: Duration,
}

#[cfg(target_os = "linux")]
fn kernel_tcp(fd: i32) -> Option<KernelTcp> {
    if fd < 0 {
        return None;
    }
    let mut info: libc::tcp_info = unsafe { std::mem::zeroed() };
    let mut len = std::mem::size_of::<libc::tcp_info>() as libc::socklen_t;
    let rc = unsafe {
        libc::getsockopt(
            fd,
            libc::IPPROTO_TCP,
            libc::TCP_INFO,
            (&mut info as *mut libc::tcp_info).cast(),
            &mut len,
        )
    };
    let needed = std::mem::offset_of!(libc::tcp_info, tcpi_bytes_received) + 8;
    if rc != 0 || (len as usize) < needed {
        return None;
    }
    Some(KernelTcp {
        bytes_received: info.tcpi_bytes_received,
        bytes_acked: info.tcpi_bytes_acked,
        rtt: Duration::from_micros(u64::from(info.tcpi_rtt) + 4 * u64::from(info.tcpi_rttvar)),
    })
}

pub struct CountedStream {
    inner: TcpStream,
    link: Arc<LinkCounters>,
}

impl CountedStream {
    pub fn new(inner: TcpStream) -> Self {
        let link = Arc::new(LinkCounters::default());
        #[cfg(target_os = "linux")]
        {
            use std::os::fd::AsRawFd;
            link.fd.store(inner.as_raw_fd(), Ordering::Relaxed);
        }
        Self { inner, link }
    }

    pub fn link(&self) -> Arc<LinkCounters> {
        Arc::clone(&self.link)
    }
}

impl Drop for CountedStream {
    fn drop(&mut self) {
        self.link.closed.store(true, Ordering::Release);
    }
}

impl AsyncRead for CountedStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        let before = buf.filled().len();
        let res = Pin::new(&mut this.inner).poll_read(cx, buf);
        let got = buf.filled().len().saturating_sub(before) as u64;
        if got > 0 {
            this.link.read.fetch_add(got, Ordering::Relaxed);
        }
        res
    }
}

impl AsyncWrite for CountedStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        let res = Pin::new(&mut this.inner).poll_write(cx, buf);
        if let Poll::Ready(Ok(n)) = &res {
            this.link.written.fetch_add(*n as u64, Ordering::Relaxed);
        }
        res
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_flush(cx)
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}

#[derive(Debug, Clone)]
pub struct PeerConn {
    pub addr: SocketAddr,
    pub link: Arc<LinkCounters>,
}

pub struct CountingListener {
    inner: TcpListener,
}

impl CountingListener {
    pub fn new(inner: TcpListener) -> Self {
        Self { inner }
    }
}

impl Listener for CountingListener {
    type Io = CountedStream;
    type Addr = PeerConn;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        let (mut tcp, addr) = Listener::accept(&mut self.inner).await;
        crate::http::prepare_accepted_socket(&mut tcp);
        let stream = CountedStream::new(tcp);
        let link = stream.link();
        (stream, PeerConn { addr, link })
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        Ok(PeerConn {
            addr: self.inner.local_addr()?,
            link: Arc::new(LinkCounters::default()),
        })
    }
}

impl Connected<IncomingStream<'_, CountingListener>> for PeerConn {
    fn connect_info(stream: IncomingStream<'_, CountingListener>) -> Self {
        stream.remote_addr().clone()
    }
}

pub fn peer_addr(extensions: &axum::http::Extensions) -> Option<SocketAddr> {
    use axum::extract::ConnectInfo;
    extensions
        .get::<ConnectInfo<PeerConn>>()
        .map(|c| c.0.addr)
        .or_else(|| extensions.get::<ConnectInfo<SocketAddr>>().map(|c| c.0))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PeerPath {
    Direct,
    Proxied,
}

impl PeerPath {
    pub fn label(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Proxied => "proxied",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Moved {
    app_read: u64,
    kernel_received: u64,
    kernel_acked: u64,
}

pub fn idle_limit(cadence: Duration, missed_keepalives: u32, round_trip: Duration) -> Duration {
    cadence
        .saturating_mul(missed_keepalives)
        .saturating_add(round_trip)
}

pub struct LinkWatch {
    link: Arc<LinkCounters>,
    path: PeerPath,
    keepalive: Duration,
    missed_keepalives: u32,
    last: Moved,
    last_moved_at: Instant,
    started_at: Instant,
    kernel_rtt: Duration,
}

impl LinkWatch {
    pub fn new(
        link: Arc<LinkCounters>,
        path: PeerPath,
        keepalive: Duration,
        missed_keepalives: u32,
    ) -> Self {
        let now = Instant::now();
        let mut watch = Self {
            link,
            path,
            keepalive,
            missed_keepalives,
            last: Moved::default(),
            last_moved_at: now,
            started_at: now,
            kernel_rtt: Duration::ZERO,
        };
        watch.last = watch.sample();
        watch
    }

    fn sample(&mut self) -> Moved {
        let mut moved = Moved {
            app_read: self.link.bytes_read(),
            ..Moved::default()
        };
        if let Some(k) = self.link.kernel() {
            self.kernel_rtt = k.rtt;
            moved.kernel_received = k.bytes_received;
            if self.path == PeerPath::Direct {
                moved.kernel_acked = k.bytes_acked;
            }
        }
        moved
    }

    pub fn observe(&mut self) {
        let now = Instant::now();
        let current = self.sample();
        if current != self.last {
            self.last = current;
            self.last_moved_at = now;
        }
    }

    pub fn frame_received(&mut self) {
        self.observe();
    }

    pub fn peer_ping_gap(&self, gap: Duration) {
        self.link.record_peer_ping_gap(gap);
    }

    pub fn app_round_trip(&self, rtt: Duration) {
        self.link.record_app_rtt(rtt);
    }

    pub fn round_trip(&self) -> Duration {
        self.kernel_rtt.max(self.link.app_rtt())
    }

    pub fn cadence(&self) -> Duration {
        self.keepalive.max(self.link.peer_ping_gap())
    }

    pub fn limit(&self) -> Duration {
        idle_limit(self.cadence(), self.missed_keepalives, self.round_trip())
    }

    pub fn idle_for(&mut self) -> Duration {
        self.observe();
        self.last_moved_at.elapsed()
    }

    pub fn is_idle(&mut self) -> bool {
        self.idle_for() > self.limit()
    }

    pub fn check_every(&self) -> Duration {
        self.keepalive / 4
    }

    pub async fn guard<F: std::future::Future>(&mut self, fut: F) -> Option<F::Output> {
        tokio::pin!(fut);
        let mut check = tokio::time::interval(self.check_every());
        check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                out = &mut fut => return Some(out),
                _ = check.tick() => {
                    if self.is_idle() {
                        return None;
                    }
                }
            }
        }
    }

    pub fn report(&mut self) -> LinkReport {
        let idle = self.idle_for();
        LinkReport {
            path: self.path,
            bytes_in: self.link.bytes_read(),
            bytes_out: self.link.bytes_written(),
            since_last_byte: idle,
            limit: self.limit(),
            session: self.started_at.elapsed(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LinkReport {
    pub path: PeerPath,
    pub bytes_in: u64,
    pub bytes_out: u64,
    pub since_last_byte: Duration,
    pub limit: Duration,
    pub session: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionEnd {
    PeerClosed,
    ReadError,
    WriteError,
    Idle,
    JobFeedClosed,
}

impl SessionEnd {
    pub const ALL: [SessionEnd; 5] = [
        Self::PeerClosed,
        Self::ReadError,
        Self::WriteError,
        Self::Idle,
        Self::JobFeedClosed,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::PeerClosed => "peer_closed",
            Self::ReadError => "read_error",
            Self::WriteError => "write_error",
            Self::Idle => "idle_no_bytes",
            Self::JobFeedClosed => "job_feed_closed",
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|r| *r == self).unwrap_or(0)
    }
}

pub const READ_ERROR_TEXT_MAX_CHARS: usize = 160;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadErrorKind {
    Protocol,
    IoReset,
    Utf8,
    Capacity,
    Other,
}

impl ReadErrorKind {
    pub const ALL: [ReadErrorKind; 5] = [
        Self::Protocol,
        Self::IoReset,
        Self::Utf8,
        Self::Capacity,
        Self::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Protocol => "protocol",
            Self::IoReset => "io_reset",
            Self::Utf8 => "utf8",
            Self::Capacity => "capacity",
            Self::Other => "other",
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|r| *r == self).unwrap_or(0)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadFailure {
    pub kind: ReadErrorKind,
    pub text: String,
}

fn websocket_error_in<'a>(err: &'a (dyn std::error::Error + 'static)) -> Option<&'a tungstenite::Error> {
    let mut cur: Option<&'a (dyn std::error::Error + 'static)> = Some(err);
    while let Some(e) = cur {
        if let Some(ws) = e.downcast_ref::<tungstenite::Error>() {
            return Some(ws);
        }
        cur = e.source();
    }
    None
}

fn io_reset(kind: io::ErrorKind) -> bool {
    matches!(
        kind,
        io::ErrorKind::ConnectionReset
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::BrokenPipe
            | io::ErrorKind::UnexpectedEof
    )
}

fn bounded_text(raw: &str) -> String {
    raw.chars()
        .take(READ_ERROR_TEXT_MAX_CHARS)
        .map(|c| if c.is_control() { '?' } else { c })
        .collect()
}

impl ReadFailure {
    pub fn from_error(err: &(dyn std::error::Error + 'static)) -> Self {
        use tungstenite::error::ProtocolError;
        let Some(ws) = websocket_error_in(err) else {
            return Self { kind: ReadErrorKind::Other, text: bounded_text(&err.to_string()) };
        };
        let kind = match ws {
            tungstenite::Error::Io(e) if io_reset(e.kind()) => ReadErrorKind::IoReset,
            tungstenite::Error::Protocol(ProtocolError::ResetWithoutClosingHandshake) => {
                ReadErrorKind::IoReset
            }
            tungstenite::Error::Protocol(_) => ReadErrorKind::Protocol,
            tungstenite::Error::Utf8(_) => ReadErrorKind::Utf8,
            tungstenite::Error::Capacity(_) => ReadErrorKind::Capacity,
            _ => ReadErrorKind::Other,
        };
        let text = match ws {
            tungstenite::Error::Utf8(_) => "UTF-8 encoding error".to_owned(),
            other => bounded_text(&other.to_string()),
        };
        Self { kind, text }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    pub const IDLE_LIMIT_VECTORS: [(u64, u32, u64, u64); 7] = [
        (15_000, 6, 0, 90_000),
        (15_000, 3, 0, 45_000),
        (15_000, 4, 250, 60_250),
        (2_000, 1, 0, 2_000),
        (60_000, 2, 1_500, 121_500),
        (500, 10, 40, 5_040),
        (1, 0, 7, 7),
    ];

    #[test]
    fn limit_is_whole_missed_keepalives_plus_round_trip() {
        for (cadence_ms, missed, rtt_ms, expected_ms) in IDLE_LIMIT_VECTORS {
            assert_eq!(
                idle_limit(
                    Duration::from_millis(cadence_ms),
                    missed,
                    Duration::from_millis(rtt_ms)
                ),
                Duration::from_millis(expected_ms),
                "cadence {cadence_ms} ms, missed {missed}, rtt {rtt_ms} ms"
            );
        }
    }

    #[test]
    fn every_read_error_kind_has_a_distinct_label() {
        let mut labels: Vec<&str> = ReadErrorKind::ALL.iter().map(|e| e.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), ReadErrorKind::ALL.len());
        for (i, e) in ReadErrorKind::ALL.iter().enumerate() {
            assert_eq!(e.index(), i);
        }
    }

    #[test]
    fn websocket_errors_are_classified_by_kind() {
        use tungstenite::error::{CapacityError, ProtocolError};
        let cases: Vec<(tungstenite::Error, ReadErrorKind)> = vec![
            (
                tungstenite::Error::Protocol(ProtocolError::UnmaskedFrameFromClient),
                ReadErrorKind::Protocol,
            ),
            (
                tungstenite::Error::Protocol(ProtocolError::ResetWithoutClosingHandshake),
                ReadErrorKind::IoReset,
            ),
            (
                tungstenite::Error::Io(io::Error::from(io::ErrorKind::ConnectionReset)),
                ReadErrorKind::IoReset,
            ),
            (
                tungstenite::Error::Io(io::Error::from(io::ErrorKind::PermissionDenied)),
                ReadErrorKind::Other,
            ),
            (tungstenite::Error::Utf8("secret-token-bytes".into()), ReadErrorKind::Utf8),
            (
                tungstenite::Error::Capacity(CapacityError::MessageTooLong { size: 9, max_size: 4 }),
                ReadErrorKind::Capacity,
            ),
            (tungstenite::Error::AlreadyClosed, ReadErrorKind::Other),
        ];
        for (err, kind) in cases {
            let wrapped = axum::Error::new(err);
            let failure = ReadFailure::from_error(&wrapped);
            assert_eq!(failure.kind, kind, "{}", failure.text);
            assert!(!failure.text.contains("secret-token"), "{}", failure.text);
        }
    }

    #[test]
    fn read_error_text_is_bounded_and_single_line() {
        let long = io::Error::other(format!("a\nb{}", "x".repeat(1000)));
        let failure = ReadFailure::from_error(&long);
        assert_eq!(failure.kind, ReadErrorKind::Other);
        assert_eq!(failure.text.chars().count(), READ_ERROR_TEXT_MAX_CHARS);
        assert!(!failure.text.contains('\n'));
    }

    #[test]
    fn every_session_end_has_a_distinct_label() {
        let mut labels: Vec<&str> = SessionEnd::ALL.iter().map(|e| e.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), SessionEnd::ALL.len());
        for (i, e) in SessionEnd::ALL.iter().enumerate() {
            assert_eq!(e.index(), i);
        }
    }

    async fn pair() -> (CountedStream, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let client = TcpStream::connect(addr).await.unwrap();
        let (server, _) = listener.accept().await.unwrap();
        (CountedStream::new(server), client)
    }

    #[tokio::test]
    async fn counted_stream_counts_bytes_both_ways() {
        let (mut server, mut client) = pair().await;
        let link = server.link();
        client.write_all(b"hello").await.unwrap();
        let mut buf = [0u8; 5];
        server.read_exact(&mut buf).await.unwrap();
        server.write_all(b"abc").await.unwrap();
        assert_eq!(link.bytes_read(), 5);
        assert_eq!(link.bytes_written(), 3);
        drop(server);
        assert!(link.kernel().is_none());
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn bytes_waiting_in_the_kernel_count_as_moved() {
        let (server, mut client) = pair().await;
        let mut watch = LinkWatch::new(server.link(), PeerPath::Proxied, Duration::from_secs(1), 1);
        let before = watch.last_moved_at;
        tokio::time::sleep(Duration::from_millis(20)).await;
        client.write_all(b"x").await.unwrap();
        tokio::time::sleep(Duration::from_millis(20)).await;
        watch.observe();
        assert!(watch.last_moved_at > before);
        assert_eq!(server.link().bytes_read(), 0);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn acked_sends_count_only_for_a_direct_peer() {
        for (path, expect_moved) in [(PeerPath::Direct, true), (PeerPath::Proxied, false)] {
            let (mut server, _client) = pair().await;
            let mut watch = LinkWatch::new(server.link(), path, Duration::from_secs(1), 1);
            let before = watch.last_moved_at;
            tokio::time::sleep(Duration::from_millis(20)).await;
            server.write_all(b"ping").await.unwrap();
            tokio::time::sleep(Duration::from_millis(20)).await;
            watch.observe();
            assert_eq!(watch.last_moved_at > before, expect_moved, "{path:?}");
        }
    }

    #[tokio::test]
    async fn guard_gives_up_after_the_limit_with_no_bytes() {
        let (server, _client) = pair().await;
        let mut watch = LinkWatch::new(
            server.link(),
            PeerPath::Proxied,
            Duration::from_millis(100),
            2,
        );
        let started = std::time::Instant::now();
        let out = watch.guard(std::future::pending::<()>()).await;
        let took = started.elapsed();
        assert!(out.is_none());
        assert!(took >= Duration::from_millis(200), "{took:?}");
        assert!(took < Duration::from_millis(800), "{took:?}");
        assert!(watch.is_idle());
    }

    #[tokio::test]
    async fn guard_returns_the_output_while_bytes_move() {
        let (server, mut client) = pair().await;
        let mut watch = LinkWatch::new(
            server.link(),
            PeerPath::Proxied,
            Duration::from_millis(100),
            2,
        );
        let feeder = tokio::spawn(async move {
            for _ in 0..20 {
                tokio::time::sleep(Duration::from_millis(50)).await;
                client.write_all(b".").await.unwrap();
            }
            client
        });
        let out = watch
            .guard(tokio::time::sleep(Duration::from_millis(900)))
            .await;
        assert!(out.is_some());
        drop(feeder.await.unwrap());
    }

    #[tokio::test]
    async fn a_slower_peer_ping_cadence_and_round_trip_widen_the_limit() {
        let (server, _client) = pair().await;
        let link = server.link();
        let watch = LinkWatch::new(
            Arc::clone(&link),
            PeerPath::Proxied,
            Duration::from_secs(5),
            4,
        );
        assert_eq!(watch.limit(), Duration::from_secs(20) + watch.kernel_rtt);
        link.record_peer_ping_gap(Duration::from_secs(50));
        link.record_peer_ping_gap(Duration::from_secs(15));
        link.record_app_rtt(Duration::from_secs(2));
        assert_eq!(watch.cadence(), Duration::from_secs(15));
        assert_eq!(watch.limit(), Duration::from_secs(62));
    }
}
