//! Bench test (plan B1, "Bench test" row of the verification table): simulated devices on this machine.
//!
//! * a Modbus TCP server (an FX3U PLC or a Waveshare DI module behind Modbus TCP),
//! * a Modbus RTU slave on a pseudo-terminal (the RS-485 line, through the real termios code path),
//! * an MQTT broker.
//!
//! Each test toggles an input and checks the board follows within one frame period at 5 fps (200 ms), then cuts
//! the device off and checks the signal goes **energised** once its reading is older than the timeout (fail-safe).
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use vg360_signals::{readers, Board, SignalSpec};

const FRAME: Duration = Duration::from_millis(200);

fn spec(json: &str) -> SignalSpec {
    let s: SignalSpec = serde_json::from_str(json).unwrap();
    s.check().unwrap();
    s
}

/// Wait until `f` holds; returns how long it took.
fn until(limit: Duration, mut f: impl FnMut() -> bool) -> Option<Duration> {
    let t = Instant::now();
    while t.elapsed() < limit {
        if f() {
            return Some(t.elapsed());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    None
}

fn state(b: &Board, name: &str) -> (&'static str, bool) {
    let v = b.views(Instant::now()).into_iter().find(|v| v.name == name).unwrap();
    (v.state, v.energised)
}

/// A Modbus device: 32 bits (coils and discrete inputs) and 32 registers.
#[derive(Default)]
struct Device {
    bits: Mutex<[bool; 32]>,
    regs: Mutex<[u16; 32]>,
}

impl Device {
    /// The reply PDU to a request PDU.
    fn answer(&self, pdu: &[u8]) -> Vec<u8> {
        let f = pdu[0];
        let addr = u16::from_be_bytes([pdu[1], pdu[2]]) as usize;
        let qty = u16::from_be_bytes([pdu[3], pdu[4]]) as usize;
        if !(1..=4).contains(&f) {
            return vec![f | 0x80, 1];
        }
        if addr + qty > 32 {
            return vec![f | 0x80, 2];
        }
        if f <= 2 {
            let bits = self.bits.lock().unwrap();
            let mut byte = 0u8;
            for i in 0..qty.min(8) {
                byte |= u8::from(bits[addr + i]) << i;
            }
            vec![f, 1, byte]
        } else {
            let regs = self.regs.lock().unwrap();
            let mut v = vec![f, (2 * qty) as u8];
            for i in 0..qty {
                v.extend(regs[addr + i].to_be_bytes());
            }
            v
        }
    }
}

/// A Modbus TCP server on `port` (0: any) until `stop`; returns the port.
fn tcp_server(dev: Arc<Device>, port: u16, stop: Arc<AtomicBool>) -> u16 {
    // the old server on this port may still be shutting down
    let l = (0..200)
        .find_map(|_| {
            TcpListener::bind(("127.0.0.1", port)).ok().or_else(|| {
                std::thread::sleep(Duration::from_millis(10));
                None
            })
        })
        .expect("bind");
    l.set_nonblocking(true).unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let mut conns: Vec<TcpStream> = vec![];
        while !stop.load(Ordering::Relaxed) {
            if let Ok((s, _)) = l.accept() {
                s.set_nonblocking(false).unwrap();
                s.set_read_timeout(Some(Duration::from_millis(20))).unwrap();
                conns.push(s);
            }
            conns.retain_mut(|s| {
                let mut head = [0u8; 7];
                match s.read_exact(&mut head) {
                    Ok(()) => {
                        let len = u16::from_be_bytes([head[4], head[5]]) as usize;
                        let mut pdu = vec![0u8; len - 1];
                        if s.read_exact(&mut pdu).is_err() {
                            return false;
                        }
                        let r = dev.answer(&pdu);
                        let mut out = head[..4].to_vec();
                        out.extend(((r.len() + 1) as u16).to_be_bytes());
                        out.push(head[6]);
                        out.extend(r);
                        s.write_all(&out).is_ok()
                    }
                    Err(e) => matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut),
                }
            });
            std::thread::sleep(Duration::from_millis(1));
        }
        // dropping the listener and every connection: the device is gone
    });
    port
}

#[test]
fn modbus_tcp_toggles_within_a_frame_and_fails_safe() {
    let dev = Arc::new(Device::default());
    let stop = Arc::new(AtomicBool::new(false));
    let port = tcp_server(dev.clone(), 0, stop.clone());
    let s = spec(&format!(
        r#"{{"name":"pipe-handling","source":"modbus-tcp","host":"127.0.0.1:{port}","table":"discrete","address":3,"poll_ms":50,"timeout_s":0.6}}"#
    ));
    let board = Arc::new(Board::default());
    let r = readers::start(&[s], board.clone(), "bench");
    // starts energised (never read), then reads off
    until(Duration::from_secs(2), || state(&board, "pipe-handling") == ("off", false)).expect("first reading");
    let mut worst = Duration::ZERO;
    for round in 0..5 {
        dev.bits.lock().unwrap()[3] = true;
        let on = until(Duration::from_secs(1), || state(&board, "pipe-handling") == ("on", true)).expect("on");
        dev.bits.lock().unwrap()[3] = false;
        let off = until(Duration::from_secs(1), || state(&board, "pipe-handling") == ("off", false)).expect("off");
        worst = worst.max(on).max(off);
        eprintln!("round {round}: on after {on:?}, off after {off:?}");
    }
    assert!(worst < FRAME, "toggle seen after {worst:?}, more than one frame period at 5 fps");
    // the device goes away: once the last reading is older than 0.6 s the signal is energised
    stop.store(true, Ordering::Relaxed);
    let t = until(Duration::from_secs(3), || state(&board, "pipe-handling") == ("stale", true)).expect("fail-safe");
    eprintln!("stale (energised) {t:?} after the device stopped");
    assert!(board.views(Instant::now())[0].last_error.is_some());
    // it comes back on the same port: readings resume
    let stop2 = Arc::new(AtomicBool::new(false));
    tcp_server(dev.clone(), port, stop2.clone());
    until(Duration::from_secs(8), || state(&board, "pipe-handling") == ("off", false)).expect("reconnect");
    r.stop();
    stop2.store(true, Ordering::Relaxed);
}

#[test]
fn modbus_registers_thresholds_and_exceptions() {
    let dev = Arc::new(Device::default());
    let stop = Arc::new(AtomicBool::new(false));
    let port = tcp_server(dev.clone(), 0, stop.clone());
    let load = spec(&format!(
        r#"{{"name":"hook-load","source":"modbus-tcp","host":"127.0.0.1:{port}","table":"holding","address":10,"on":">= 500","poll_ms":50,"timeout_s":0.5}}"#
    ));
    // address 40 is past the device's 32 registers: an exception, so the signal never reads and stays energised
    let bad = spec(&format!(
        r#"{{"name":"no-such","source":"modbus-tcp","host":"127.0.0.1:{port}","table":"input","address":40,"poll_ms":50,"timeout_s":0.5}}"#
    ));
    let board = Arc::new(Board::default());
    let r = readers::start(&[load, bad], board.clone(), "bench");
    dev.regs.lock().unwrap()[10] = 120;
    until(Duration::from_secs(2), || state(&board, "hook-load") == ("off", false)).expect("below threshold");
    dev.regs.lock().unwrap()[10] = 800;
    until(Duration::from_secs(1), || state(&board, "hook-load") == ("on", true)).expect("above threshold");
    std::thread::sleep(Duration::from_millis(300));
    let v = board.views(Instant::now()).into_iter().find(|v| v.name == "no-such").unwrap();
    assert_eq!((v.state, v.energised), ("never read", true));
    assert!(v.last_error.as_deref().unwrap_or("").contains("illegal data address"), "{v:?}");
    assert_eq!(board.energised(Instant::now()), vec!["hook-load".to_string(), "no-such".to_string()]);
    r.stop();
    stop.store(true, Ordering::Relaxed);
}

/// A Modbus RTU slave (unit 7) on the master side of a pseudo-terminal; returns the slave device path.
#[cfg(unix)]
fn rtu_slave(dev: Arc<Device>, stop: Arc<AtomicBool>, served: Arc<AtomicU16>) -> String {
    use std::os::unix::io::FromRawFd;
    // SAFETY: posix_openpt/grantpt/unlockpt/ptsname on a fresh descriptor, which the File then owns
    let (master, path) = unsafe {
        let fd = libc::posix_openpt(libc::O_RDWR | libc::O_NOCTTY);
        assert!(fd >= 0, "posix_openpt");
        assert_eq!(libc::grantpt(fd), 0);
        assert_eq!(libc::unlockpt(fd), 0);
        let name = std::ffi::CStr::from_ptr(libc::ptsname(fd)).to_string_lossy().into_owned();
        let mut t: libc::termios = std::mem::zeroed();
        libc::tcgetattr(fd, &mut t);
        libc::cfmakeraw(&mut t);
        t.c_cc[libc::VMIN] = 0;
        t.c_cc[libc::VTIME] = 1;
        libc::tcsetattr(fd, libc::TCSANOW, &t);
        (std::fs::File::from_raw_fd(fd), name)
    };
    std::thread::spawn(move || {
        let mut m = master;
        let mut buf = Vec::new();
        let mut chunk = [0u8; 64];
        while !stop.load(Ordering::Relaxed) {
            match m.read(&mut chunk) {
                Ok(n) if n > 0 => buf.extend_from_slice(&chunk[..n]),
                _ => {
                    std::thread::sleep(Duration::from_millis(2));
                }
            }
            // a read request is 8 bytes: unit, PDU (5), CRC (2)
            while buf.len() >= 8 {
                let frame: Vec<u8> = buf.drain(..8).collect();
                let crc = vg360_signals::modbus::crc16(&frame[..6]).to_le_bytes();
                if crc != [frame[6], frame[7]] || frame[0] != 7 {
                    continue; // not for us, or garbled: a slave stays silent
                }
                let reply = vg360_signals::modbus::rtu_frame(7, &dev.answer(&frame[1..6]));
                let _ = m.write_all(&reply);
                served.fetch_add(1, Ordering::Relaxed);
            }
        }
    });
    path
}

#[cfg(unix)]
#[test]
fn modbus_rtu_over_a_serial_line() {
    let dev = Arc::new(Device::default());
    let stop = Arc::new(AtomicBool::new(false));
    let served = Arc::new(AtomicU16::new(0));
    let path = rtu_slave(dev.clone(), stop.clone(), served.clone());
    let di = spec(&format!(
        r#"{{"name":"drawworks","source":"modbus-rtu","device":"{path}","baud":19200,"parity":"even","unit":7,"table":"discrete","address":0,"poll_ms":30,"timeout_s":0.6}}"#
    ));
    let reg = spec(&format!(
        r#"{{"name":"rpm","source":"modbus-rtu","device":"{path}","baud":19200,"parity":"even","unit":7,"table":"input","address":2,"on":"> 0","poll_ms":30,"timeout_s":0.6}}"#
    ));
    vg360_signals::check_all(&[di.clone(), reg.clone()]).unwrap();
    let board = Arc::new(Board::default());
    let r = readers::start(&[di, reg], board.clone(), "bench");
    until(Duration::from_secs(3), || state(&board, "drawworks") == ("off", false) && state(&board, "rpm") == ("off", false))
        .unwrap_or_else(|| panic!("first readings: {:?}", board.views(Instant::now())));
    dev.bits.lock().unwrap()[0] = true;
    dev.regs.lock().unwrap()[2] = 60;
    let t = until(Duration::from_secs(1), || state(&board, "drawworks") == ("on", true) && state(&board, "rpm") == ("on", true))
        .expect("on over RTU");
    eprintln!("RTU: both signals on after {t:?}");
    assert!(t < FRAME, "{t:?}");
    // the slave goes silent: the readings age past 0.6 s and both signals count as energised
    stop.store(true, Ordering::Relaxed);
    dev.bits.lock().unwrap()[0] = false;
    until(Duration::from_secs(3), || state(&board, "drawworks") == ("stale", true)).expect("fail-safe over RTU");
    assert!(served.load(Ordering::Relaxed) > 4);
    r.stop();
}

/// A broker that accepts one subscriber and publishes `messages` (topic, payload, pause before) to it, then
/// keeps the connection open until `stop`.
fn mqtt_broker(messages: Vec<(&'static str, &'static str, u64)>, stop: Arc<AtomicBool>) -> u16 {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut s, _) = l.accept().unwrap();
        s.set_read_timeout(Some(Duration::from_millis(50))).unwrap();
        let (kind, _) = vg360_signals::mqtt::read_packet(&mut s).unwrap().unwrap();
        assert_eq!(kind, 0x10, "CONNECT first");
        s.write_all(&[0x20, 2, 0, 0]).unwrap(); // CONNACK accepted
        let sub = loop {
            if let Some(p) = vg360_signals::mqtt::read_packet(&mut s).unwrap() {
                break p;
            }
        };
        assert_eq!(sub.0, 0x82, "SUBSCRIBE");
        s.write_all(&[0x90, 3, sub.1[0], sub.1[1], 0]).unwrap(); // SUBACK QoS 0
        for (topic, payload, pause) in messages {
            std::thread::sleep(Duration::from_millis(pause));
            let mut body = vec![];
            body.extend((topic.len() as u16).to_be_bytes());
            body.extend(topic.as_bytes());
            body.extend(payload.as_bytes());
            let mut p = vec![0x30];
            vg360_signals::mqtt::put_len(&mut p, body.len());
            p.extend(body);
            s.write_all(&p).unwrap();
        }
        while !stop.load(Ordering::Relaxed) {
            let _ = vg360_signals::mqtt::read_packet(&mut s);
        }
        // the broker goes away: the connection closes
    });
    port
}

#[test]
fn mqtt_messages_and_a_silent_publisher() {
    let stop = Arc::new(AtomicBool::new(false));
    let port = mqtt_broker(
        vec![
            ("rig7/other", "ON", 50), // another topic: ignored
            ("rig7/dw/running", "OFF", 50),
            ("rig7/dw/running", "ON", 300),
            ("rig7/dw/running", "garbage", 300), // not understood: an error, the reading keeps ageing
        ],
        stop.clone(),
    );
    let s = spec(&format!(
        r#"{{"name":"drawworks","source":"mqtt","broker":"127.0.0.1:{port}","topic":"rig7/dw/running","timeout_s":0.8}}"#
    ));
    let board = Arc::new(Board::default());
    let r = readers::start(&[s], board.clone(), "bench");
    until(Duration::from_secs(2), || state(&board, "drawworks") == ("off", false)).expect("OFF");
    until(Duration::from_secs(1), || state(&board, "drawworks") == ("on", true)).expect("ON");
    until(Duration::from_secs(1), || board.views(Instant::now())[0].last_error.is_some()).expect("garbage noted");
    assert_eq!(state(&board, "drawworks"), ("on", true), "a payload not understood does not change the reading");
    // nothing more is published: after 0.8 s the reading is stale, so energised
    until(Duration::from_secs(2), || state(&board, "drawworks") == ("stale", true)).expect("silent publisher is energised");
    stop.store(true, Ordering::Relaxed);
    r.stop();
}
