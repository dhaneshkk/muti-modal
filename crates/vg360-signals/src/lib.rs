//! Site signals (plan B1): equipment state from the rig's control system, read over Modbus RTU/TCP or MQTT,
//! fed to the same path as `POST /api/signals` so zones can be armed only while their equipment runs
//! (`active_when = "<signal>"` on a Rig Twin or site zone).
//!
//! * [`config::SignalSpec`]: one `[[signal]]` in site.toml: where the value is (Modbus table and address, or an
//!   MQTT topic), when it counts as on, how often it is polled and how old a reading may get.
//! * [`board::Board`]: the latest reading of every signal. **Fail-safe:** a signal with no reading younger than
//!   its `timeout_s` (never read, a dead link, a silent publisher) counts as **energised**, so its zones stay
//!   armed: losing the link never disarms a hazard zone.
//! * [`modbus`]: a Modbus TCP client and Modbus RTU over a serial line (CRC-16, RS-485 adapters), read-only
//!   (function codes 1–4).
//! * [`mqtt`]: a minimal MQTT 3.1.1 subscriber (QoS 0, retained messages give the state at connect).
//! * [`readers`]: one thread per signal, polling or subscribed, writing into the board.
//!
//! VisionGuard360 only **reads** the control system. It never writes a coil or register, and a site signal can
//! only arm zones or keep them armed: it is not an interlock and never stops equipment.
pub mod board;
pub mod config;
pub mod modbus;
pub mod mqtt;
pub mod readers;
pub mod serial;

pub use board::{Board, Reading, SignalView};
pub use config::{check_all, OnRule, SignalSpec, Source, Table};
