//! TI Radar Toolbox *3D People Tracking* output: a 40-byte header, then TLVs (8-byte type + payload length).
//!
//! Only the target list (type 1010, 112 bytes per target) is decoded; other TLVs are skipped by length. The
//! older Industrial Toolbox *3D People Counting* lab has a 48-byte header and is not supported: its frames are
//! counted in [`Parser::rejected`]. The bounds argument is proved in `proofs/RadarMerge.lean`.

pub const MAGIC: [u8; 8] = [2, 1, 4, 3, 6, 5, 8, 7];
pub const HEADER: usize = 40;
pub const TARGET_LIST: u32 = 1010;
pub const TARGET: usize = 112;
/// Larger than any real frame (1000 points and 20 targets stay under 16 KiB).
pub const MAX_PACKET: usize = 65_536;
const MAX_TLVS: u32 = 64;

/// One tracked person in the radar's own axes: x sideways, y out of the face, z up from the sensor, m and m/s.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    pub tid: u32,
    pub pos: [f64; 3],
    pub vel: [f64; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub number: u32,
    pub targets: Vec<Target>,
}

fn u32_at(b: &[u8], i: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(i..i.checked_add(4)?)?.try_into().ok()?))
}
fn f64_at(b: &[u8], i: usize) -> Option<f64> {
    let v = f32::from_bits(u32_at(b, i)?);
    (v.is_finite() && v.abs() < 1000.0).then_some(f64::from(v))
}

/// Decode one whole packet (from the magic word to its declared length). `None`: malformed.
pub fn decode(p: &[u8]) -> Option<Frame> {
    if p.len() < HEADER || p[..8] != MAGIC || u32_at(p, 12)? as usize != p.len() {
        return None;
    }
    let number = u32_at(p, 20)?;
    let n = u32_at(p, 32)?;
    if n > MAX_TLVS {
        return None;
    }
    let mut targets = Vec::new();
    let mut at = HEADER;
    for _ in 0..n {
        let kind = u32_at(p, at)?;
        let len = u32_at(p, at + 4)? as usize;
        let end = (at + 8).checked_add(len)?;
        let body = p.get(at + 8..end)?;
        if kind == TARGET_LIST {
            if !len.is_multiple_of(TARGET) {
                return None;
            }
            for t in body.chunks_exact(TARGET) {
                let v = |i: usize| f64_at(t, 4 + 4 * i);
                targets.push(Target { tid: u32_at(t, 0)?, pos: [v(0)?, v(1)?, v(2)?], vel: [v(3)?, v(4)?, v(5)?] });
            }
        }
        at = end;
    }
    Some(Frame { number, targets })
}

/// Reassembles frames from a serial byte stream, resynchronising on the magic word.
#[derive(Default)]
pub struct Parser {
    buf: Vec<u8>,
    /// packets that began with the magic word but did not decode
    pub rejected: u64,
}

impl Parser {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<Frame> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        let mut at = 0;
        loop {
            let rest = &self.buf[at..];
            let Some(i) = rest.windows(8).position(|w| w == MAGIC) else {
                // keep a possible partial magic word
                at += rest.len().saturating_sub(7);
                break;
            };
            at += i;
            let rest = &self.buf[at..];
            let Some(len) = u32_at(rest, 12) else { break };
            let len = len as usize;
            if !(HEADER..=MAX_PACKET).contains(&len) {
                self.rejected += 1;
                at += 8;
                continue;
            }
            if rest.len() < len {
                // a corrupt length must not swallow the good frames that follow it
                if let Some(j) = rest[8..].windows(8).position(|w| w == MAGIC) {
                    self.rejected += 1;
                    at += 8 + j;
                    continue;
                }
                break;
            }
            match decode(&rest[..len]) {
                Some(f) => {
                    out.push(f);
                    at += len;
                }
                None => {
                    self.rejected += 1;
                    at += 8;
                }
            }
        }
        self.buf.drain(..at);
        out
    }
}

/// The inverse of [`decode`], for the simulator and tests. Adds an unknown TLV, as real frames carry some.
pub fn encode(f: &Frame) -> Vec<u8> {
    let mut b = Vec::new();
    let put = |b: &mut Vec<u8>, v: u32| b.extend_from_slice(&v.to_le_bytes());
    b.extend_from_slice(&MAGIC);
    for v in [0x0306_0000, 0, 0x000A_6843, f.number, 0, 0, 2, 0] {
        put(&mut b, v);
    }
    put(&mut b, 1021);
    put(&mut b, 4);
    put(&mut b, u32::from(!f.targets.is_empty()));
    put(&mut b, TARGET_LIST);
    put(&mut b, (f.targets.len() * TARGET) as u32);
    for t in &f.targets {
        put(&mut b, t.tid);
        for v in t.pos.iter().chain(&t.vel) {
            b.extend_from_slice(&(*v as f32).to_le_bytes());
        }
        b.extend_from_slice(&[0u8; 4 * (3 + 16 + 2)]);
    }
    let pad = (32 - b.len() % 32) % 32;
    b.resize(b.len() + pad, 0);
    let n = (b.len() as u32).to_le_bytes();
    b[12..16].copy_from_slice(&n);
    b
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(n: u32, k: u32) -> Frame {
        let t = |i: u32| Target { tid: i, pos: [i as f64, 2.0, -0.5], vel: [0.25, -1.0, 0.0] };
        Frame { number: n, targets: (0..k).map(t).collect() }
    }

    #[test]
    fn round_trip_in_any_chunks_with_garbage() {
        let mut s = vec![9, 9, 2, 1, 4];
        for i in 0..5 {
            s.extend(encode(&frame(i, i)));
            s.extend([2, 1, 4, 3, 0]);
        }
        for step in [1, 7, 64, 5000] {
            let mut p = Parser::default();
            let got: Vec<Frame> = s.chunks(step).flat_map(|c| p.push(c)).collect();
            assert_eq!(got, (0..5).map(|i| frame(i, i)).collect::<Vec<_>>(), "chunk {step}");
        }
    }

    #[test]
    fn a_corrupt_length_costs_one_frame() {
        let mut a = encode(&frame(1, 2));
        a[12..16].copy_from_slice(&60_000u32.to_le_bytes());
        a.extend(encode(&frame(2, 1)));
        let mut p = Parser::default();
        assert_eq!(p.push(&a), vec![frame(2, 1)]);
        assert_eq!(p.rejected, 1);
    }

    #[test]
    fn hostile_packets_never_panic() {
        let good = encode(&frame(1, 3));
        for i in 0..good.len() {
            for v in [0u8, 1, 0x7f, 0xff] {
                let mut b = good.clone();
                b[i] = v;
                let _ = decode(&b);
                let _ = Parser::default().push(&b);
            }
            assert_eq!(decode(&good[..i]), None);
        }
        // NaN position
        let mut b = good;
        b[HEADER + 12 + 8 + 4..][..4].copy_from_slice(&f32::NAN.to_le_bytes());
        assert_eq!(decode(&b), None);
    }
}
