//! A rendered 180° panorama of a deck (plank lines, real tag36h11 tags) through the whole path: projection
//! check, virtual views, the crate's own LSD, vanishing points and tag detector, and the shared pose.
use std::collections::BTreeMap;
use vg360_calib::geom::{k_matrix, V2, V3};
use vg360_calib::pano::{check_model, coverage, layout, render, solve_rig, Pano, Projection, Rig, View};
use vg360_calib::tags::{detect_tags, tag_corners_world, tag_world_axes, Mount, TagMeta, TagPose};
use vg360_calib::vp;

const W: usize = 2560;
const H: usize = 1280;

fn truth() -> Rig {
    Rig::from_ypr_deg(20.0, 32.0, 1.0, V3::new(0.0, 0.0, 6.0))
}

fn tags() -> (BTreeMap<u32, TagMeta>, BTreeMap<u32, TagPose>) {
    let t = [
        (0u32, 5.0, 4.0, 0.3),
        (1, 7.5, 0.5, -0.8),
        (2, 1.5, 6.5, 1.9),
        (3, 4.5, -4.0, 2.6),
        (4, 9.0, 5.0, 0.0),
        (5, 4.0, 1.0, -2.0),
    ];
    (
        t.iter().map(|t| (t.0, TagMeta { size: 0.6, mount: Mount::Flat })).collect(),
        t.iter().map(|t| (t.0, TagPose { c: V3::new(t.1, t.2, 0.0), yaw: t.3 })).collect(),
    )
}

/// Gray level of the deck at (x, y): dark 5 cm lines every 1.5 m both ways, tags on white margins.
fn deck(x: f64, y: f64, fam: &kornia_apriltag::family::TagFamily, poses: &BTreeMap<u32, TagPose>) -> f64 {
    for (id, p) in poses {
        let a = tag_world_axes(Mount::Flat, p.yaw);
        let d = V3::new(x, y, 0.0) - p.c;
        // cells of 0.6 m / 8 from the black square's top-left corner, x right, y down on the print
        let (u, v) = (((d.dot(&a.column(0)) + 0.3) / 0.075).floor() as i64, ((0.3 - d.dot(&a.column(1))) / 0.075).floor() as i64);
        if (-1..=8).contains(&u) && (-1..=8).contains(&v) {
            if u == -1 || v == -1 || u == 8 || v == 8 {
                return 235.0;
            }
            // the code layout is the AprilTag project's; OpenCV (this crate's corner order) prints it turned by 180°
            let (u, v) = (7 - u, 7 - v);
            let code = fam.code_data[*id as usize];
            let bit = (0..36).find(|&i| fam.bit_x[i] as i64 == u && fam.bit_y[i] as i64 == v).map(|i| code >> (35 - i) & 1);
            return if bit == Some(1) { 235.0 } else { 20.0 };
        }
    }
    let line = |t: f64| (t / 1.5 - (t / 1.5).round()).abs() * 1.5 < 0.025;
    if line(x + 0.4) || line(y + 0.2) {
        50.0
    } else {
        150.0
    }
}

fn panorama(p: &Pano) -> Vec<u8> {
    let (rig, (_, poses)) = (truth(), tags());
    let fam = kornia_apriltag::family::TagFamily::tag36_h11().unwrap();
    let mut out = Vec::with_capacity(W * H);
    for y in 0..H {
        for x in 0..W {
            let mut a = 0.0;
            for (sx, sy) in [
                (-0.33, -0.33),
                (0.0, -0.33),
                (0.33, -0.33),
                (-0.33, 0.0),
                (0.0, 0.0),
                (0.33, 0.0),
                (-0.33, 0.33),
                (0.0, 0.33),
                (0.33, 0.33),
            ] {
                let d = rig.r.transpose() * p.ray(&V2::new(x as f64 + sx, y as f64 + sy));
                let s = if d[2] < -0.05 { rig.c[2] / -d[2] } else { f64::INFINITY };
                a += if s < 40.0 { deck(s * d[0], s * d[1], &fam, &poses) } else { 190.0 };
            }
            out.push((a / 9.0) as u8);
        }
    }
    out
}

#[test]
#[cfg_attr(debug_assertions, ignore = "minutes without optimisation; run with --release")]
fn a_rendered_panorama_is_calibrated_through_its_views() {
    let pano = Pano::new(W, H, 180.0, 90.0, Projection::Equirect).unwrap();
    let img = panorama(&pano);

    // 1. the image itself says which projection it has
    let chk = check_model(&img, W, H, 180.0, 90.0).unwrap();
    println!("{chk:?}");
    assert_eq!(chk.accepted, Some(Projection::Equirect));
    let cyl = panorama(&Pano { proj: Projection::Cylindrical, ..pano });
    let c = check_model(&cyl, W, H, 180.0, 90.0).unwrap();
    println!("{c:?}");
    assert_eq!(c.accepted, Some(Projection::Cylindrical));

    // 2. one pose from the tags of all views
    let views = layout(&pano, 4, (60.0, 60.0), &[-22.0, 22.0], None).unwrap();
    assert!(coverage(&pano, &views).0 > 0.97);
    let (meta, mut poses) = tags();
    let flat: Vec<Vec<u8>> = views.iter().map(|v| render(&pano, v, &img)).collect();
    let obs: Vec<_> = views.iter().zip(&flat).map(|(v, g)| detect_tags(g, v.size.0 as usize, v.size.1 as usize, &meta)).collect();
    // tag 5 is held out of the fit and used as a check point
    let held = poses.remove(&5).unwrap();
    let fit = solve_rig(&views, &obs, &meta, &poses).unwrap();
    fit.check().unwrap();
    let t = truth();
    let (dc, dh) = ((fit.rig.c - t.c).norm(), (fit.rig.c[2] - t.c[2]).abs());
    let tilt = (fit.rig.ypr_deg()[1] - t.ypr_deg()[1]).abs();
    println!(
        "centre off {:.1} mm, height {:.1} mm, tilt {tilt:.4}°, {:.2} px, tags {:?}",
        dc * 1e3,
        dh * 1e3,
        fit.rms_px,
        fit.tag_rms_px
    );
    assert!(fit.rejected.is_empty() && fit.tag_rms_px.len() == 5);
    assert!(dc < 0.02 && dh < 0.02 && tilt < 0.1);
    let mut seen = 0;
    for (v, o) in views.iter().zip(&obs) {
        if let Some(q) = o.get(&5) {
            for (c, x) in q.iter().zip(tag_corners_world(&meta[&5], &held)) {
                let e = (fit.rig.cam(v).ground(c).unwrap() - x).norm();
                assert!(e < 0.03, "held-out tag corner {:.1} mm off on the deck", e * 1e3);
                seen += 1;
            }
        }
    }
    assert!(seen >= 4, "held-out tag seen");

    // 3. the crate's lines and vanishing points: plank directions of every view agree with the truth, and
    //    the same code on the panorama itself does not
    let axes = [t.r * V3::x(), t.r * V3::y()];
    let off = |d: V3| axes.iter().map(|a| a.dot(&d).abs().min(1.0).acos().to_degrees()).fold(f64::INFINITY, f64::min);
    let directions = |g: &[u8], v: &View| -> Vec<f64> {
        let (w, h) = (v.size.0 as usize, v.size.1 as usize);
        let lines = vp::lsd_lines(g, w, h);
        let k = k_matrix(v.f, w as f64, h as f64);
        vp::find_vanishing_points(&lines, 2, 3000, 1.5, 0.05, 0)
            .iter()
            .map(|p| off((v.r.transpose() * vp::vp_direction(&p.vp, &k)).normalize()))
            .collect()
    };
    let good: Vec<f64> = views.iter().zip(&flat).skip(4).flat_map(|(v, g)| directions(g, v)).collect();
    let raw = directions(&img, &View::new("raw", 0.0, 0.0, pano.px_per_rad(), (W as u32, H as u32)));
    println!("plank directions off by (deg): views {good:.2?}, panorama taken as a flat image {raw:.2?}");
    assert!(good.len() >= 6 && good.iter().all(|e| *e < 0.5), "{good:?}");
    assert!(raw.iter().any(|e| *e > 3.0), "{raw:?}");

    // 4. the command line on the same image
    let dir = std::env::temp_dir().join(format!("vg360-pano-{}", std::process::id()));
    let cam = dir.join("in").join("PANO-01");
    std::fs::create_dir_all(&cam).unwrap();
    image::GrayImage::from_raw(W as u32, H as u32, img).unwrap().save(cam.join("a.png")).unwrap();
    let list: Vec<_> = poses
        .iter()
        .map(|(id, p)| {
            serde_json::json!({"id": id, "size_m": 0.6, "mount": "flat", "x": p.c[0], "y": p.c[1], "z": 0.0, "yaw_deg": p.yaw.to_degrees()})
        })
        .collect();
    std::fs::write(dir.join("tags.json"), serde_json::to_string(&list).unwrap()).unwrap();
    let a = |s: &std::path::Path| s.to_string_lossy().to_string();
    let (i, o, tj) = (a(&dir.join("in")), a(&dir.join("out")), a(&dir.join("tags.json")));
    let args = |extra: &[&str]| -> Vec<String> {
        ["--frames", &i, "--out", &o, "--rows", "-22,22", "--tags", &tj].iter().chain(extra).map(|s| s.to_string()).collect()
    };
    vg360_calib::pano::cli(&args(&[])).unwrap();
    let rec: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("out/pano_PANO-01.json")).unwrap()).unwrap();
    assert_eq!(rec["projection_confirmed"], true);
    assert!((rec["pose"]["centre_m"][2].as_f64().unwrap() - 6.0).abs() < 0.02);
    assert_eq!(vg360_calib::site::load_frames(&dir.join("out/frames")).unwrap().len(), 8, "usable as calibrate --frames");
    assert!(vg360_calib::pano::cli(&args(&["--projection", "cylindrical"])).is_err(), "contradicted by the image");
    std::fs::remove_dir_all(&dir).unwrap();
}

/// `cargo test --release -p vg360-calib --test pano -- --ignored --nocapture`
#[test]
#[ignore]
fn remap_time() {
    let pano = Pano::new(5120, 2560, 180.0, 90.0, Projection::Equirect).unwrap();
    let g: Vec<u8> = (0..5120 * 2560).map(|i| (i * 31 % 251) as u8).collect();
    for f in [pano.px_per_rad(), pano.px_per_rad() / 2.0] {
        for v in &layout(&pano, 4, (60.0, 60.0), &[0.0], Some(f)).unwrap()[..1] {
            let m = vg360_calib::pano::Remap::new(&pano, v);
            let mut o = vec![0u8; m.w * m.h];
            let t = std::time::Instant::now();
            for _ in 0..20 {
                m.apply(&g, &mut o);
            }
            println!("{}x{}: {:.2} ms per view (one core)", m.w, m.h, t.elapsed().as_secs_f64() * 1e3 / 20.0);
        }
    }
}
