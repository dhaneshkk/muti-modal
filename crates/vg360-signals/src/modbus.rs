//! Read-only Modbus: TCP (MBAP framing) and RTU (CRC-16 framing over a serial line). Function codes 1–4,
//! one value per read. Nothing here ever writes a coil or a register.
use crate::config::Table;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

/// The read request PDU: function, address, quantity 1.
pub fn request_pdu(table: Table, address: u16) -> [u8; 5] {
    let a = address.to_be_bytes();
    [table.function(), a[0], a[1], 0, 1]
}

/// The value in a response PDU (function code first). Modbus exceptions and short replies are errors.
pub fn parse_pdu(table: Table, pdu: &[u8]) -> Result<u16, String> {
    let f = *pdu.first().ok_or("empty reply")?;
    if f == table.function() | 0x80 {
        let code = pdu.get(1).copied().unwrap_or(0);
        let what = match code {
            1 => "illegal function",
            2 => "illegal data address",
            3 => "illegal data value",
            4 => "server device failure",
            6 => "server device busy",
            11 => "gateway target failed to respond",
            _ => "exception",
        };
        return Err(format!("modbus exception {code} ({what})"));
    }
    if f != table.function() {
        return Err(format!("reply to function {f}, asked {}", table.function()));
    }
    let n = *pdu.get(1).ok_or("short reply")? as usize;
    let data = pdu.get(2..2 + n).ok_or("short reply")?;
    if table.is_bit() {
        Ok(u16::from(data.first().ok_or("no data")? & 1))
    } else {
        let d = data.get(..2).ok_or("short register")?;
        Ok(u16::from_be_bytes([d[0], d[1]]))
    }
}

/// Modbus CRC-16 (polynomial 0xA001, initial 0xFFFF), sent low byte first.
pub fn crc16(b: &[u8]) -> u16 {
    let mut c: u16 = 0xFFFF;
    for &x in b {
        c ^= u16::from(x);
        for _ in 0..8 {
            c = if c & 1 == 1 { (c >> 1) ^ 0xA001 } else { c >> 1 };
        }
    }
    c
}

/// An RTU frame: unit, PDU, CRC (low, high).
pub fn rtu_frame(unit: u8, pdu: &[u8]) -> Vec<u8> {
    let mut f = Vec::with_capacity(pdu.len() + 3);
    f.push(unit);
    f.extend_from_slice(pdu);
    let c = crc16(&f);
    f.extend(c.to_le_bytes());
    f
}

/// A TCP client for one server; reconnects on the next read after an error.
pub struct TcpClient {
    addr: String,
    unit: u8,
    timeout: Duration,
    stream: Option<TcpStream>,
    tid: u16,
}

impl TcpClient {
    pub fn new(host: &str, unit: u8, timeout: Duration) -> TcpClient {
        let addr = if host.contains(':') { host.to_string() } else { format!("{host}:502") };
        TcpClient { addr, unit, timeout, stream: None, tid: 0 }
    }

    fn connect(&mut self) -> Result<&mut TcpStream, String> {
        if self.stream.is_none() {
            let sa = self
                .addr
                .to_socket_addrs()
                .map_err(|e| format!("{}: {e}", self.addr))?
                .next()
                .ok_or_else(|| format!("{}: no address", self.addr))?;
            let s = TcpStream::connect_timeout(&sa, self.timeout).map_err(|e| format!("{}: {e}", self.addr))?;
            s.set_read_timeout(Some(self.timeout)).map_err(|e| e.to_string())?;
            s.set_write_timeout(Some(self.timeout)).map_err(|e| e.to_string())?;
            s.set_nodelay(true).ok();
            self.stream = Some(s);
        }
        Ok(self.stream.as_mut().expect("connected above"))
    }

    /// Read one value; on any error the connection is dropped and the next read reconnects.
    pub fn read(&mut self, table: Table, address: u16) -> Result<u16, String> {
        let r = self.read_once(table, address);
        if r.is_err() {
            self.stream = None;
        }
        r
    }

    fn read_once(&mut self, table: Table, address: u16) -> Result<u16, String> {
        self.tid = self.tid.wrapping_add(1);
        let tid = self.tid;
        let unit = self.unit;
        let pdu = request_pdu(table, address);
        let mut req = Vec::with_capacity(12);
        req.extend(tid.to_be_bytes());
        req.extend(0u16.to_be_bytes()); // protocol id
        req.extend(((pdu.len() + 1) as u16).to_be_bytes());
        req.push(unit);
        req.extend(pdu);
        let s = self.connect()?;
        s.write_all(&req).map_err(|e| format!("write: {e}"))?;
        let mut head = [0u8; 7];
        s.read_exact(&mut head).map_err(|e| format!("read: {e}"))?;
        let len = u16::from_be_bytes([head[4], head[5]]) as usize;
        if !(2..=253).contains(&len) {
            return Err(format!("bad MBAP length {len}"));
        }
        let mut body = vec![0u8; len - 1];
        s.read_exact(&mut body).map_err(|e| format!("read: {e}"))?;
        if u16::from_be_bytes([head[0], head[1]]) != tid {
            return Err("reply to another transaction".into());
        }
        if head[6] != unit {
            return Err(format!("reply from unit {}, asked {unit}", head[6]));
        }
        parse_pdu(table, &body)
    }
}

/// The reply length an RTU read of one value gives (unit, function, count, data, CRC), or 5 for an exception.
fn rtu_reply_len(table: Table) -> usize {
    if table.is_bit() {
        6
    } else {
        7
    }
}

/// Parse an RTU reply frame: CRC, unit, then the PDU.
pub fn parse_rtu(unit: u8, table: Table, frame: &[u8]) -> Result<u16, String> {
    if frame.len() < 5 {
        return Err("short RTU reply".into());
    }
    let (body, crc) = frame.split_at(frame.len() - 2);
    if crc16(body).to_le_bytes() != [crc[0], crc[1]] {
        return Err("RTU reply CRC mismatch".into());
    }
    if body[0] != unit {
        return Err(format!("RTU reply from unit {}, asked {unit}", body[0]));
    }
    parse_pdu(table, &body[1..])
}

/// A Modbus RTU master on a serial line (Unix: termios raw mode, 8 data bits).
pub struct RtuClient {
    port: std::fs::File,
    gap: Duration,
}

impl RtuClient {
    #[cfg(unix)]
    pub fn open(device: &str, baud: u32, parity: &str, timeout: Duration) -> Result<RtuClient, String> {
        use std::os::unix::io::AsRawFd;
        let port = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags_noctty()
            .open(device)
            .map_err(|e| format!("{device}: {e}"))?;
        let fd = port.as_raw_fd();
        let speed = match baud {
            1200 => libc::B1200,
            2400 => libc::B2400,
            4800 => libc::B4800,
            9600 => libc::B9600,
            19200 => libc::B19200,
            38400 => libc::B38400,
            57600 => libc::B57600,
            115200 => libc::B115200,
            b => return Err(format!("{device}: baud {b} not supported (1200 to 115200)")),
        };
        // SAFETY: fd is an open file descriptor owned by `port`; termios is plain data initialised by tcgetattr
        unsafe {
            let mut t: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(fd, &mut t) != 0 {
                return Err(format!("{device}: not a serial port ({})", std::io::Error::last_os_error()));
            }
            libc::cfmakeraw(&mut t);
            libc::cfsetispeed(&mut t, speed);
            libc::cfsetospeed(&mut t, speed);
            t.c_cflag |= libc::CLOCAL | libc::CREAD;
            t.c_cflag &= !(libc::PARENB | libc::PARODD | libc::CSTOPB | libc::CSIZE);
            t.c_cflag |= libc::CS8;
            match parity {
                "even" => t.c_cflag |= libc::PARENB,
                "odd" => t.c_cflag |= libc::PARENB | libc::PARODD,
                _ => t.c_cflag |= libc::CSTOPB, // no parity: two stop bits (Modbus over serial line, 2.5.1)
            }
            // read returns after the reply bytes arrive or after the timeout (VTIME tenths of a second)
            t.c_cc[libc::VMIN] = 0;
            t.c_cc[libc::VTIME] = ((timeout.as_millis() / 100).clamp(1, 255)) as libc::cc_t;
            if libc::tcsetattr(fd, libc::TCSANOW, &t) != 0 {
                return Err(format!("{device}: {}", std::io::Error::last_os_error()));
            }
            libc::tcflush(fd, libc::TCIOFLUSH);
        }
        // 3.5 character times between frames (at least 1.75 ms above 19200 baud)
        let char_us = 11_000_000 / u64::from(baud);
        let gap = Duration::from_micros((char_us * 35 / 10).max(1750));
        Ok(RtuClient { port, gap })
    }

    #[cfg(not(unix))]
    pub fn open(device: &str, _baud: u32, _parity: &str, _timeout: Duration) -> Result<RtuClient, String> {
        Err(format!("{device}: Modbus RTU needs a Unix serial port; use Modbus TCP through a gateway"))
    }

    /// Read one value from `unit` on this line.
    pub fn read(&mut self, unit: u8, table: Table, address: u16) -> Result<u16, String> {
        std::thread::sleep(self.gap);
        let frame = rtu_frame(unit, &request_pdu(table, address));
        self.port.write_all(&frame).map_err(|e| format!("write: {e}"))?;
        let want = rtu_reply_len(table);
        let mut buf = Vec::with_capacity(want);
        let mut chunk = [0u8; 16];
        while buf.len() < want {
            let n = self.port.read(&mut chunk).map_err(|e| format!("read: {e}"))?;
            if n == 0 {
                break; // VTIME expired
            }
            buf.extend_from_slice(&chunk[..n]);
            // an exception reply is 5 bytes
            if buf.len() >= 5 && buf.get(1).is_some_and(|f| f & 0x80 != 0) {
                break;
            }
        }
        if buf.is_empty() {
            return Err(format!("no reply from unit {unit}"));
        }
        parse_rtu(unit, table, &buf)
    }
}

/// `OpenOptions::custom_flags(O_NOCTTY)` on Unix (no-op elsewhere).
trait NoCtty {
    fn custom_flags_noctty(&mut self) -> &mut Self;
}
impl NoCtty for std::fs::OpenOptions {
    #[cfg(unix)]
    fn custom_flags_noctty(&mut self) -> &mut Self {
        use std::os::unix::fs::OpenOptionsExt;
        self.custom_flags(libc::O_NOCTTY)
    }
    #[cfg(not(unix))]
    fn custom_flags_noctty(&mut self) -> &mut Self {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crc_matches_the_modbus_specification() {
        // Modbus over serial line V1.02, 6.2.2: 11 03 00 6B 00 03 -> CRC 76 87
        assert_eq!(rtu_frame(0x11, &[0x03, 0x00, 0x6B, 0x00, 0x03]), vec![0x11, 0x03, 0x00, 0x6B, 0x00, 0x03, 0x76, 0x87]);
        assert_eq!(crc16(&[1, 3, 0, 0, 0, 10]).to_le_bytes(), [0xC5, 0xCD]);
    }

    #[test]
    fn pdus() {
        assert_eq!(request_pdu(Table::Discrete, 0x0102), [2, 1, 2, 0, 1]);
        assert_eq!(parse_pdu(Table::Discrete, &[2, 1, 1]), Ok(1));
        assert_eq!(parse_pdu(Table::Coil, &[1, 1, 0]), Ok(0));
        assert_eq!(parse_pdu(Table::Holding, &[3, 2, 0x01, 0xF4]), Ok(500));
        assert!(parse_pdu(Table::Holding, &[0x83, 2]).unwrap_err().contains("illegal data address"));
        assert!(parse_pdu(Table::Holding, &[4, 2, 0, 1]).is_err());
        assert!(parse_pdu(Table::Holding, &[3, 2, 0]).is_err());
    }

    #[test]
    fn rtu_replies() {
        let ok = rtu_frame(7, &[3, 2, 0x03, 0x20]);
        assert_eq!(parse_rtu(7, Table::Holding, &ok), Ok(800));
        let mut bad = ok.clone();
        bad[3] ^= 1;
        assert!(parse_rtu(7, Table::Holding, &bad).unwrap_err().contains("CRC"));
        assert!(parse_rtu(8, Table::Holding, &ok).unwrap_err().contains("unit"));
        let exc = rtu_frame(7, &[0x82, 2]);
        assert!(parse_rtu(7, Table::Discrete, &exc).unwrap_err().contains("exception 2"));
    }
}
