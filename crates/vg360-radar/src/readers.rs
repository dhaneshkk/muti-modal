//! One thread per radar: configure the board, read its data port, reopen both after an error.
use crate::config::{Config, Radar};
use crate::serial;
use std::io::Read;
use std::sync::mpsc;
use std::time::Duration;

/// Radar index, time received, raw bytes of the data port.
pub type Bytes = (usize, f64, Vec<u8>);

fn read(i: usize, r: &Radar, clock: &impl Fn() -> f64, tx: &mpsc::Sender<Bytes>) -> Result<(), String> {
    // the data port first: a board starts sending as soon as it is configured
    let mut port = serial::open(&r.data_port, serial::DATA_BAUD)?;
    if !r.cfg_file.is_empty() {
        let text = std::fs::read_to_string(&r.cfg_file).map_err(|e| format!("{}: {e}", r.cfg_file))?;
        let mut cmd = serial::open(&r.command_port, serial::COMMAND_BAUD)?;
        serial::send_config(&mut cmd, &text)?;
    }
    eprintln!("radar {}: reading {}", r.name, r.data_port);
    let mut b = vec![0u8; 16_384];
    loop {
        match port.read(&mut b) {
            Ok(0) => {
                // an unplugged USB serial port may read as silence for ever
                if !std::path::Path::new(&r.data_port).exists() {
                    return Err(format!("{}: gone", r.data_port));
                }
            }
            Ok(n) => {
                if tx.send((i, clock(), b[..n].to_vec())).is_err() {
                    return Ok(());
                }
            }
            Err(e) => return Err(format!("{}: {e}", r.data_port)),
        }
    }
}

/// Read every radar for as long as the receiver lives. A radar that cannot be read is retried every 2 s; until
/// then the tracker reports it as down.
pub fn start(cfg: &Config, clock: impl Fn() -> f64 + Clone + Send + 'static) -> mpsc::Receiver<Bytes> {
    let (tx, rx) = mpsc::channel();
    for (i, r) in cfg.radars.iter().cloned().enumerate() {
        let (tx, clock) = (tx.clone(), clock.clone());
        std::thread::spawn(move || {
            let mut said = String::new();
            while let Err(e) = read(i, &r, &clock, &tx) {
                if e != said {
                    eprintln!("radar {}: {e}; retrying", r.name);
                    said = e;
                }
                std::thread::sleep(Duration::from_secs(2));
            }
        });
    }
    rx
}
