//! Reading styles: the measurable profile a take is checked against.

use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Tempo {
    pub syllables_per_sec: f32,
    #[serde(default)]
    pub syllables_per_sec_std: f32,
    #[serde(default = "d_tol")]
    pub tolerance_pct: f32,
    #[serde(default)]
    pub words_per_min: f32,
}
fn d_tol() -> f32 {
    15.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pauses {
    pub between_phrases_max_sec: f32,
    pub inside_phrase_max_sec: f32,
    #[serde(default)]
    pub silence_ratio: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Pitch {
    pub f0_median_hz: f32,
    pub f0_p10_hz: f32,
    pub f0_p90_hz: f32,
    pub range_semitones: f32,
    pub phrase_end_fall_semitones: f32,
    #[serde(default = "d_min_range")]
    pub min_range_semitones: f32,
    /// a statement whose end rises more than this sounds like a question
    #[serde(default = "d_rise")]
    pub max_end_rise_semitones: f32,
}
fn d_rise() -> f32 {
    6.0
}
fn d_min_range() -> f32 {
    5.0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Loudness {
    pub dynamic_range_db: f32,
    #[serde(default = "d_lufs")]
    pub target_lufs: f32,
}
fn d_lufs() -> f32 {
    -14.0
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Timbre {
    #[serde(default)]
    pub spectral_centroid_hz: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Phrasing {
    pub phrase_len_sec_min: f32,
    pub phrase_len_sec_max: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Style {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub language: String,
    pub tempo: Tempo,
    pub pauses: Pauses,
    pub pitch: Pitch,
    pub loudness: Loudness,
    #[serde(default)]
    pub timbre: Timbre,
    pub phrasing: Phrasing,
    /// true for styles that ship inside the app
    #[serde(default)]
    pub builtin: bool,
    /// a reference recording is attached: phrase samples can be played
    #[serde(default)]
    pub has_reference: bool,
}

const DAMMER: &str = include_str!("../../styles/dammer-true-crime.json");
const PRESETS: &str = include_str!("../../styles/builtin.json");

pub fn builtin() -> Vec<Style> {
    let mut out: Vec<Style> = serde_json::from_str::<Style>(DAMMER).into_iter().collect();
    out.extend(serde_json::from_str::<Vec<Style>>(PRESETS).unwrap_or_default());
    out.iter_mut().for_each(|s| s.builtin = true);
    out
}

/// A user style with the same id as a built-in one overrides it.
pub fn user_path(user_dir: &Path, id: &str) -> std::path::PathBuf {
    let safe: String = id.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    user_dir.join(format!("{safe}.json"))
}

pub fn save(user_dir: &Path, s: &Style) -> anyhow::Result<()> {
    std::fs::create_dir_all(user_dir)?;
    let mut s = s.clone();
    s.builtin = false;
    crate::settings::write_atomic(&user_path(user_dir, &s.id), &serde_json::to_vec_pretty(&s)?)
}

pub fn delete(user_dir: &Path, id: &str) -> anyhow::Result<()> {
    let (wav, json) = ref_paths(user_dir, id);
    for p in [user_path(user_dir, id), wav, json] {
        if p.exists() {
            std::fs::remove_file(p)?;
        }
    }
    Ok(())
}

/// The reference recording of a style and the list of its phrases live beside the style.
pub fn ref_paths(user_dir: &Path, id: &str) -> (std::path::PathBuf, std::path::PathBuf) {
    let base = user_path(user_dir, id);
    (base.with_extension("ref.wav"), base.with_extension("ref.json"))
}

pub fn save_reference(user_dir: &Path, id: &str, x: &[f32], sr: u32, bounds: &[(f32, f32)]) -> anyhow::Result<()> {
    std::fs::create_dir_all(user_dir)?;
    let (wav, json) = ref_paths(user_dir, id);
    // 22 kHz mono is plenty for a spoken sample and keeps the file small
    let y = crate::dsp::resample(x, sr, 22_050);
    std::fs::write(&wav, crate::project::wav_bytes(&y, 22_050)?)?;
    crate::settings::write_atomic(&json, &serde_json::to_vec(bounds)?)
}

/// A phrase of the reference about as long as `seconds`, as WAV bytes.
/// `nth` walks through the nearest candidates, so repeated clicks give other samples.
pub fn sample(user_dir: &Path, id: &str, seconds: f32, nth: usize) -> anyhow::Result<Vec<u8>> {
    let (wav, json) = ref_paths(user_dir, id);
    let mut bounds: Vec<(f32, f32)> = serde_json::from_str(&std::fs::read_to_string(json)?)?;
    if bounds.is_empty() {
        return Err(anyhow::anyhow!("у референсі не знайдено фраз"));
    }
    bounds.sort_by(|a, b| ((a.1 - a.0) - seconds).abs().total_cmp(&((b.1 - b.0) - seconds).abs()));
    let (a, b) = bounds[nth % bounds.len().min(4)];
    let (x, sr) = crate::project::read_wav(&wav)?;
    let (ia, ib) = ((((a - 0.05).max(0.0)) * sr as f32) as usize, (((b + 0.1) * sr as f32) as usize).min(x.len()));
    crate::project::wav_bytes(&x[ia.min(ib)..ib], sr)
}

pub fn load_all(user_dir: &Path) -> Vec<Style> {
    let mut out = builtin();
    if let Ok(rd) = std::fs::read_dir(user_dir) {
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("json") {
                continue;
            }
            if let Ok(txt) = std::fs::read_to_string(&p) {
                if p.to_string_lossy().ends_with(".ref.json") {
                    continue;
                }
                if let Ok(mut s) = serde_json::from_str::<Style>(&txt) {
                    s.builtin = false;
                    // a user style with the same id overrides the built-in one
                    out.retain(|o| o.id != s.id);
                    out.push(s);
                }
            }
        }
    }
    for s in out.iter_mut() {
        let (wav, json) = ref_paths(user_dir, &s.id);
        s.has_reference = wav.exists() && json.exists();
    }
    out
}

/// Find a style by ID, or fall back to the first built-in style if missing.
pub fn resolve_or_fallback(user_dir: &Path, id: &str) -> (Style, bool) {
    let all = load_all(user_dir);
    if let Some(s) = all.iter().find(|s| s.id == id).cloned() {
        return (s, false);
    }
    let fallback = all.into_iter().next().unwrap_or_else(|| builtin().into_iter().next().expect("builtin styles"));
    (fallback, true)
}

/// Import a user style from JSON, validate bounds, deduplicate its ID if needed, and save it.
pub fn import_json(user_dir: &Path, raw: &str) -> anyhow::Result<Style> {
    let mut s: Style = serde_json::from_str(raw.trim_start_matches('\u{feff}'))?;
    s.name = s.name.trim().to_string();
    if s.name.is_empty() {
        return Err(anyhow::anyhow!("у стилі немає назви"));
    }
    if !s.tempo.syllables_per_sec.is_finite()
        || s.tempo.syllables_per_sec <= 0.5
        || !s.phrasing.phrase_len_sec_min.is_finite()
        || !s.phrasing.phrase_len_sec_max.is_finite()
        || s.phrasing.phrase_len_sec_max < s.phrasing.phrase_len_sec_min
    {
        return Err(anyhow::anyhow!("некоректні параметри стилю"));
    }
    let existing = load_all(user_dir);
    let mut base_id = crate::stylegen::slug(if s.id.trim().is_empty() { &s.name } else { &s.id });
    if base_id.is_empty() {
        base_id = "style".into();
    }
    let mut id = base_id.clone();
    let mut n = 2usize;
    while existing.iter().any(|x| x.id == id) {
        id = format!("{base_id}-{n}");
        n += 1;
    }
    s.id = id;
    s.builtin = false;
    s.has_reference = false;
    if s.source.trim().is_empty() {
        s.source = "імпортовано з JSON".into();
    }
    save(user_dir, &s)?;
    Ok(s)
}

#[cfg(test)]
mod tests {
    #[test]
    fn thirty_one_builtin_styles() {
        let all = super::builtin();
        assert_eq!(all.len(), 31);
        assert!(all.iter().all(|s| s.tempo.syllables_per_sec > 2.0 && s.pitch.f0_p90_hz > s.pitch.f0_p10_hz));
    }

    #[test]
    fn resolve_or_fallback_returns_builtin_when_missing() {
        let dir = std::env::temp_dir().join(format!("voxtake-style-fallback-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let (st, fell_back) = super::resolve_or_fallback(&dir, "nonexistent-style-xyz");
        assert!(fell_back);
        assert_eq!(st.id, "dammer-true-crime");
        let (_, fell_back2) = super::resolve_or_fallback(&dir, "dammer-true-crime");
        assert!(!fell_back2);
    }

    #[test]
    fn import_json_validates_and_saves() {
        let dir = std::env::temp_dir().join(format!("voxtake-style-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut st = super::builtin().into_iter().next().unwrap();
        st.name = "Імпортований стиль".into();
        let raw = serde_json::to_string(&st).unwrap();
        let imported = super::import_json(&dir, &raw).unwrap();
        assert_ne!(imported.id, st.id);
        assert!(!imported.builtin);
        assert!(super::user_path(&dir, &imported.id).exists());
        assert!(super::import_json(&dir, "{}").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
