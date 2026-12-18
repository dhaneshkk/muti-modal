//! One reader thread per signal, writing into the [`Board`]. Readers retry forever with a back-off; while
//! they fail, the signal's last good reading ages and, past `timeout_s`, the signal counts as energised.
use crate::board::{Board, Reading};
use crate::config::{SignalSpec, Source};
use crate::modbus::{RtuClient, TcpClient};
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

/// Register every signal on the board and start its reader. Specs must have passed `check()`.
pub fn start(specs: &[SignalSpec], board: Arc<Board>, client_id: &str) -> Readers {
    let stop = Arc::new(AtomicBool::new(false));
    // serial lines are shared: one thread per device polls all its signals in turn
    let mut rtu: std::collections::BTreeMap<String, Vec<SignalSpec>> = Default::default();
    for s in specs {
        board.add(&s.name, &s.describe(), Duration::from_secs_f64(s.timeout_s));
        match s.source {
            Source::ModbusTcp => spawn_tcp(s.clone(), board.clone(), stop.clone()),
            Source::ModbusRtu => rtu.entry(s.device.clone().unwrap_or_default()).or_default().push(s.clone()),
            Source::Mqtt => spawn_mqtt(s.clone(), board.clone(), stop.clone(), format!("{client_id}-{}", s.name)),
        }
    }
    for (_, group) in rtu {
        spawn_rtu(group, board.clone(), stop.clone());
    }
    Readers { stop }
}

fn backoff(fails: u32) -> Duration {
    Duration::from_millis((200u64 << fails.min(5)).min(5_000))
}

fn spawn_tcp(s: SignalSpec, board: Arc<Board>, stop: Arc<AtomicBool>) {
    let _ = std::thread::Builder::new().name(format!("signal {}", s.name)).spawn(move || {
        let io_timeout = Duration::from_millis(s.poll_ms.clamp(200, 1_000));
        let mut c = TcpClient::new(s.host.as_deref().unwrap_or(""), s.unit, io_timeout);
        let mut fails = 0;
        while !stop.load(Ordering::Relaxed) {
            let t = Instant::now();
            match c.read(s.table, s.address) {
                Ok(v) => {
                    fails = 0;
                    board.put(&s.name, Reading::Value { on: s.reading(f64::from(v)), raw: v.to_string() }, Instant::now());
                }
                Err(e) => {
                    fails += 1;
                    board.put(&s.name, Reading::Error(e), Instant::now());
                    std::thread::sleep(backoff(fails));
                    continue;
                }
            }
            std::thread::sleep(Duration::from_millis(s.poll_ms).saturating_sub(t.elapsed()));
        }
    });
}

fn spawn_rtu(group: Vec<SignalSpec>, board: Arc<Board>, stop: Arc<AtomicBool>) {
    let first = group[0].clone();
    let poll = group.iter().map(|s| s.poll_ms).min().unwrap_or(100);
    let _ = std::thread::Builder::new().name(format!("signals {}", first.device.as_deref().unwrap_or(""))).spawn(move || {
        let dev = first.device.clone().unwrap_or_default();
        let mut port: Option<RtuClient> = None;
        let mut fails = 0;
        while !stop.load(Ordering::Relaxed) {
            let t = Instant::now();
            let mut ok = true;
            if port.is_none() {
                match RtuClient::open(&dev, first.baud, &first.parity, Duration::from_millis(300)) {
                    Ok(c) => port = Some(c),
                    Err(e) => {
                        for s in &group {
                            board.put(&s.name, Reading::Error(e.clone()), Instant::now());
                        }
                        fails += 1;
                        std::thread::sleep(backoff(fails));
                        continue;
                    }
                }
            }
            let c = port.as_mut().expect("opened above");
            for s in &group {
                match c.read(s.unit, s.table, s.address) {
                    Ok(v) => {
                        board.put(&s.name, Reading::Value { on: s.reading(f64::from(v)), raw: v.to_string() }, Instant::now())
                    }
                    Err(e) => {
                        ok = false;
                        board.put(&s.name, Reading::Error(e), Instant::now());
                    }
                }
            }
            if ok {
                fails = 0;
                std::thread::sleep(Duration::from_millis(poll).saturating_sub(t.elapsed()));
            } else {
                // reopen the line after a failed round (an unplugged adapter comes back under the same name)
                port = None;
                fails += 1;
                std::thread::sleep(backoff(fails));
            }
        }
    });
}

fn spawn_mqtt(s: SignalSpec, board: Arc<Board>, stop: Arc<AtomicBool>, client_id: String) {
    let _ = std::thread::Builder::new().name(format!("signal {}", s.name)).spawn(move || {
        let password = s.password_env.as_ref().and_then(|v| std::env::var(v).ok());
        let mut fails = 0;
        while !stop.load(Ordering::Relaxed) {
            let started = Instant::now();
            let err = crate::mqtt::subscribe(
                s.broker.as_deref().unwrap_or(""),
                s.topic.as_deref().unwrap_or(""),
                &client_id,
                s.user.as_deref(),
                password.as_deref(),
                Duration::from_secs(3),
                |payload| {
                    match s.payload_reading(payload) {
                        Some(on) => board.put(
                            &s.name,
                            Reading::Value { on, raw: String::from_utf8_lossy(payload).chars().take(64).collect() },
                            Instant::now(),
                        ),
                        None => board.put(
                            &s.name,
                            Reading::Error(format!("payload not understood: {}", String::from_utf8_lossy(payload))),
                            Instant::now(),
                        ),
                    }
                    !stop.load(Ordering::Relaxed)
                },
            );
            board.put(&s.name, Reading::Error(err), Instant::now());
            fails = if started.elapsed() > Duration::from_secs(10) { 1 } else { fails + 1 };
            std::thread::sleep(backoff(fails));
        }
    });
}
