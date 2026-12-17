mod support;

use std::io::Write;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use scruple::pool::PoolClientMsg;
use support::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

static SERIAL: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[derive(Clone, Default)]
struct LogBuf(Arc<Mutex<Vec<u8>>>);

impl Write for LogBuf {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogBuf {
    type Writer = LogBuf;
    fn make_writer(&'a self) -> LogBuf {
        self.clone()
    }
}

fn log() -> &'static LogBuf {
    static LOG: OnceLock<LogBuf> = OnceLock::new();
    LOG.get_or_init(|| {
        let buf = LogBuf::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(buf.clone())
            .with_ansi(false)
            .finish();
        tracing::subscriber::set_global_default(subscriber).unwrap();
        buf
    })
}

fn log_text() -> String {
    String::from_utf8_lossy(&log().0.lock().unwrap()).into_owned()
}

fn masked_text_frame(payload: &[u8]) -> Vec<u8> {
    let mut frame = vec![0x81];
    if payload.len() < 126 {
        frame.push(0x80 | payload.len() as u8);
    } else {
        frame.push(0x80 | 126);
        frame.extend_from_slice(&(payload.len() as u16).to_be_bytes());
    }
    frame.extend_from_slice(&[0; 4]);
    frame.extend_from_slice(payload);
    frame
}

async fn raw_session(pool: &Pool, address: &str, worker: &str) -> TcpStream {
    let mut tcp = TcpStream::connect(pool.addr).await.unwrap();
    let request = format!(
        "GET /ws HTTP/1.1\r\nHost: {}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n",
        pool.addr
    );
    tcp.write_all(request.as_bytes()).await.unwrap();
    let mut buf = vec![0u8; 4096];
    let n = tcp.read(&mut buf).await.unwrap();
    assert!(String::from_utf8_lossy(&buf[..n]).contains("101"));
    let hello = serde_json::to_vec(&PoolClientMsg::Hello {
        protocol: scruple::pool::PROTOCOL_VERSION.into(),
        address: address.into(),
        worker: worker.into(),
        agent: "raw".into(),
        reported_hps: 0,
    })
    .unwrap();
    tcp.write_all(&masked_text_frame(&hello)).await.unwrap();
    let mut seen = String::new();
    while !seen.contains("job") {
        let n = tcp.read(&mut buf).await.unwrap();
        assert!(n > 0, "closed before the first job");
        seen.push_str(&String::from_utf8_lossy(&buf[..n]));
    }
    tcp
}

#[allow(deprecated)]
fn reset(tcp: TcpStream) {
    tcp.set_linger(Some(Duration::ZERO)).unwrap();
    drop(tcp);
}

async fn wait_for_read_error(pool: &Pool) {
    for _ in 0..200 {
        let total: u64 = pool
            .coord
            .metrics
            .snapshot()
            .read_errors_by_kind
            .iter()
            .map(|r| r.count)
            .sum();
        if total > 0 {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("no read error recorded, log: {}", log_text());
}

fn kind_count(pool: &Pool, kind: &str) -> u64 {
    pool.coord
        .metrics
        .snapshot()
        .read_errors_by_kind
        .iter()
        .find(|r| r.reason == kind)
        .unwrap()
        .count
}

async fn pool_for(tag: &str) -> (FakeNode, Pool) {
    pool_with_conn_cap(tag, 100_000).await
}

async fn pool_with_conn_cap(tag: &str, cap: usize) -> (FakeNode, Pool) {
    log().0.lock().unwrap().clear();
    let node = FakeNode::start(HARD_BITS).await;
    let dir = temp_dir(tag);
    let mut config = pool_config(&node.addr, &dir, &["--verify-threads", "1"]);
    config.max_conns_per_ip = cap;
    let pool = start_pool(config).await;
    (node, pool)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unmasked_frame_is_logged_and_counted_as_a_protocol_error() {
    let _serial = SERIAL.lock().await;
    let (_node, pool) = pool_for("read_error_protocol").await;
    let mut tcp = raw_session(&pool, &devnet_address(), "badframe").await;
    tcp.write_all(&[0x81, 0x05, b's', b'e', b'c', b'r', b'e'])
        .await
        .unwrap();
    wait_for_read_error(&pool).await;

    assert_eq!(kind_count(&pool, "protocol"), 1);
    let disconnect = log_text()
        .lines()
        .find(|l| l.contains("worker disconnected") && l.contains("read_error"))
        .expect("disconnect line")
        .to_owned();
    assert!(
        disconnect.contains("error_kind=\"protocol\""),
        "{disconnect}"
    );
    assert!(disconnect.contains("error=\""), "{disconnect}");
    assert!(!disconnect.contains("secre"), "{disconnect}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_reset_after_the_handshake_is_logged_and_counted_as_io_reset() {
    let _serial = SERIAL.lock().await;
    let (_node, pool) = pool_for("read_error_reset").await;
    let tcp = raw_session(&pool, &devnet_address(), "reset").await;
    reset(tcp);
    wait_for_read_error(&pool).await;

    assert_eq!(kind_count(&pool, "io_reset"), 1);
    let disconnect = log_text()
        .lines()
        .find(|l| l.contains("worker disconnected") && l.contains("read_error"))
        .expect("disconnect line")
        .to_owned();
    assert!(
        disconnect.contains("error_kind=\"io_reset\""),
        "{disconnect}"
    );
    assert!(disconnect.contains("error="), "{disconnect}");
}

#[tokio::test(flavor = "multi_thread")]
async fn address_churn_is_logged_once_and_listed() {
    let _serial = SERIAL.lock().await;
    let (_node, pool) = pool_with_conn_cap("read_error_churn", 3).await;
    let limit = pool.coord.churn.snapshot(0, 1).limit;
    for i in 0..(limit + 3) {
        let tcp = raw_session(&pool, &devnet_address(), &format!("w{i}")).await;
        reset(tcp);
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    for _ in 0..200 {
        if pool
            .coord
            .metrics
            .snapshot()
            .read_errors_by_kind
            .iter()
            .map(|r| r.count)
            .sum::<u64>()
            >= limit + 3
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    let flagged = log_text()
        .lines()
        .filter(|l| l.contains("address connection churn over limit") && l.contains("127.0.0.1"))
        .count();
    assert_eq!(flagged, 1, "{}", log_text());
    let churn = scrupool::admin::read::shares_snapshot(&pool.coord).churn;
    assert_eq!(churn.top[0].address, "127.0.0.1");
    assert!(churn.top[0].over_limit);
    assert_eq!(churn.top[0].connections, limit + 3);
}
