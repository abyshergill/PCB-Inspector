use pcb_inspector::net::*;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream, UdpSocket};
use std::time::Duration;

const T: Duration = Duration::from_secs(2);

fn next_trigger(l: &InboundListener) -> Vec<u8> {
    loop {
        match l.events.recv_timeout(Duration::from_secs(3)).expect("event") {
            InboundEvent::Trigger(d) => return d,
            InboundEvent::Error(e) => panic!("{e}"),
            InboundEvent::Listening(_) => {}
        }
    }
}

fn addr_of(l: &InboundListener) -> std::net::SocketAddr {
    match l.events.recv_timeout(Duration::from_secs(3)).unwrap() {
        InboundEvent::Listening(a) => a,
        e => panic!("{e:?}"),
    }
}

#[test]
fn udp_listener_receives_each_datagram() {
    let mut l = InboundListener::start("127.0.0.1", 0, Protocol::Udp).unwrap();
    let a = addr_of(&l);
    let s = UdpSocket::bind("127.0.0.1:0").unwrap();
    s.send_to(b"one", a).unwrap();
    s.send_to(b"two", a).unwrap();
    assert_eq!(next_trigger(&l), b"one");
    assert_eq!(next_trigger(&l), b"two");
    l.stop();
}

#[test]
fn tcp_listener_serves_successive_short_lived_clients() {
    let mut l = InboundListener::start("127.0.0.1", 0, Protocol::Tcp).unwrap();
    let a = addr_of(&l);
    for msg in [&b"first"[..], b"second"] {
        let mut c = TcpStream::connect(a).unwrap();
        c.write_all(msg).unwrap();
        drop(c);
        assert_eq!(next_trigger(&l), msg);
    }
    l.stop();
}

#[test]
fn listener_reports_port_in_use_and_stop_frees_port() {
    let hold = UdpSocket::bind("127.0.0.1:0").unwrap();
    let port = hold.local_addr().unwrap().port();
    assert!(InboundListener::start("127.0.0.1", port, Protocol::Udp).is_err());
    drop(hold);
    let mut l = InboundListener::start("127.0.0.1", port, Protocol::Tcp).unwrap();
    l.stop();
    let mut l2 = InboundListener::start("127.0.0.1", port, Protocol::Tcp).unwrap();
    l2.stop();
}

#[test]
fn send_once_udp_and_tcp() {
    let u = UdpSocket::bind("127.0.0.1:0").unwrap();
    u.set_read_timeout(Some(T)).unwrap();
    send_once("127.0.0.1", u.local_addr().unwrap().port(), Protocol::Udp, T).unwrap();
    let mut buf = [0u8; 32];
    let n = u.recv(&mut buf).unwrap();
    assert_eq!(&buf[..n], TRIGGER_PAYLOAD);

    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let h = std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        let mut b = Vec::new();
        s.read_to_end(&mut b).unwrap();
        b
    });
    send_once("127.0.0.1", port, Protocol::Tcp, T).unwrap();
    assert_eq!(h.join().unwrap(), TRIGGER_PAYLOAD);
}

#[test]
fn tcp_connect_failure_is_reported() {
    let port = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    }; // closed again
    assert!(send_once("127.0.0.1", port, Protocol::Tcp, T).is_err());
    assert!(OutboundTrigger::start("127.0.0.1", port, Protocol::Tcp, 50, T).is_err());
}

#[test]
fn outbound_trigger_sends_on_interval_and_stops() {
    let u = UdpSocket::bind("127.0.0.1:0").unwrap();
    u.set_read_timeout(Some(T)).unwrap();
    let mut o = OutboundTrigger::start("127.0.0.1", u.local_addr().unwrap().port(), Protocol::Udp, 30, T).unwrap();
    let mut buf = [0u8; 32];
    for _ in 0..3 {
        let n = u.recv(&mut buf).unwrap();
        assert_eq!(&buf[..n], TRIGGER_PAYLOAD);
        assert!(matches!(o.events.recv_timeout(T).unwrap(), OutboundEvent::Sent));
    }
    o.stop();
}

#[test]
fn outbound_tcp_reconnect_after_peer_restart_reports_failure() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let mut o = OutboundTrigger::start("127.0.0.1", port, Protocol::Tcp, 30, T).unwrap();
    let (mut s, _) = l.accept().unwrap();
    s.set_read_timeout(Some(T)).unwrap();
    let mut buf = [0u8; 64];
    assert!(s.read(&mut buf).unwrap() > 0);
    drop(s);
    drop(l); // PLC goes away
    let mut saw_failure = false;
    for _ in 0..200 {
        if let Ok(OutboundEvent::Failed(_)) = o.events.recv_timeout(Duration::from_millis(50)) {
            saw_failure = true;
            break;
        }
    }
    assert!(saw_failure);
    o.stop();
}
