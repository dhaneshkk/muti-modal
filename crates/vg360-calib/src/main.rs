//! `vg360-calib` — rig camera calibration from snapshots, AprilTags and the GA drawing.
//!
//!     vg360-calib calibrate --ga ga_deck.json --frames DIR --out OUT
//!     vg360-calib ga-vectorise --drawing ga.png --mounts mounts.json --out ga_deck.json [--check check.png]
//!
//! DIR holds one folder per camera (named as the GA's `camera_mounts[].camera_id`) with a few gray or
//! colour snapshots each (people drop out of their temporal median). OUT receives `twin_cameras.json`
//! (every camera PROPOSED or NEEDS_REVIEW, to be confirmed by an HSE engineer in the console),
//! `overlay_<camera>.png`, `reference_<camera>.png` (the background the tamper monitor compares live
//! frames with), `deck_coverage.svg` and `report.json`. The same command is `vg360-server calibrate`,
//! and the server can also take the snapshots from its own cameras and calibrate in place.
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let r = match args.get(1).map(String::as_str) {
        Some("calibrate") => vg360_calib::site::cli(&args[2..]),
        Some("ga-vectorise") => vg360_calib::vectorise::cli(&args[2..]),
        _ => Err("usage: vg360-calib calibrate --ga ga_deck.json --frames DIR --out OUT [--no-ga-refine] [--min-person-px 48]\n       vg360-calib ga-vectorise --drawing GA.png --mounts MOUNTS.json --out GA_DECK.json [--check CHECK.png] [--no-deskew]"
            .into()),
    };
    if let Err(e) = r {
        eprintln!("{e}");
        std::process::exit(2);
    }
}
