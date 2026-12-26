//! Print the AprilTag corners vg360-calib detects in a camera's snapshot folder (temporal median, raw
//! pixels, no lens correction) as JSON: {"w":..,"h":..,"tags":{"id":[[x,y] x4 (TL TR BR BL)]}}.
//! usage: dump_tags <camera folder> <max tag id>
use std::collections::BTreeMap;
use vg360_calib::tags::{detect_tags, Mount, TagMeta};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let dir = std::path::Path::new(&a[1]);
    let max_id: u32 = a.get(2).map(|s| s.parse().unwrap()).unwrap_or(15);
    let f = vg360_calib::site::load_camera_folder(dir).expect("folder").expect("no images");
    let refs: Vec<&[u8]> = f.frames.iter().map(|v| v.as_slice()).collect();
    let med = vg360_calib::vp::temporal_median(&refs);
    let known: BTreeMap<u32, TagMeta> = (0..=max_id).map(|i| (i, TagMeta { size: 0.15, mount: Mount::Flat })).collect();
    let det = detect_tags(&med, f.w, f.h, &known);
    let tags: Vec<String> = det
        .iter()
        .map(|(id, c)| format!("\"{id}\":[{}]", c.iter().map(|p| format!("[{:.3},{:.3}]", p[0], p[1])).collect::<Vec<_>>().join(",")))
        .collect();
    println!("{{\"w\":{},\"h\":{},\"tags\":{{{}}}}}", f.w, f.h, tags.join(","));
}
