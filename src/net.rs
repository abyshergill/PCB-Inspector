//! Ethernet trigger I/O.
//!
//! * Mode 1 (software-dominant): [`OutboundTrigger`] sends a `TRIGGER\n`
//!   packet to a PLC on an interval and reports each success/failure.
//! * Mode 2 (hardware-dominant): [`InboundListener`] waits for a PLC/sensor
//!   signal over TCP or UDP and reports every trigger.

use std::io::{ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const TRIGGER_PAYLOAD: &[u8] = b"TRIGGER\n";
/// After a failed TCP (re)connect, wait this long before trying again.
pub const RECONNECT_BACKOFF: Duration = Duration::from_secs(5);
const POLL_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Protocol {
    Udp,
    Tcp,
}

impl Protocol {
    pub fn label(self) -> &'static str {
        match self {
            Protocol::Udp => "UDP",
            Protocol::Tcp => "TCP",
        }
    }
}

fn resolve(host: &str, port: u16) -> std::io::Result<SocketAddr> {
    (host.trim(), port)
        .to_socket_addrs()?
        .next()
        .ok_or_else(|| std::io::Error::new(ErrorKind::NotFound, format!("cannot resolve {host}:{port}")))
}

// ---------------------------------------------------------------- outbound

#[derive(Debug, Clone)]
pub enum OutboundEvent {
    Sent,
    Failed(String),
}

enum Conn {
    Tcp(TcpStream),
    Udp(UdpSocket),
}

fn connect(host: &str, port: u16, proto: Protocol, timeout: Duration) -> std::io::Result<Conn> {
    let addr = resolve(host, port)?;
    match proto {
        Protocol::Tcp => {
            let s = TcpStream::connect_timeout(&addr, timeout)?;
            s.set_write_timeout(Some(timeout))?;
            s.set_nodelay(true)?;
            Ok(Conn::Tcp(s))
        }
        Protocol::Udp => {
            let bind = if addr.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" };
            let s = UdpSocket::bind(bind)?;
            s.connect(addr)?;
            Ok(Conn::Udp(s))
        }
    }
}

fn send_payload(conn: &mut Conn) -> std::io::Result<()> {
    match conn {
        Conn::Tcp(s) => s.write_all(TRIGGER_PAYLOAD),
        Conn::Udp(s) => s.send(TRIGGER_PAYLOAD).map(|_| ()),
    }
}

/// Sends one trigger immediately (the "Send Test Trigger Now" button).
pub fn send_once(host: &str, port: u16, proto: Protocol, timeout: Duration) -> std::io::Result<()> {
    let mut c = connect(host, port, proto, timeout)?;
    send_payload(&mut c)
}

pub struct OutboundTrigger {
    stop: Arc<AtomicBool>,
    interval_ms: Arc<AtomicU64>,
    handle: Option<JoinHandle<()>>,
    pub events: Receiver<OutboundEvent>,
}

impl OutboundTrigger {
    /// Connects (TCP) and starts the interval thread. Returns the connect
    /// error so the UI can report it instead of failing silently.
    pub fn start(host: &str, port: u16, proto: Protocol, interval_ms: u64, timeout: Duration) -> std::io::Result<Self> {
        let first = if proto == Protocol::Tcp { Some(connect(host, port, proto, timeout)?) } else { None };
        let stop = Arc::new(AtomicBool::new(false));
        let interval = Arc::new(AtomicU64::new(interval_ms.max(1)));
        let (tx, rx) = channel();
        let (host, stop2, interval2) = (host.to_string(), stop.clone(), interval.clone());
        let handle = thread::spawn(move || {
            outbound_loop(host, port, proto, timeout, first, stop2, interval2, tx);
        });
        Ok(Self { stop, interval_ms: interval, handle: Some(handle), events: rx })
    }

    pub fn set_interval(&self, ms: u64) {
        self.interval_ms.store(ms.max(1), Ordering::Relaxed);
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for OutboundTrigger {
    fn drop(&mut self) {
        self.stop();
    }
}

#[allow(clippy::too_many_arguments)]
fn outbound_loop(
    host: String,
    port: u16,
    proto: Protocol,
    timeout: Duration,
    mut conn: Option<Conn>,
    stop: Arc<AtomicBool>,
    interval_ms: Arc<AtomicU64>,
    tx: Sender<OutboundEvent>,
) {
    let mut next_reconnect = Instant::now();
    let mut last_tick = Instant::now();
    if proto == Protocol::Udp {
        conn = connect(&host, port, proto, timeout).ok();
    }
    while !stop.load(Ordering::Relaxed) {
        thread::sleep(POLL_INTERVAL.min(Duration::from_millis(interval_ms.load(Ordering::Relaxed))));
        if last_tick.elapsed() < Duration::from_millis(interval_ms.load(Ordering::Relaxed)) {
            continue;
        }
        last_tick = Instant::now();
        if conn.is_none() {
            if Instant::now() < next_reconnect {
                let _ = tx.send(OutboundEvent::Failed("not connected (waiting to retry)".into()));
                continue;
            }
            match connect(&host, port, proto, timeout) {
                Ok(c) => conn = Some(c),
                Err(e) => {
                    next_reconnect = Instant::now() + RECONNECT_BACKOFF;
                    let _ = tx.send(OutboundEvent::Failed(e.to_string()));
                    continue;
                }
            }
        }
        match send_payload(conn.as_mut().unwrap()) {
            Ok(()) => {
                let _ = tx.send(OutboundEvent::Sent);
            }
            Err(e) => {
                // A broken TCP socket is never reusable (e.g. PLC restarted).
                conn = None;
                next_reconnect = Instant::now() + RECONNECT_BACKOFF;
                let _ = tx.send(OutboundEvent::Failed(e.to_string()));
            }
        }
    }
}

// ----------------------------------------------------------------- inbound

#[derive(Debug, Clone)]
pub enum InboundEvent {
    /// Socket bound successfully (carries the actual local address).
    Listening(SocketAddr),
    Trigger(Vec<u8>),
    Error(String),
}

pub struct InboundListener {
    stop: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
    pub events: Receiver<InboundEvent>,
}

impl InboundListener {
    /// Binds synchronously (so port-in-use errors are returned immediately)
    /// and then serves in a background thread. TCP accepts clients one after
    /// another; UDP treats every non-empty datagram as one trigger.
    pub fn start(host: &str, port: u16, proto: Protocol) -> std::io::Result<Self> {
        let host = if host.trim().is_empty() { "0.0.0.0" } else { host.trim() };
        let addr = resolve(host, port)?;
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel();
        let handle = match proto {
            Protocol::Udp => {
                let sock = UdpSocket::bind(addr)?;
                sock.set_read_timeout(Some(POLL_INTERVAL))?;
                let _ = tx.send(InboundEvent::Listening(sock.local_addr()?));
                let stop = stop.clone();
                thread::spawn(move || serve_udp(sock, stop, tx))
            }
            Protocol::Tcp => {
                let l = TcpListener::bind(addr)?;
                l.set_nonblocking(true)?;
                let _ = tx.send(InboundEvent::Listening(l.local_addr()?));
                let stop = stop.clone();
                thread::spawn(move || serve_tcp(l, stop, tx))
            }
        };
        Ok(Self { stop, handle: Some(handle), events: rx })
    }

    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for InboundListener {
    fn drop(&mut self) {
        self.stop();
    }
}

fn serve_udp(sock: UdpSocket, stop: Arc<AtomicBool>, tx: Sender<InboundEvent>) {
    let mut buf = [0u8; 4096];
    while !stop.load(Ordering::Relaxed) {
        match sock.recv_from(&mut buf) {
            Ok((n, _)) if n > 0 => {
                let _ = tx.send(InboundEvent::Trigger(buf[..n].to_vec()));
            }
            Ok(_) => {}
            // Timeouts poll the stop flag; Windows reports ICMP "port
            // unreachable" from earlier sends as a reset, which is harmless.
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::ConnectionReset) => {}
            Err(e) => {
                let _ = tx.send(InboundEvent::Error(e.to_string()));
                return;
            }
        }
    }
}

fn serve_tcp(listener: TcpListener, stop: Arc<AtomicBool>, tx: Sender<InboundEvent>) {
    let mut buf = [0u8; 4096];
    while !stop.load(Ordering::Relaxed) {
        let mut conn = match listener.accept() {
            Ok((c, _)) => c,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(20));
                continue;
            }
            Err(e) => {
                let _ = tx.send(InboundEvent::Error(e.to_string()));
                return;
            }
        };
        let _ = conn.set_nonblocking(false);
        let _ = conn.set_read_timeout(Some(POLL_INTERVAL));
        while !stop.load(Ordering::Relaxed) {
            match conn.read(&mut buf) {
                Ok(0) => break, // client closed: back to accept() for the next one
                Ok(n) => {
                    let _ = tx.send(InboundEvent::Trigger(buf[..n].to_vec()));
                }
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
                Err(_) => break,
            }
        }
    }
}
