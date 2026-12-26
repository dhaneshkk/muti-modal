//! Several mmWave radars in one room, merged into one list of people with room-wide ids.
//!
//! * [`tlv`]: TI Radar Toolbox *3D People Tracking* UART frames (IWR6843 ISK / ODS / AOP).
//! * [`geom`]: a radar's mounting pose, and its measurements in room coordinates.
//! * [`calib`]: the second radar's pose from one person walking around the empty room.
//! * [`fuse`]: association, Kalman tracks, room ids and occupancy.
//! * [`door`], [`service`]: names for the people inside, from the camera outside the door and a badge.
//! * [`config`], [`capture`], [`readers`], [`serial`]: `radar.toml`, recorded captures, the two serial ports of a board.
//!
//! **Occupancy fails safe.** Only leaving through a door removes a person. Someone the radars stop seeing
//! inside the room stays on the list as `missing` (radars look there and see nobody) or `unseen` (no working
//! radar looks there). Radar does not know who anybody is: an id whose identity may have been swapped with a
//! neighbour's is reported with `id_certain: false` until a camera or badge confirms it.
//!
//! Not a safety interlock, and it does not detect falls.
pub mod calib;
pub mod capture;
pub mod config;
pub mod door;
pub mod fuse;
pub mod geom;
pub mod readers;
pub mod serial;
pub mod service;
pub mod sim;
pub mod tlv;
