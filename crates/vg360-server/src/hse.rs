//! The site's HSE rule pack (plan A6): which client limits, thresholds and risk-matrix bands
//! the calculators use. The pack's SHA-256 goes to the evidence log at start-up, next to the
//! rule set and model provenance, so every later record traces to the exact pack file.
use crate::App;
use axum::{extract::Extension as X, Json};
use hse_calculators::packs::{LoadedPack, PackStatus};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::PathBuf;

/// `[hse]` in site.toml.
#[derive(Debug, Default, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HseSection {
    /// A rule pack, e.g. `rules/packs/aramco.toml` (relative to site.toml). None: the generic pack.
    pub pack: Option<PathBuf>,
}

/// The pack in force and where it came from.
pub struct Installed {
    pub pack: LoadedPack,
    /// the file, or "built-in generic"
    pub file: String,
}

impl HseSection {
    pub fn load(&self) -> Result<Installed, String> {
        match &self.pack {
            None => Ok(generic()),
            Some(p) => {
                let bytes = std::fs::read(p).map_err(|e| format!("[hse] pack {}: {e}", p.display()))?;
                let pack = LoadedPack::from_bytes(&bytes).map_err(|e| format!("[hse] pack {}: {e}", p.display()))?;
                Ok(Installed { pack, file: p.display().to_string() })
            }
        }
    }
}

pub fn generic() -> Installed {
    Installed { pack: LoadedPack::generic(), file: "built-in generic (rules/packs/generic.toml)".into() }
}

/// Record the pack in the evidence log and say which one is in force.
pub fn install(app: &App, i: Installed) {
    let p = &i.pack.pack.pack;
    eprintln!("hse pack: {} {} ({}, {:?}) sha256 {} from {}", p.id, p.version, p.client, p.status, i.pack.sha256, i.file);
    if p.status == PackStatus::Draft {
        eprintln!("hse pack {} is a DRAFT: its values are not approved for decisions", p.id);
    }
    app.evidence.camera_event("site", "hse-pack-deployed", summary(&i));
    let _ = app.hse.set(i);
}

pub fn summary(i: &Installed) -> Value {
    let p = &i.pack.pack.pack;
    json!({
        "id": p.id, "name": p.name, "version": p.version, "client": p.client, "status": p.status,
        "effective": p.effective, "document": p.document, "approved_by": p.approved_by,
        "sha256": i.pack.sha256, "file": i.file,
    })
}

/// The pack in force (the generic one before `install`).
pub fn current(app: &App) -> &Installed {
    app.hse.get_or_init(generic)
}

/// GET /api/hse/pack: the pack in force, its values, and the provenance of the built-in tables.
pub async fn api_pack(X(app): X<crate::AppRef>) -> Json<Value> {
    let i = current(&app);
    let gaps: Vec<Value> =
        hse_calculators::provenance::gaps().into_iter().map(|(id, m)| json!({"table": id, "missing": m})).collect();
    Json(json!({
        "pack": summary(i),
        "values": i.pack.pack,
        "tables": hse_calculators::provenance::all(),
        "table_gaps": gaps,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_section_is_the_generic_pack() {
        let i = HseSection::default().load().unwrap();
        assert_eq!(i.pack.pack.pack.id, "generic");
        assert_eq!(summary(&i)["status"], "draft");
    }

    #[test]
    fn a_bad_pack_stops_start_up() {
        let dir = std::env::temp_dir().join(format!("vg360-hse-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("bad.toml");
        std::fs::write(&f, hse_calculators::packs::GENERIC_TOML.replace("max_score = 25", "max_score = 24")).unwrap();
        let e = HseSection { pack: Some(f.clone()) }.load().err().unwrap();
        assert!(e.contains("risk_matrix.bands"), "{e}");
        assert!(HseSection { pack: Some(dir.join("missing.toml")) }.load().is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
