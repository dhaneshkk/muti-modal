//! Ship data over video: the gateway that reads NMEA 0183 sentences from a vessel's sensors (GNSS, motion
//! reference unit, anemometer, gyrocompass, speed log, weather station), checks and timestamps them, and gives
//! every video frame the readings that belong to it.
//!
//! * [`nmea`]: framing, checksum and decoding (ZDA, RMC, XDR, HDT, VTG, VBW, MWV, MWD, MDA).
//! * [`config`]: `[[nmea]]` (where sentences come from) and `[ship]` (what is shown, and how old it may be).
//! * [`hub`]: the timestamped readings, and [`Hub::view`]: what to show on a frame taken at a given moment.
//! * [`readers`]: one thread per link (UDP, TCP or a serial line), reconnecting on its own.
//! * [`sim`]: simulated sensors for demos and tests (`nmea-sim`).
//!
//! **A reading is shown only if it had arrived by the frame's time and is not too old; otherwise the overlay says
//! NO DATA** (`proofs/ShipData.lean`). This is the opposite choice to a site signal, which counts as energised when
//! stale: ship data is information for people and never reaches the rules. The links are read-only: nothing is ever
//! sent to a sensor.
pub mod config;
pub mod hub;
pub mod nmea;
pub mod readers;
pub mod sim;
pub mod time;

pub use config::{check, LinkSpec, ShipCfg, Transport, WindRef};
pub use hub::{Hub, LinkView, Shown, View};
pub use nmea::Key;
