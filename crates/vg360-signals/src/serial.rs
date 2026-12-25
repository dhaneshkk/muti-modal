//! Opening a serial line (Unix: termios raw mode, 8 data bits), for Modbus RTU here and NMEA 0183 in vg360-nmea.
use std::time::Duration;

/// Open `device`. `parity`: `none`, `even` or `odd`. A read returns as soon as bytes arrive, or nothing after
/// `timeout` (to a tenth of a second).
#[cfg(unix)]
pub fn open(device: &str, baud: u32, parity: &str, stop_bits: u8, timeout: Duration) -> Result<std::fs::File, String> {
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::io::AsRawFd;
    let port = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY)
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
            _ => {}
        }
        if stop_bits == 2 {
            t.c_cflag |= libc::CSTOPB;
        }
        // read returns after bytes arrive or after the timeout (VTIME tenths of a second)
        t.c_cc[libc::VMIN] = 0;
        t.c_cc[libc::VTIME] = ((timeout.as_millis() / 100).clamp(1, 255)) as libc::cc_t;
        if libc::tcsetattr(fd, libc::TCSANOW, &t) != 0 {
            return Err(format!("{device}: {}", std::io::Error::last_os_error()));
        }
        libc::tcflush(fd, libc::TCIOFLUSH);
    }
    Ok(port)
}

#[cfg(not(unix))]
pub fn open(device: &str, _baud: u32, _parity: &str, _stop_bits: u8, _timeout: Duration) -> Result<std::fs::File, String> {
    Err(format!("{device}: a Unix serial port is needed; use a TCP or UDP gateway"))
}
