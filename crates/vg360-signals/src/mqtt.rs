//! A minimal MQTT 3.1.1 subscriber: CONNECT (clean session), SUBSCRIBE to one topic at QoS 0, then PUBLISH
//! packets until the connection drops; PINGREQ keeps it alive. Retained messages give the state at connect.
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::{Duration, Instant};

fn put_str(v: &mut Vec<u8>, s: &str) {
    v.extend((s.len() as u16).to_be_bytes());
    v.extend(s.as_bytes());
}

/// MQTT remaining-length encoding.
pub fn put_len(v: &mut Vec<u8>, mut n: usize) {
    loop {
        let mut b = (n % 128) as u8;
        n /= 128;
        if n > 0 {
            b |= 0x80;
        }
        v.push(b);
        if n == 0 {
            break;
        }
    }
}

fn packet(kind: u8, body: &[u8]) -> Vec<u8> {
    let mut p = vec![kind];
    put_len(&mut p, body.len());
    p.extend_from_slice(body);
    p
}

pub fn connect_packet(client_id: &str, keepalive_s: u16, user: Option<&str>, password: Option<&str>) -> Vec<u8> {
    let mut b = Vec::new();
    put_str(&mut b, "MQTT");
    b.push(4); // 3.1.1
    let mut flags = 0x02; // clean session
    if user.is_some() {
        flags |= 0x80;
    }
    if password.is_some() {
        flags |= 0x40;
    }
    b.push(flags);
    b.extend(keepalive_s.to_be_bytes());
    put_str(&mut b, client_id);
    if let Some(u) = user {
        put_str(&mut b, u);
    }
    if let Some(p) = password {
        put_str(&mut b, p);
    }
    packet(0x10, &b)
}

pub fn subscribe_packet(packet_id: u16, topic: &str) -> Vec<u8> {
    let mut b = Vec::new();
    b.extend(packet_id.to_be_bytes());
    put_str(&mut b, topic);
    b.push(0); // QoS 0
    packet(0x82, &b)
}

/// Read one packet: (first byte, body). `Ok(None)`: the read timed out with nothing pending.
pub fn read_packet(s: &mut impl Read) -> std::io::Result<Option<(u8, Vec<u8>)>> {
    let mut first = [0u8; 1];
    match s.read(&mut first) {
        Ok(0) => return Err(std::io::Error::new(std::io::ErrorKind::UnexpectedEof, "broker closed the connection")),
        Ok(_) => {}
        Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => return Ok(None),
        Err(e) => return Err(e),
    }
    let mut len = 0usize;
    let mut mul = 1usize;
    for _ in 0..4 {
        let mut b = [0u8; 1];
        s.read_exact(&mut b)?;
        len += usize::from(b[0] & 0x7F) * mul;
        mul *= 128;
        if b[0] & 0x80 == 0 {
            let mut body = vec![0u8; len];
            s.read_exact(&mut body)?;
            return Ok(Some((first[0], body)));
        }
    }
    Err(std::io::Error::new(std::io::ErrorKind::InvalidData, "bad remaining length"))
}

/// A PUBLISH packet's (topic, payload).
pub fn parse_publish(first: u8, body: &[u8]) -> Option<(String, Vec<u8>)> {
    if first >> 4 != 3 {
        return None;
    }
    let tl = u16::from_be_bytes([*body.first()?, *body.get(1)?]) as usize;
    let topic = std::str::from_utf8(body.get(2..2 + tl)?).ok()?.to_string();
    let qos = (first >> 1) & 3;
    let start = 2 + tl + if qos > 0 { 2 } else { 0 };
    Some((topic, body.get(start..)?.to_vec()))
}

/// Subscribe to `topic` on `broker` and call `on_message` for every message on it, until the connection fails
/// (returns the error) or `on_message` returns false.
pub fn subscribe(
    broker: &str,
    topic: &str,
    client_id: &str,
    user: Option<&str>,
    password: Option<&str>,
    timeout: Duration,
    mut on_message: impl FnMut(&[u8]) -> bool,
) -> String {
    let addr = if broker.contains(':') { broker.to_string() } else { format!("{broker}:1883") };
    let mut run = || -> Result<(), String> {
        let sa = addr.to_socket_addrs().map_err(|e| format!("{addr}: {e}"))?.next().ok_or(format!("{addr}: no address"))?;
        let mut s = TcpStream::connect_timeout(&sa, timeout).map_err(|e| format!("{addr}: {e}"))?;
        s.set_write_timeout(Some(timeout)).ok();
        s.set_read_timeout(Some(timeout)).ok();
        let keepalive = 30u16;
        s.write_all(&connect_packet(client_id, keepalive, user, password)).map_err(|e| e.to_string())?;
        match read_packet(&mut s).map_err(|e| e.to_string())? {
            Some((0x20, b)) if b.get(1) == Some(&0) => {}
            Some((0x20, b)) => return Err(format!("broker refused the connection (code {})", b.get(1).copied().unwrap_or(255))),
            other => return Err(format!("no CONNACK ({other:?})")),
        }
        s.write_all(&subscribe_packet(1, topic)).map_err(|e| e.to_string())?;
        // short reads so the keep-alive ping goes out on time
        s.set_read_timeout(Some(Duration::from_millis(500))).ok();
        let mut last_tx = Instant::now();
        loop {
            if last_tx.elapsed() > Duration::from_secs(u64::from(keepalive) / 2) {
                s.write_all(&[0xC0, 0]).map_err(|e| e.to_string())?;
                last_tx = Instant::now();
            }
            match read_packet(&mut s).map_err(|e| e.to_string())? {
                None => {}
                Some((0x90, b)) => {
                    if b.get(2) == Some(&0x80) {
                        return Err(format!("broker refused the subscription to {topic}"));
                    }
                }
                Some((0xD0, _)) => {} // PINGRESP
                Some((first, b)) => {
                    if let Some((t, payload)) = parse_publish(first, &b) {
                        if t == topic && !on_message(&payload) {
                            return Ok(());
                        }
                    }
                }
            }
        }
    };
    match run() {
        Ok(()) => "stopped".into(),
        Err(e) => e,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets() {
        // the classic CONNECT of the 3.1.1 spec, client "a", keep-alive 30, clean session
        assert_eq!(connect_packet("a", 30, None, None), vec![0x10, 13, 0, 4, b'M', b'Q', b'T', b'T', 4, 0x02, 0, 30, 0, 1, b'a']);
        assert_eq!(subscribe_packet(1, "a/b"), vec![0x82, 8, 0, 1, 0, 3, b'a', b'/', b'b', 0]);
        let mut v = vec![];
        put_len(&mut v, 321);
        assert_eq!(v, vec![0xC1, 0x02]);
        let mut cur = std::io::Cursor::new(vec![0x30, 7, 0, 3, b'a', b'/', b'b', b'O', b'N']);
        let (f, b) = read_packet(&mut cur).unwrap().unwrap();
        assert_eq!(parse_publish(f, &b), Some(("a/b".to_string(), b"ON".to_vec())));
        // QoS 1 carries a packet id after the topic
        assert_eq!(parse_publish(0x32, &[0, 1, b'x', 0, 9, b'1']), Some(("x".to_string(), b"1".to_vec())));
    }
}
