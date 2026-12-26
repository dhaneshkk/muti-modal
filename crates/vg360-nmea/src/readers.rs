//! One thread per link, writing into the [`Hub`]. A link that fails is retried forever with a back-off; its
//! values age meanwhile and the overlay turns to NO DATA.
use crate::config::{LinkSpec, Transport};
use crate::hub::Hub;
use crate::nmea::{strip_datagram, Lines};
use std::io::Read;
use std::net::{Ipv4Addr, SocketAddr, TcpStream, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Running readers; dropping this does not stop them, `stop()` does (tests).
pub struct Readers {
    stop: Arc<AtomicBool>,
}

impl Readers {
    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

const WAIT: Duration = Duration::from_millis(500);
/// a TCP sender silent for this long is taken for a dead connection and dialled again
const TCP_SILENT: Duration = Duration::from_secs(10);

/// Start a reader per link. Specs must have passed `check()`.
pub fn start(links: &[LinkSpec], hub: Arc<Hub>) -> Readers {
    let stop = Arc::new(AtomicBool::new(false));
    for l in links {
        let (l, hub, stop) = (l.clone(), hub.clone(), stop.clone());
        let _ = std::thread::Builder::new().name(format!("nmea {}", l.name)).spawn(move || {
            let mut fails = 0u32;
            while !stop.load(Ordering::Relaxed) {
                let started = Instant::now();
                let e = match l.source {
                    Transport::Udp => udp(&l, &hub, &stop),
                    Transport::Tcp => tcp(&l, &hub, &stop),
                    Transport::Serial => serial(&l, &hub, &stop),
                };
                let Err(e) = e else { return };
                hub.link_error(&l.name, e);
                fails = if started.elapsed() > Duration::from_secs(10) { 1 } else { fails + 1 };
                std::thread::sleep(Duration::from_millis((200u64 << fails.min(5)).min(5_000)));
            }
        });
    }
    Readers { stop }
}

fn idle(e: &std::io::Error) -> bool {
    matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::Interrupted)
}

fn udp(l: &LinkSpec, hub: &Hub, stop: &AtomicBool) -> Result<(), String> {
    let addr = l.listen.as_deref().unwrap_or("");
    let s = UdpSocket::bind(addr).map_err(|e| format!("{addr}: {e}"))?;
    if let Some(g) = l.multicast {
        s.join_multicast_v4(&g, &Ipv4Addr::UNSPECIFIED).map_err(|e| format!("group {g}: {e}"))?;
    }
    s.set_read_timeout(Some(WAIT)).map_err(|e| e.to_string())?;
    let mut buf = [0u8; 65_536];
    while !stop.load(Ordering::Relaxed) {
        match s.recv_from(&mut buf) {
            Ok((n, from)) => {
                let at = Instant::now();
                if !l.allow.is_empty() && !l.allow.contains(&from.ip().to_canonical()) {
                    continue;
                }
                // a datagram holds whole sentences, the last one sometimes without its line end
                for line in strip_datagram(&buf[..n]).split(|b| *b == b'\n').filter(|x| !x.trim_ascii().is_empty()) {
                    hub.ingest(&l.name, line, at);
                }
            }
            Err(e) if idle(&e) => {}
            Err(e) => return Err(e.to_string()),
        }
    }
    Ok(())
}

fn tcp(l: &LinkSpec, hub: &Hub, stop: &AtomicBool) -> Result<(), String> {
    let host = l.host.as_deref().unwrap_or("");
    let addrs: Vec<SocketAddr> = host.to_socket_addrs().map_err(|e| format!("{host}: {e}"))?.collect();
    let addr = addrs.first().ok_or_else(|| format!("{host}: no address"))?;
    let mut s = TcpStream::connect_timeout(addr, Duration::from_secs(3)).map_err(|e| format!("{host}: {e}"))?;
    s.set_read_timeout(Some(WAIT)).map_err(|e| e.to_string())?;
    stream(&mut s, l, hub, stop, Some(TCP_SILENT), |n, _| n == 0)
}

fn serial(l: &LinkSpec, hub: &Hub, stop: &AtomicBool) -> Result<(), String> {
    let dev = l.device.as_deref().unwrap_or("");
    let mut p = vg360_signals::serial::open(dev, l.baud, "none", 1, WAIT)?;
    // an idle line returns nothing after the wait; an unplugged adapter returns nothing at once
    stream(&mut p, l, hub, stop, None, |n, waited| n == 0 && waited < WAIT / 2)
}

/// Read a byte stream until it ends, stamping each sentence when its last byte arrives.
fn stream(
    s: &mut impl Read,
    l: &LinkSpec,
    hub: &Hub,
    stop: &AtomicBool,
    silent: Option<Duration>,
    ended: impl Fn(usize, Duration) -> bool,
) -> Result<(), String> {
    let (mut lines, mut buf, mut heard) = (Lines::default(), [0u8; 4096], Instant::now());
    while !stop.load(Ordering::Relaxed) {
        let t = Instant::now();
        match s.read(&mut buf) {
            Ok(n) if ended(n, t.elapsed()) => return Err(format!("{}: closed", l.describe())),
            Ok(n) => {
                let at = Instant::now();
                if n > 0 {
                    heard = at;
                }
                lines.push(&buf[..n], |line| hub.ingest(&l.name, line, at));
            }
            Err(e) if idle(&e) => {}
            Err(e) => return Err(format!("{}: {e}", l.describe())),
        }
        if silent.is_some_and(|d| heard.elapsed() > d) {
            return Err(format!("{}: nothing received for {} s", l.describe(), heard.elapsed().as_secs()));
        }
    }
    Ok(())
}
