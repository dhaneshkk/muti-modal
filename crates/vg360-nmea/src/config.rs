//! `[[nmea]]` and `[ship]` in site.toml.
use crate::nmea::Key;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    Udp,
    Tcp,
    Serial,
}

fn baud() -> u32 {
    4800
}

/// One `[[nmea]]`: a place sentences come from. Several sensors may share a link (a multiplexer).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkSpec {
    pub name: String,
    pub source: Transport,
    /// UDP: the address to listen on, `0.0.0.0:10110`
    #[serde(default)]
    pub listen: Option<String>,
    /// UDP: also join this multicast group
    #[serde(default)]
    pub multicast: Option<Ipv4Addr>,
    /// UDP: accept datagrams only from these senders (empty: any)
    #[serde(default)]
    pub allow: Vec<IpAddr>,
    /// TCP: the server that sends the sentences, `host:port`
    #[serde(default)]
    pub host: Option<String>,
    /// serial: the device, 8 data bits, no parity, 1 stop bit
    #[serde(default)]
    pub device: Option<String>,
    /// 4800 (standard) or 38400 (high-speed)
    #[serde(default = "baud")]
    pub baud: u32,
}

impl LinkSpec {
    pub fn check(&self) -> Result<(), String> {
        let err = |m: &str| Err(format!("[[nmea]] {:?}: {m}", self.name));
        if self.name.is_empty() || !self.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return err("name: letters, digits, '-' and '_' only");
        }
        if self.source != Transport::Udp && (self.multicast.is_some() || !self.allow.is_empty()) {
            return err("multicast and allow are for source = \"udp\"");
        }
        match self.source {
            Transport::Udp if self.listen.as_deref().is_none_or(|l| l.parse::<SocketAddr>().is_err()) => {
                err("udp needs listen = \"0.0.0.0:10110\"")
            }
            Transport::Udp if self.multicast.is_some_and(|m| !m.is_multicast()) => {
                err("multicast: an address from 224.0.0.0 to 239.255.255.255")
            }
            Transport::Tcp if self.host.as_deref().is_none_or(|h| !h.contains(':')) => err("tcp needs host = \"ip:port\""),
            Transport::Serial if self.device.is_none() => err("serial needs device = \"/dev/ttyUSB0\""),
            _ => Ok(()),
        }
    }

    pub fn describe(&self) -> String {
        match self.source {
            Transport::Udp => format!(
                "UDP {}{}",
                self.listen.as_deref().unwrap_or(""),
                self.multicast.map(|m| format!(" group {m}")).unwrap_or_default()
            ),
            Transport::Tcp => format!("TCP {}", self.host.as_deref().unwrap_or("")),
            Transport::Serial => format!("serial {} {} baud", self.device.as_deref().unwrap_or(""), self.baud),
        }
    }
}

/// Which wind the overlay shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WindRef {
    /// as felt on deck, from the bow (MWV with R)
    #[default]
    Relative,
    /// over the sea, degrees true (MWD)
    True,
}

/// `[ship]`: what is shown over the video.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct ShipCfg {
    /// cameras that show ship data (empty: every camera of the site)
    pub cameras: Vec<String>,
    pub wind: WindRef,
    /// oldest reading shown, seconds
    pub max_age_s: f64,
    /// the same for roll, pitch, yaw, heave and heading, which change within a second
    pub motion_max_age_s: f64,
    /// how old a frame already is when the server takes it (camera and network delay), milliseconds
    pub video_delay_ms: u64,
    /// take a value from one sentence only, where several sensors send it: `heading = "HEHDT"` or `"HDT"`
    pub only: BTreeMap<Key, String>,
    /// further XDR transducer names, as the sensor's maker writes them: `"ROLL#MRU1" = "roll"`
    pub xdr: BTreeMap<String, Key>,
    /// values whose sign the sensor reports the other way round (shown: roll + starboard down, pitch + bow up,
    /// heave + up)
    pub flip: Vec<Key>,
}

impl Default for ShipCfg {
    fn default() -> Self {
        ShipCfg {
            cameras: vec![],
            wind: WindRef::Relative,
            max_age_s: 3.0,
            motion_max_age_s: 1.0,
            video_delay_ms: 0,
            only: BTreeMap::new(),
            xdr: BTreeMap::new(),
            flip: vec![],
        }
    }
}

const SIGNED: [Key; 4] = [Key::Roll, Key::Pitch, Key::Yaw, Key::Heave];

impl ShipCfg {
    pub fn check(&self) -> Result<(), String> {
        for (n, s) in [("max_age_s", self.max_age_s), ("motion_max_age_s", self.motion_max_age_s)] {
            if !(s.is_finite() && (0.1..=60.0).contains(&s)) {
                return Err(format!("[ship] {n} = {s}: use 0.1 to 60"));
            }
        }
        if self.video_delay_ms > 10_000 {
            return Err(format!("[ship] video_delay_ms = {}: at most 10000", self.video_delay_ms));
        }
        for (k, s) in &self.only {
            if !matches!(s.len(), 3 | 5) || !s.bytes().all(|b| b.is_ascii_uppercase() || b.is_ascii_digit()) {
                return Err(format!("[ship.only] {k:?} = {s:?}: a sentence such as \"HEHDT\" or \"HDT\""));
            }
        }
        if let Some((n, k)) = self.xdr.iter().find(|(_, k)| !(SIGNED.contains(k) || matches!(k, Key::Pressure | Key::AirTemp))) {
            return Err(format!("[ship.xdr] {n:?} = {k:?}: XDR gives roll, pitch, yaw, heave, pressure or air_temp"));
        }
        if let Some(k) = self.flip.iter().find(|k| !SIGNED.contains(k)) {
            return Err(format!("[ship] flip {k:?}: only roll, pitch, yaw and heave have a sign to flip"));
        }
        Ok(())
    }

    /// The value an XDR transducer name stands for.
    pub fn xdr_key(&self, name: &str) -> Option<Key> {
        self.xdr.get(name).copied().or(match name.to_ascii_uppercase().as_str() {
            "ROLL" => Some(Key::Roll),
            "PTCH" | "PITCH" => Some(Key::Pitch),
            "YAW" => Some(Key::Yaw),
            "HEAV" | "HEAVE" => Some(Key::Heave),
            "BARO" => Some(Key::Pressure),
            "AIRT" | "TEMPAIR" => Some(Key::AirTemp),
            _ => None,
        })
    }

    /// Whether `key` may come from sentence `id` (`[ship.only]`).
    pub fn accepts(&self, key: Key, id: &str) -> bool {
        self.only.get(&key).is_none_or(|s| id == s || &id[2..] == s)
    }

    pub fn shows_on(&self, camera: &str) -> bool {
        self.cameras.is_empty() || self.cameras.iter().any(|c| c == camera)
    }

    pub fn max_age(&self, k: Key) -> f64 {
        if k.is_motion() {
            self.motion_max_age_s
        } else {
            self.max_age_s
        }
    }
}

/// Check the links and `[ship]` together, against the site's camera names.
pub fn check(links: &[LinkSpec], ship: Option<&ShipCfg>, cameras: &[String]) -> Result<(), String> {
    let mut names = std::collections::BTreeSet::new();
    for l in links {
        l.check()?;
        if !names.insert(&l.name) {
            return Err(format!("[[nmea]] {:?} is given twice", l.name));
        }
    }
    let Some(s) = ship else { return Ok(()) };
    if links.is_empty() {
        return Err("[ship] needs at least one [[nmea]] link to read from".into());
    }
    s.check()?;
    match s.cameras.iter().find(|c| !cameras.contains(c)) {
        Some(c) => Err(format!("[ship] cameras: {c:?} is not a camera of this site")),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(v: serde_json::Value) -> Result<LinkSpec, String> {
        let l: LinkSpec = serde_json::from_value(v).map_err(|e| e.to_string())?;
        l.check().map(|_| l)
    }

    #[test]
    fn links() {
        use serde_json::json;
        assert!(link(json!({"name": "bridge", "source": "udp", "listen": "0.0.0.0:10110"})).is_ok());
        assert!(link(json!({"name": "b", "source": "udp", "listen": "[::]:1", "multicast": "239.192.0.1"})).is_ok());
        assert_eq!(link(json!({"name": "gyro", "source": "serial", "device": "/dev/ttyUSB0"})).unwrap().baud, 4800);
        assert!(link(json!({"name": "b", "source": "udp"})).is_err());
        assert!(link(json!({"name": "b", "source": "udp", "listen": "10110"})).is_err());
        assert!(link(json!({"name": "b", "source": "udp", "listen": "0.0.0.0:1", "multicast": "10.0.0.1"})).is_err());
        assert!(link(json!({"name": "b", "source": "tcp", "host": "10.0.0.9"})).is_err());
        assert!(link(json!({"name": "b", "source": "tcp", "host": "10.0.0.9:1", "allow": ["10.0.0.1"]})).is_err());
        assert!(link(json!({"name": "b b", "source": "tcp", "host": "10.0.0.9:1"})).is_err());
        assert!(link(json!({"name": "b", "source": "tcp", "host": "10.0.0.9:1", "hots": "x"})).is_err());
    }

    #[test]
    fn ship_section() {
        use serde_json::json;
        let l = [link(json!({"name": "b", "source": "tcp", "host": "h:1"})).unwrap()];
        let cams = ["BOW".to_string()];
        let ck = |v: serde_json::Value| {
            let s: ShipCfg = serde_json::from_value(v).map_err(|e| e.to_string())?;
            check(&l, Some(&s), &cams)
        };
        assert!(ck(json!({})).is_ok());
        assert!(ck(json!({"cameras": ["BOW"], "wind": "true", "only": {"heading": "HEHDT"},
                          "xdr": {"ROLL#1": "roll"}, "flip": ["roll"], "video_delay_ms": 300}))
        .is_ok());
        assert!(ck(json!({"cameras": ["STERN"]})).unwrap_err().contains("STERN"));
        assert!(ck(json!({"max_age_s": 0.0})).is_err());
        assert!(ck(json!({"only": {"heading": "gyro"}})).is_err());
        assert!(ck(json!({"xdr": {"X": "sog"}})).is_err());
        assert!(ck(json!({"flip": ["pressure"]})).is_err());
        assert!(ck(json!({"video_delay_ms": 60000})).is_err());
        assert!(check(&[], Some(&ShipCfg::default()), &cams).is_err());
        assert!(check(&[], None, &cams).is_ok());
        assert!(check(&[l[0].clone(), l[0].clone()], None, &cams).is_err());
    }
}
