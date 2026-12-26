//! A recorded data port: records of `f64` seconds, `u32` length (little-endian) and the raw bytes. All radars
//! of a site are recorded against one clock.
use std::io::{ErrorKind, Read, Write};

pub fn write(w: &mut impl Write, t: f64, bytes: &[u8]) -> std::io::Result<()> {
    w.write_all(&t.to_le_bytes())?;
    w.write_all(&(bytes.len() as u32).to_le_bytes())?;
    w.write_all(bytes)
}

/// Every whole record; a record cut short at the end (recording interrupted) is dropped.
pub fn read(r: &mut impl Read) -> Result<Vec<(f64, Vec<u8>)>, String> {
    let mut out = Vec::new();
    let mut h = [0u8; 12];
    loop {
        match r.read_exact(&mut h) {
            Ok(()) => {}
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => return Ok(out),
            Err(e) => return Err(e.to_string()),
        }
        let t = f64::from_le_bytes(h[..8].try_into().expect("8 bytes"));
        let n = u32::from_le_bytes(h[8..].try_into().expect("4 bytes")) as usize;
        if !t.is_finite() || n > 1 << 20 {
            return Err(format!("not a radar capture (record {})", out.len()));
        }
        let mut b = vec![0; n];
        match r.read_exact(&mut b) {
            Ok(()) => out.push((t, b)),
            Err(e) if e.kind() == ErrorKind::UnexpectedEof => return Ok(out),
            Err(e) => return Err(e.to_string()),
        }
    }
}
