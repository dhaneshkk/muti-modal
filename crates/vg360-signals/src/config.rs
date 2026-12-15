//! `[[signal]]` in site.toml.
use serde::{Deserialize, Serialize};

/// Where a signal is read from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    ModbusTcp,
    ModbusRtu,
    Mqtt,
}

/// Modbus table (function code 1, 2, 3 or 4).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Table {
    /// coils, FC 1
    Coil,
    /// discrete inputs, FC 2 (a digital input module such as a Waveshare DI)
    #[default]
    Discrete,
    /// holding registers, FC 3
    Holding,
    /// input registers, FC 4
    Input,
}

impl Table {
    pub fn function(self) -> u8 {
        match self {
            Table::Coil => 1,
            Table::Discrete => 2,
            Table::Holding => 3,
            Table::Input => 4,
        }
    }
    pub fn is_bit(self) -> bool {
        matches!(self, Table::Coil | Table::Discrete)
    }
}

/// When a numeric reading counts as on: `"nonzero"`, `">= 500"`, `"> 0"`, `"== 3"`, `"!= 0"`, `"< 10"`,
/// `"<= 10"`, or `"bit 2"` (bit 2 of a register).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum OnRule {
    NonZero,
    Cmp(String, f64),
    Bit(u8),
}

impl TryFrom<String> for OnRule {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        let t = s.trim();
        if t == "nonzero" {
            return Ok(OnRule::NonZero);
        }
        if let Some(b) = t.strip_prefix("bit ") {
            let n: u8 = b.trim().parse().map_err(|_| format!("on = {s:?}: bit 0 to 15"))?;
            return if n < 16 { Ok(OnRule::Bit(n)) } else { Err(format!("on = {s:?}: bit 0 to 15")) };
        }
        for op in [">=", "<=", "==", "!=", ">", "<"] {
            if let Some(v) = t.strip_prefix(op) {
                let x: f64 = v.trim().parse().map_err(|_| format!("on = {s:?}: a number after {op}"))?;
                return Ok(OnRule::Cmp(op.into(), x));
            }
        }
        Err(format!("on = {s:?}: use \"nonzero\", \"bit N\" or a comparison such as \">= 500\""))
    }
}

impl From<OnRule> for String {
    fn from(r: OnRule) -> String {
        match r {
            OnRule::NonZero => "nonzero".into(),
            OnRule::Cmp(op, x) => format!("{op} {x}"),
            OnRule::Bit(n) => format!("bit {n}"),
        }
    }
}

impl OnRule {
    pub fn on(&self, v: f64) -> bool {
        match self {
            OnRule::NonZero => v != 0.0,
            OnRule::Bit(n) => (v as i64 >> n) & 1 == 1,
            OnRule::Cmp(op, x) => match op.as_str() {
                ">=" => v >= *x,
                "<=" => v <= *x,
                "==" => v == *x,
                "!=" => v != *x,
                ">" => v > *x,
                _ => v < *x,
            },
        }
    }
}

fn default_on() -> OnRule {
    OnRule::NonZero
}
fn default_poll_ms() -> u64 {
    100
}
fn default_timeout_s() -> f64 {
    2.0
}
fn default_unit() -> u8 {
    1
}
fn default_baud() -> u32 {
    9600
}
fn default_parity() -> String {
    "none".into()
}
fn default_payload_on() -> Vec<String> {
    ["1", "true", "on", "running"].map(String::from).to_vec()
}
fn default_payload_off() -> Vec<String> {
    ["0", "false", "off", "stopped"].map(String::from).to_vec()
}

/// One `[[signal]]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignalSpec {
    /// the signal's name: rules see it as a signal object, zones name it in `active_when`
    pub name: String,
    pub source: Source,
    /// Modbus TCP: `host:port` (default port 502)
    #[serde(default)]
    pub host: Option<String>,
    /// Modbus RTU: the serial device, e.g. `/dev/ttyUSB0`
    #[serde(default)]
    pub device: Option<String>,
    #[serde(default = "default_baud")]
    pub baud: u32,
    /// `none`, `even` or `odd` (8 data bits, 1 stop bit; 2 stop bits with `none`, as Modbus RTU asks)
    #[serde(default = "default_parity")]
    pub parity: String,
    /// Modbus unit (slave) id
    #[serde(default = "default_unit")]
    pub unit: u8,
    #[serde(default)]
    pub table: Table,
    /// zero-based address in the table
    #[serde(default)]
    pub address: u16,
    /// when a register reading counts as on (bits: on = 1)
    #[serde(default = "default_on")]
    pub on: OnRule,
    /// MQTT broker `host:port` (default port 1883)
    #[serde(default)]
    pub broker: Option<String>,
    #[serde(default)]
    pub topic: Option<String>,
    /// MQTT payloads that mean on, and off (case-insensitive). A number is compared with `on`. Any other
    /// payload is an error: it never reads as off, so the last reading keeps ageing (fail-safe).
    #[serde(default = "default_payload_on")]
    pub payload_on: Vec<String>,
    #[serde(default = "default_payload_off")]
    pub payload_off: Vec<String>,
    /// MQTT JSON payloads: the field to read, as a JSON pointer such as `/running`
    #[serde(default)]
    pub json_pointer: Option<String>,
    /// MQTT credentials (the password from an environment variable, never from the file)
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub password_env: Option<String>,
    /// reverse the reading (a normally-closed contact)
    #[serde(default)]
    pub invert: bool,
    /// Modbus poll interval, ms (keep it well under the camera frame period)
    #[serde(default = "default_poll_ms")]
    pub poll_ms: u64,
    /// a reading older than this counts as energised (fail-safe); for MQTT, longer than the publish interval
    #[serde(default = "default_timeout_s")]
    pub timeout_s: f64,
}

impl SignalSpec {
    pub fn check(&self) -> Result<(), String> {
        let err = |m: &str| Err(format!("[[signal]] {:?}: {m}", self.name));
        let ok_name = !self.name.is_empty() && self.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if !ok_name {
            return err("name: letters, digits, '-' and '_' only");
        }
        if !(self.timeout_s.is_finite() && self.timeout_s > 0.0) {
            return err("timeout_s must be more than 0");
        }
        if !(10..=60_000).contains(&self.poll_ms) {
            return err("poll_ms: 10 to 60000");
        }
        if self.source != Source::Mqtt && self.timeout_s * 1000.0 < 2.0 * self.poll_ms as f64 {
            return err("timeout_s must be at least two poll intervals");
        }
        match self.source {
            Source::ModbusTcp if self.host.is_none() => err("modbus-tcp needs host = \"ip:port\""),
            Source::ModbusRtu if self.device.is_none() => err("modbus-rtu needs device = \"/dev/ttyUSB0\""),
            Source::ModbusRtu if !["none", "even", "odd"].contains(&self.parity.as_str()) => err("parity: none, even or odd"),
            Source::Mqtt if self.broker.is_none() || self.topic.is_none() => err("mqtt needs broker and topic"),
            Source::Mqtt if self.topic.as_deref().is_some_and(|t| t.contains('#') || t.contains('+')) => {
                err("topic: one topic, no wildcards (one signal per topic)")
            }
            _ => Ok(()),
        }
    }

    /// The reading a raw value gives: `on` rule (bits: nonzero), then `invert`.
    pub fn reading(&self, v: f64) -> bool {
        let on = if self.source != Source::Mqtt && self.table.is_bit() { v != 0.0 } else { self.on.on(v) };
        on != self.invert
    }

    /// An MQTT payload's reading (None: not understood, kept as an error).
    pub fn payload_reading(&self, payload: &[u8]) -> Option<bool> {
        let text = std::str::from_utf8(payload).ok()?.trim().to_string();
        let value = match &self.json_pointer {
            Some(p) => {
                let v: serde_json::Value = serde_json::from_str(&text).ok()?;
                let x = v.pointer(p)?;
                match x {
                    serde_json::Value::Bool(b) => return Some(*b != self.invert),
                    serde_json::Value::Number(n) => return n.as_f64().map(|f| self.on.on(f) != self.invert),
                    serde_json::Value::String(s) => s.clone(),
                    _ => return None,
                }
            }
            None => text,
        };
        if let Ok(f) = value.parse::<f64>() {
            return Some(self.on.on(f) != self.invert);
        }
        if self.payload_on.iter().any(|p| p.eq_ignore_ascii_case(&value)) {
            return Some(!self.invert);
        }
        if self.payload_off.iter().any(|p| p.eq_ignore_ascii_case(&value)) {
            return Some(self.invert);
        }
        None
    }

    /// Where the signal is read, for the console.
    pub fn describe(&self) -> String {
        match self.source {
            Source::ModbusTcp => {
                format!("Modbus TCP {} unit {} {:?} {}", self.host.as_deref().unwrap_or(""), self.unit, self.table, self.address)
                    .to_lowercase()
            }
            Source::ModbusRtu => format!(
                "Modbus RTU {} {} baud unit {} {:?} {}",
                self.device.as_deref().unwrap_or(""),
                self.baud,
                self.unit,
                self.table,
                self.address
            )
            .to_lowercase(),
            Source::Mqtt => format!("MQTT {} {}", self.broker.as_deref().unwrap_or(""), self.topic.as_deref().unwrap_or("")),
        }
    }
}

/// Check every `[[signal]]`: each on its own, names unique, and signals on one serial line at one baud rate and
/// parity.
pub fn check_all(specs: &[SignalSpec]) -> Result<(), String> {
    let mut names = std::collections::BTreeSet::new();
    let mut lines: std::collections::BTreeMap<&str, (u32, &str)> = Default::default();
    for s in specs {
        s.check()?;
        if !names.insert(s.name.as_str()) {
            return Err(format!("[[signal]] {:?} is given twice", s.name));
        }
        if let (Source::ModbusRtu, Some(d)) = (s.source, s.device.as_deref()) {
            let line = (s.baud, s.parity.as_str());
            if *lines.entry(d).or_insert(line) != line {
                return Err(format!("[[signal]] {:?}: every signal on {d} needs the same baud and parity", s.name));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(src: &str) -> SignalSpec {
        let v: serde_json::Value = serde_json::from_str(src).unwrap();
        serde_json::from_value(v).unwrap()
    }

    #[test]
    fn on_rules() {
        let r = |s: &str| OnRule::try_from(s.to_string()).unwrap();
        assert!(r("nonzero").on(3.0) && !r("nonzero").on(0.0));
        assert!(r(">= 500").on(500.0) && !r(">= 500").on(499.0));
        assert!(r("== 3").on(3.0) && r("!= 0").on(1.0) && r("< 10").on(9.0) && r("<= 10").on(10.0) && r("> 0").on(1.0));
        assert!(r("bit 2").on(4.0) && !r("bit 2").on(3.0) && r("bit 0").on(1.0));
        assert!(OnRule::try_from("bit 16".to_string()).is_err());
        assert!(OnRule::try_from("about 5".to_string()).is_err());
    }

    #[test]
    fn readings_and_checks() {
        let di = spec(r#"{"name":"pipe-handling","source":"modbus-tcp","host":"10.0.0.5:502","table":"discrete","address":3}"#);
        di.check().unwrap();
        assert!(di.reading(1.0) && !di.reading(0.0));
        let nc = SignalSpec { invert: true, ..di.clone() };
        assert!(!nc.reading(1.0) && nc.reading(0.0));
        let reg = spec(
            r#"{"name":"hook-load","source":"modbus-rtu","device":"/dev/ttyUSB0","table":"holding","address":10,"on":">= 500"}"#,
        );
        reg.check().unwrap();
        assert!(reg.reading(800.0) && !reg.reading(200.0));
        assert!(spec(r#"{"name":"x","source":"modbus-tcp"}"#).check().is_err());
        assert!(spec(r#"{"name":"bad name","source":"modbus-tcp","host":"h"}"#).check().is_err());
        assert!(spec(r#"{"name":"x","source":"modbus-tcp","host":"h","poll_ms":1000,"timeout_s":1.0}"#).check().is_err());
        assert!(spec(r#"{"name":"x","source":"mqtt","broker":"b","topic":"rig/#"}"#).check().is_err());
        // two names alike, two bauds on one line
        assert!(check_all(&[di.clone(), di.clone()]).is_err());
        let r2 = SignalSpec { name: "other".into(), baud: 19200, ..reg.clone() };
        assert!(check_all(&[reg.clone(), r2]).unwrap_err().contains("same baud"));
        check_all(&[di, reg]).unwrap();
    }

    #[test]
    fn mqtt_payloads() {
        let m = spec(r#"{"name":"drawworks","source":"mqtt","broker":"127.0.0.1:1883","topic":"rig7/dw/running"}"#);
        m.check().unwrap();
        assert_eq!(m.payload_reading(b"ON"), Some(true));
        assert_eq!(m.payload_reading(b"1"), Some(true));
        assert_eq!(m.payload_reading(b"0"), Some(false));
        assert_eq!(m.payload_reading(b"stopped"), Some(false));
        // not on, not off: an error, never "off" (that would disarm a zone on a garbled message)
        assert_eq!(m.payload_reading(b"maintenance"), None);
        let j = SignalSpec { json_pointer: Some("/running".into()), ..m.clone() };
        assert_eq!(j.payload_reading(br#"{"running": true}"#), Some(true));
        assert_eq!(j.payload_reading(br#"{"running": 0}"#), Some(false));
        assert_eq!(j.payload_reading(br#"{"other": 1}"#), None);
        assert_eq!(j.payload_reading(b"not json"), None);
    }
}
