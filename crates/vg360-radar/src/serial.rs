//! A radar board's serial ports: raw, 8N1.
use std::fs::File;
use std::io::{Read, Write};
use std::time::{Duration, Instant};

pub const DATA_BAUD: u32 = 921_600;
pub const COMMAND_BAUD: u32 = 115_200;

/// Reads return `Ok(0)` after 100 ms of silence.
#[cfg(target_os = "linux")]
pub fn open(path: &str, baud: u32) -> Result<File, String> {
    use std::os::{fd::AsRawFd, unix::fs::OpenOptionsExt};
    let speed = match baud {
        DATA_BAUD => libc::B921600,
        COMMAND_BAUD => libc::B115200,
        _ => return Err(format!("{path}: baud {baud}")),
    };
    let f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOCTTY)
        .open(path)
        .map_err(|e| format!("{path}: {e}"))?;
    // SAFETY: the descriptor is open and owned by `f`; termios is plain data filled in by tcgetattr
    let ok = unsafe {
        let mut t: libc::termios = std::mem::zeroed();
        let got = libc::tcgetattr(f.as_raw_fd(), &mut t) == 0;
        libc::cfmakeraw(&mut t);
        t.c_cflag |= libc::CLOCAL | libc::CREAD;
        t.c_cflag &= !(libc::CRTSCTS | libc::CSTOPB);
        t.c_cc[libc::VMIN] = 0;
        t.c_cc[libc::VTIME] = 1;
        got && libc::cfsetspeed(&mut t, speed) == 0 && libc::tcsetattr(f.as_raw_fd(), libc::TCSAFLUSH, &t) == 0
    };
    if ok {
        Ok(f)
    } else {
        Err(format!("{path}: {}", std::io::Error::last_os_error()))
    }
}

#[cfg(not(target_os = "linux"))]
pub fn open(path: &str, _baud: u32) -> Result<File, String> {
    Err(format!("{path}: radar serial ports are supported on Linux only"))
}

/// Send TI's chirp configuration line by line, waiting for each `Done`.
pub fn send_config(port: &mut (impl Read + Write), text: &str) -> Result<(), String> {
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('%')) {
        port.write_all(format!("{line}\n").as_bytes()).map_err(|e| e.to_string())?;
        let (start, mut got) = (Instant::now(), String::new());
        while !got.contains("Done") {
            if got.contains("Error") || got.contains("not recognized") {
                return Err(format!("the radar refused {line:?}: {}", got.trim()));
            }
            if start.elapsed() > Duration::from_secs(2) {
                return Err(format!("no answer to {line:?}: is this the command port, and is the board in functional mode?"));
            }
            let mut b = [0u8; 256];
            let n = port.read(&mut b).map_err(|e| e.to_string())?;
            got.push_str(&String::from_utf8_lossy(&b[..n]));
        }
    }
    Ok(())
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use std::os::fd::FromRawFd;

    /// A pseudo-terminal: the "board" end and the path of the host's end.
    fn pty() -> (File, String, File) {
        let (mut m, mut s) = (0, 0);
        let mut name = [0u8; 64];
        // SAFETY: openpty fills the descriptors and at most a short path; the files take ownership
        unsafe {
            use std::ptr::null;
            assert_eq!(libc::openpty(&mut m, &mut s, name.as_mut_ptr().cast(), null(), null()), 0);
            let path = std::ffi::CStr::from_ptr(name.as_ptr().cast()).to_str().unwrap().to_string();
            (File::from_raw_fd(m), path, File::from_raw_fd(s))
        }
    }

    #[test]
    fn frames_survive_a_raw_serial_line() {
        // every byte value, including the ones a cooked terminal would eat (^C, ^D, CR, XON/XOFF)
        let (mut board, path, _keep) = pty();
        let mut port = open(&path, DATA_BAUD).unwrap();
        let sent: Vec<u8> = (0..=255).collect();
        board.write_all(&sent).unwrap();
        let mut got = Vec::new();
        let start = Instant::now();
        while got.len() < sent.len() && start.elapsed() < Duration::from_secs(3) {
            let mut b = [0u8; 64];
            let n = port.read(&mut b).unwrap();
            got.extend_from_slice(&b[..n]);
        }
        assert_eq!(got, sent);
        assert_eq!(port.read(&mut [0u8; 8]).unwrap(), 0, "silence is Ok(0), not a block");
    }

    #[test]
    fn a_config_line_the_radar_refuses_is_an_error() {
        let (mut board, path, _keep) = pty();
        let mut port = open(&path, COMMAND_BAUD).unwrap();
        let radar = std::thread::spawn(move || {
            let mut lines = Vec::new();
            for reply in ["Done\nmmwDemo:/>", "Error -1\nmmwDemo:/>"] {
                let mut l = Vec::new();
                let mut b = [0u8; 1];
                while b[0] != b'\n' {
                    board.read_exact(&mut b).unwrap();
                    l.push(b[0]);
                }
                lines.push(String::from_utf8(l).unwrap());
                board.write_all(reply.as_bytes()).unwrap();
            }
            (lines, board) // dropping the board's end would hang up the line
        });
        let e = send_config(&mut port, "% comment\nsensorStop\n\nbadCfg 1\nsensorStart\n").unwrap_err();
        assert!(e.contains("badCfg 1"), "{e}");
        assert_eq!(radar.join().unwrap().0, ["sensorStop\n", "badCfg 1\n"]);
    }
}
