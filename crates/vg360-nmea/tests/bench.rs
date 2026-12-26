//! The readers against simulated sensors: UDP, a TCP server that goes away and comes back, and a serial line on
//! a pseudo-terminal (the real termios path). And how reliably damaged sentences are thrown away, as an MCC.
use std::io::Write;
use std::net::{TcpListener, UdpSocket};
use std::sync::Arc;
use std::time::{Duration, Instant};
use vg360_nmea::nmea::{decode, encode, Line};
use vg360_nmea::sim::{damage, sentences, truth, Rng};
use vg360_nmea::{readers, Hub, Key, LinkSpec, ShipCfg};

fn hub(link: serde_json::Value) -> (Arc<Hub>, readers::Readers) {
    let l: LinkSpec = serde_json::from_value(link).unwrap();
    l.check().unwrap();
    let h = Arc::new(Hub::new(ShipCfg::default(), std::slice::from_ref(&l)));
    let r = readers::start(&[l], h.clone());
    (h, r)
}
fn heading(h: &Hub) -> Option<f64> {
    h.view(Instant::now()).values[&Key::Heading].map(|s| s.v)
}
fn until(limit: Duration, mut ok: impl FnMut() -> bool) -> Duration {
    let t = Instant::now();
    while !ok() {
        assert!(t.elapsed() < limit, "not within {limit:?}");
        std::thread::sleep(Duration::from_millis(2));
    }
    t.elapsed()
}
fn free_udp() -> u16 {
    UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

#[test]
fn udp_arrives_ages_out_and_comes_back() {
    let port = free_udp();
    let (h, r) = hub(serde_json::json!({"name": "bridge", "source": "udp", "listen": format!("127.0.0.1:{port}")}));
    let s = UdpSocket::bind("127.0.0.1:0").unwrap();
    let send = |b: &str| s.send_to(b.as_bytes(), ("127.0.0.1", port)).unwrap();
    until(Duration::from_secs(3), || {
        send(&encode("HEHDT,70.0,T"));
        heading(&h) == Some(70.0)
    });
    // two sentences in one datagram, the last without a line end
    send(&format!("{}{}", encode("HEHDT,71.0,T"), encode("WIMWV,40.0,R,23.1,N,A").trim_end()));
    let took = until(Duration::from_millis(200), || heading(&h) == Some(71.0));
    println!("UDP sentence to view: {took:?}");
    until(Duration::from_millis(200), || h.view(Instant::now()).values[&Key::RelWindSpeed].is_some());
    // silence: the heading reads NO DATA after its 1 s, the wind after its 3 s
    std::thread::sleep(Duration::from_millis(1100));
    let v = h.view(Instant::now());
    assert_eq!(v.values[&Key::Heading], None);
    assert!(v.values[&Key::RelWindSpeed].is_some());
    send(&encode("HEHDT,72.0,T"));
    until(Duration::from_millis(200), || heading(&h) == Some(72.0));
    r.stop();
}

#[test]
fn udp_from_an_unlisted_sender_is_ignored() {
    let port = free_udp();
    let (h, r) = hub(serde_json::json!({"name": "bridge", "source": "udp", "listen": format!("127.0.0.1:{port}"),
                                        "allow": ["192.0.2.1"]}));
    let s = UdpSocket::bind("127.0.0.1:0").unwrap();
    for _ in 0..20 {
        s.send_to(encode("HEHDT,70.0,T").as_bytes(), ("127.0.0.1", port)).unwrap();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(h.links(Instant::now())[0].received, 0);
    r.stop();
}

#[test]
fn tcp_reconnects() {
    let l = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = l.local_addr().unwrap().port();
    let (h, r) = hub(serde_json::json!({"name": "mux", "source": "tcp", "host": format!("127.0.0.1:{port}")}));
    let (mut c, _) = l.accept().unwrap();
    // a sentence split over two writes
    c.write_all(b"$HEHDT,70.").unwrap();
    std::thread::sleep(Duration::from_millis(50));
    c.write_all(&encode("HEHDT,70.0,T").as_bytes()[10..]).unwrap();
    until(Duration::from_secs(1), || heading(&h) == Some(70.0));
    drop(c);
    until(Duration::from_secs(1), || h.links(Instant::now())[0].error.is_some());
    let (mut c, _) = l.accept().unwrap();
    c.write_all(encode("HEHDT,75.0,T").as_bytes()).unwrap();
    until(Duration::from_secs(1), || heading(&h) == Some(75.0));
    assert_eq!(h.links(Instant::now())[0].error, None);
    r.stop();
}

#[cfg(target_os = "linux")]
#[test]
fn serial_line() {
    use std::os::fd::FromRawFd;
    extern "C" {
        fn posix_openpt(flags: i32) -> i32;
        fn grantpt(fd: i32) -> i32;
        fn unlockpt(fd: i32) -> i32;
        fn ptsname_r(fd: i32, buf: *mut std::ffi::c_char, len: usize) -> i32;
    }
    let mut name = [0; 64];
    // SAFETY: plain libc calls on a descriptor this test opens and then owns through `master`
    let mut master = unsafe {
        let fd = posix_openpt(2 | 0o400); // O_RDWR | O_NOCTTY
        assert!(fd >= 0 && grantpt(fd) == 0 && unlockpt(fd) == 0 && ptsname_r(fd, name.as_mut_ptr(), 64) == 0);
        std::fs::File::from_raw_fd(fd)
    };
    let dev = unsafe { std::ffi::CStr::from_ptr(name.as_ptr()) }.to_str().unwrap().to_string();
    let (h, r) = hub(serde_json::json!({"name": "gyro", "source": "serial", "device": dev}));
    until(Duration::from_secs(3), || {
        master.write_all(encode("HEHDT,70.0,T").as_bytes()).unwrap();
        std::thread::sleep(Duration::from_millis(20));
        heading(&h) == Some(70.0)
    });
    // an idle line is not an error
    std::thread::sleep(Duration::from_millis(1200));
    assert_eq!((heading(&h), h.links(Instant::now())[0].error.clone()), (None, None));
    master.write_all(encode("HEHDT,71.0,T").as_bytes()).unwrap();
    until(Duration::from_millis(700), || heading(&h) == Some(71.0));
    drop(master);
    until(Duration::from_secs(3), || h.links(Instant::now())[0].error.is_some());
    r.stop();
}

/// The simulated minute, with 3 % of the sentences damaged: what a frame shows is close to the truth at its time.
#[test]
fn a_simulated_minute_matches_the_truth() {
    let (h, mut r, t0) = (Hub::new(ShipCfg::default(), &[]), Rng(3), Instant::now());
    let mut worst = 0.0f64;
    let mut no_wind = 0;
    for tick in 0..600u64 {
        let at = t0 + Duration::from_millis(tick * 100);
        for s in sentences(tick, 1_799_044_200_000 + tick as i64 * 100, !(200..320).contains(&tick)) {
            let b = if r.chance(0.03) { damage(&s, 1, &mut r) } else { s.into_bytes() };
            h.ingest("sim", &b, at);
        }
        let v = h.view(at + Duration::from_millis(50));
        let shown = v.values[&Key::Roll].expect("roll is sent ten times a second").v;
        worst = worst.max((shown - truth(tick as f64 / 10.0 + 0.05).roll).abs());
        no_wind += usize::from(v.values[&Key::RelWindSpeed].is_none());
    }
    println!("largest roll error {worst:.2} deg; wind NO DATA on {no_wind} of 600 frames");
    assert!(worst < 1.6, "{worst}");
    // unplugged for 12 s; the last reading is shown for up to 3 s of them
    assert!((85..=100).contains(&no_wind), "{no_wind}");
}

/// Damaged sentences (1 to 4 characters changed) against good ones: "no reading taken from it" is the positive class.
#[test]
fn damaged_sentences_are_rejected_mcc() {
    let (cfg, mut r) = (ShipCfg::default(), Rng(11));
    let pool: Vec<String> = (0..200).flat_map(|t| sentences(t, 1_799_044_200_000 + t as i64 * 100, true)).collect();
    let (mut tp, mut tn, mut fp, mut fneg) = (0f64, 0f64, 0f64, 0f64);
    for i in 0..100_000 {
        let s = &pool[r.below(pool.len())];
        let bad = i % 2 == 0;
        let n = 1 + r.below(4);
        let line = if bad { damage(s, n, &mut r) } else { s.clone().into_bytes() };
        match (bad, !matches!(decode(&line, &cfg), Ok(Line::Values(..)))) {
            (true, true) => tp += 1.0,
            (true, false) => {
                assert!(n > 1, "one changed character always shows: {s:?} {:?}", String::from_utf8_lossy(&line));
                fneg += 1.0;
            }
            (false, true) => fp += 1.0,
            (false, false) => tn += 1.0,
        }
    }
    let mcc = (tp * tn - fp * fneg) / ((tp + fp) * (tp + fneg) * (tn + fp) * (tn + fneg)).sqrt();
    println!("tp {tp} tn {tn} fp {fp} fn {fneg}: MCC {mcc:.5}");
    assert!(fp == 0.0 && mcc > 0.995, "MCC {mcc}");
}
