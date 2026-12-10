//! Project folder: project.json, takes/, trash/, raw/, final.wav

use crate::settings::write_atomic;
use crate::take::{Metrics, Verdict};
use crate::text::Phrase;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TakeMeta {
    pub id: String,
    pub phrase: usize,
    /// file name inside takes/ or trash/
    pub file: String,
    pub good: bool,
    /// chosen by the user (hotkey or take editor)
    pub forced: bool,
    pub verdict: Verdict,
    pub metrics: Metrics,
    /// repeated readings to remove, seconds inside the take
    pub cuts: Vec<(f32, f32)>,
    pub heard: String,
    pub created: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub name: String,
    pub dir: PathBuf,
    pub text: String,
    pub style_id: String,
    pub language: String,
    pub phrases: Vec<Phrase>,
    pub takes: Vec<TakeMeta>,
    pub created: String,
    #[serde(default)]
    pub final_file: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ProjectSummary {
    pub name: String,
    pub dir: PathBuf,
    pub phrases: usize,
    pub covered: usize,
    pub created: String,
    pub has_final: bool,
    pub style_id: String,
    pub language: String,
    pub takes_count: usize,
    pub avg_score: Option<u32>,
}

pub fn sanitize(name: &str) -> String {
    let s: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == ' ' || c == '-' || c == '_' { c } else { '_' })
        .collect();
    let s = s.trim().to_string();
    if s.is_empty() { "project".into() } else { s.chars().take(60).collect() }
}

impl Project {
    pub fn create(root: &Path, name: &str, text: String, style_id: String, language: String, phrases: Vec<Phrase>) -> Result<Self> {
        let base = sanitize(name);
        let mut dir = root.join(&base);
        let mut n = 2;
        while dir.exists() {
            dir = root.join(format!("{base} {n}"));
            n += 1;
        }
        for sub in ["takes", "trash", "raw"] {
            std::fs::create_dir_all(dir.join(sub))?;
        }
        let p = Project {
            name: name.trim().to_string(),
            dir,
            text,
            style_id,
            language,
            phrases,
            takes: vec![],
            created: chrono::Local::now().to_rfc3339(),
            final_file: None,
        };
        p.save()?;
        Ok(p)
    }

    pub fn open(dir: &Path) -> Result<Self> {
        let mut p: Project = serde_json::from_str(&std::fs::read_to_string(dir.join("project.json"))?)?;
        p.dir = dir.to_path_buf();
        p.phrases.iter_mut().for_each(crate::text::refresh_marks);
        for sub in ["takes", "trash", "raw"] {
            std::fs::create_dir_all(p.dir.join(sub))?;
        }
        Ok(p)
    }

    pub fn save(&self) -> Result<()> {
        write_atomic(&self.dir.join("project.json"), &serde_json::to_vec_pretty(self)?)
    }

    pub fn take_path(&self, t: &TakeMeta) -> PathBuf {
        self.dir.join(if t.good { "takes" } else { "trash" }).join(&t.file)
    }

    /// Move a take between takes/ and trash/ when its verdict changes.
    pub fn set_good(&mut self, id: &str, good: bool, forced: bool) -> Result<()> {
        let Some(i) = self.takes.iter().position(|t| t.id == id) else { return Ok(()) };
        let from = self.take_path(&self.takes[i]);
        self.takes[i].good = good;
        self.takes[i].forced = forced;
        let to = self.take_path(&self.takes[i]);
        if from != to && from.exists() {
            std::fs::rename(&from, &to)?;
        }
        if forced {
            // one forced take per phrase
            let ph = self.takes[i].phrase;
            for (j, t) in self.takes.iter_mut().enumerate() {
                if j != i && t.phrase == ph {
                    t.forced = false;
                }
            }
        }
        self.save()
    }

    /// The take export uses for a phrase: forced, else the best good one.
    pub fn best_take(&self, phrase: usize) -> Option<&TakeMeta> {
        let ts = self.takes.iter().filter(|t| t.phrase == phrase && t.good);
        let forced = self.takes.iter().find(|t| t.phrase == phrase && t.forced && t.good);
        forced.or_else(|| ts.max_by_key(|t| t.verdict.score))
    }

    /// Remove one take and its file for good.
    pub fn delete_take(&mut self, id: &str) -> Result<()> {
        if let Some(i) = self.takes.iter().position(|t| t.id == id) {
            let path = self.take_path(&self.takes[i]);
            if path.exists() {
                std::fs::remove_file(path)?;
            }
            self.takes.remove(i);
            self.save()?;
        }
        Ok(())
    }

    pub fn covered(&self) -> usize {
        (0..self.phrases.len()).filter(|&i| self.best_take(i).is_some()).count()
    }

    /// Next monotonic take ID for `phrase`, never colliding even after deletions.
    pub fn next_take_id(&self, phrase: usize) -> String {
        let max_n = self
            .takes
            .iter()
            .filter(|t| t.phrase == phrase)
            .filter_map(|t| t.id.rsplit_once("-t").and_then(|(_, n)| n.parse::<usize>().ok()))
            .max()
            .unwrap_or(0);
        format!("p{:03}-t{:02}", phrase + 1, max_n + 1)
    }

    fn rebuild_text(&mut self) {
        self.text = self.phrases.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join(" ");
    }

    pub fn update_phrase(&mut self, idx: usize, text: &str, rate: f32) -> Result<()> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err(anyhow::anyhow!("текст фрази не може бути порожнім"));
        }
        if idx >= self.phrases.len() {
            return Err(anyhow::anyhow!("фразу не знайдено"));
        }
        self.phrases[idx] = crate::text::phrase_from_text(trimmed, idx, rate);
        self.rebuild_text();
        self.save()
    }

    pub fn insert_phrase(&mut self, after_idx: usize, text: &str, rate: f32) -> Result<usize> {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err(anyhow::anyhow!("текст фрази не може бути порожнім"));
        }
        let pos = (after_idx + 1).min(self.phrases.len());
        self.phrases.insert(pos, crate::text::phrase_from_text(trimmed, pos, rate));
        for (i, p) in self.phrases.iter_mut().enumerate() {
            p.idx = i;
        }
        for t in &mut self.takes {
            if t.phrase >= pos {
                t.phrase += 1;
            }
        }
        self.rebuild_text();
        self.save()?;
        Ok(pos)
    }

    pub fn delete_phrase(&mut self, idx: usize) -> Result<()> {
        if self.phrases.len() <= 1 {
            return Err(anyhow::anyhow!("у проєкті має залишитись хоча б одна фраза"));
        }
        if idx >= self.phrases.len() {
            return Err(anyhow::anyhow!("фразу не знайдено"));
        }
        let mut keep = Vec::with_capacity(self.takes.len());
        for mut t in self.takes.drain(..) {
            if t.phrase == idx {
                let path = self.dir.join(if t.good { "takes" } else { "trash" }).join(&t.file);
                if path.exists() {
                    let _ = std::fs::remove_file(path);
                }
            } else {
                if t.phrase > idx {
                    t.phrase -= 1;
                }
                keep.push(t);
            }
        }
        self.takes = keep;
        self.phrases.remove(idx);
        for (i, p) in self.phrases.iter_mut().enumerate() {
            p.idx = i;
        }
        self.rebuild_text();
        self.save()
    }

    pub fn recalc_timing(&mut self, rate: f32) {
        let rate = rate.max(1.0);
        for p in &mut self.phrases {
            p.est_sec = p.syllables as f32 / rate;
        }
    }

    pub fn empty_trash(&mut self) -> Result<usize> {
        let mut removed = 0usize;
        let mut keep = Vec::with_capacity(self.takes.len());
        for t in self.takes.drain(..) {
            if t.good {
                keep.push(t);
            } else {
                let path = self.dir.join("trash").join(&t.file);
                if path.exists() {
                    let _ = std::fs::remove_file(path);
                }
                removed += 1;
            }
        }
        self.takes = keep;
        self.save()?;
        Ok(removed)
    }

    pub fn rename(&mut self, name: &str) -> Result<()> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(anyhow::anyhow!("назва не може бути порожньою"));
        }
        self.name = trimmed.to_string();
        self.save()
    }

    pub fn summary(&self) -> ProjectSummary {
        let best_scores: Vec<u32> = (0..self.phrases.len()).filter_map(|i| self.best_take(i).map(|t| t.verdict.score)).collect();
        let covered = best_scores.len();
        let avg_score = if covered > 0 {
            Some((best_scores.iter().sum::<u32>() as f32 / covered as f32).round() as u32)
        } else {
            None
        };
        ProjectSummary {
            name: self.name.clone(),
            dir: self.dir.clone(),
            phrases: self.phrases.len(),
            covered,
            created: self.created.clone(),
            has_final: self.final_file.is_some(),
            style_id: self.style_id.clone(),
            language: self.language.clone(),
            takes_count: self.takes.len(),
            avg_score,
        }
    }
}

pub fn list(root: &Path) -> Vec<ProjectSummary> {
    let mut out: Vec<ProjectSummary> = std::fs::read_dir(root)
        .map(|rd| rd.flatten().filter_map(|e| Project::open(&e.path()).ok()).map(|p| p.summary()).collect())
        .unwrap_or_default();
    out.sort_by(|a, b| b.created.cmp(&a.created));
    out
}

/// Delete trashed takes and raw session copies older than `days` in every project.
pub fn clean_trash(root: &Path, days: u32) {
    let limit = std::time::Duration::from_secs(days as u64 * 86_400);
    let Ok(rd) = std::fs::read_dir(root) else { return };
    for e in rd.flatten() {
        let dir = e.path();
        if !dir.join("project.json").exists() {
            continue;
        }
        let mut removed: Vec<String> = Vec::new();
        for sub in ["trash", "raw"] {
            let Ok(files) = std::fs::read_dir(dir.join(sub)) else { continue };
            for f in files.flatten() {
                let old = f.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).map(|age| age > limit).unwrap_or(false);
                if old && std::fs::remove_file(f.path()).is_ok() && sub == "trash" {
                    removed.push(f.file_name().to_string_lossy().to_string());
                }
            }
        }
        // forget the takes whose files are gone
        if !removed.is_empty()
            && let Ok(mut p) = Project::open(&dir)
        {
            p.takes.retain(|t| t.good || !removed.contains(&t.file));
            let _ = p.save();
        }
    }
}

/// Delete a whole project folder. Only a folder that really is a project inside `root`.
pub fn delete_project(root: &Path, dir: &Path) -> Result<()> {
    let root = root.canonicalize()?;
    let dir = dir.canonicalize()?;
    if dir.parent() != Some(root.as_path()) || !dir.join("project.json").exists() {
        return Err(anyhow::anyhow!("це не папка проєкту VoxTake"));
    }
    std::fs::remove_dir_all(dir)?;
    Ok(())
}

/// A 16-bit mono WAV in memory, for playback in the UI.
pub fn wav_bytes(x: &[f32], sr: u32) -> Result<Vec<u8>> {
    let mut cur = std::io::Cursor::new(Vec::with_capacity(x.len() * 2 + 44));
    {
        let spec = hound::WavSpec { channels: 1, sample_rate: sr, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::new(&mut cur, spec)?;
        for s in x {
            w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16)?;
        }
        w.finalize()?;
    }
    Ok(cur.into_inner())
}

pub fn write_wav(path: &Path, x: &[f32], sr: u32) -> Result<()> {
    let spec = hound::WavSpec { channels: 1, sample_rate: sr, bits_per_sample: 24, sample_format: hound::SampleFormat::Int };
    let mut w = hound::WavWriter::create(path, spec)?;
    for s in x {
        w.write_sample((s.clamp(-1.0, 1.0) * 8_388_607.0) as i32)?;
    }
    w.finalize()?;
    Ok(())
}

pub fn read_wav(path: &Path) -> Result<(Vec<f32>, u32)> {
    let mut r = hound::WavReader::open(path)?;
    let spec = r.spec();
    let ch = spec.channels as usize;
    let data: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => r.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let scale = (1i64 << (spec.bits_per_sample - 1)) as f32;
            r.samples::<i32>().map(|s| s.map(|v| v as f32 / scale)).collect::<Result<_, _>>()?
        }
    };
    let mono = data.chunks(ch).map(|c| c.iter().sum::<f32>() / ch as f32).collect();
    Ok((mono, spec.sample_rate))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk_take(id: &str, phrase: usize, good: bool, score: u32) -> TakeMeta {
        TakeMeta {
            id: id.into(),
            phrase,
            file: format!("{id}.wav"),
            good,
            forced: false,
            verdict: Verdict { score, good, reasons: vec![], parts: Default::default() },
            metrics: Metrics::default(),
            cuts: vec![],
            heard: String::new(),
            created: String::new(),
        }
    }

    #[test]
    fn next_take_id_does_not_collide_after_delete() {
        let dir = std::env::temp_dir().join(format!("voxtake-proj-id-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let phrases = crate::text::phrases_from_texts(&["Перша.".into(), "Друга.".into()], 5.0);
        let mut p = Project::create(&dir, "test", "Перша. Друга.".into(), "dammer-true-crime".into(), "uk".into(), phrases).unwrap();
        p.takes.push(mk_take("p001-t01", 0, false, 40));
        p.takes.push(mk_take("p001-t02", 0, true, 85));
        p.delete_take("p001-t01").unwrap();
        assert_eq!(p.next_take_id(0), "p001-t03");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn phrase_crud_updates_take_indices() {
        let dir = std::env::temp_dir().join(format!("voxtake-proj-crud-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let phrases = crate::text::phrases_from_texts(&["Перша.".into(), "Друга.".into()], 5.0);
        let mut p = Project::create(&dir, "test", "Перша. Друга.".into(), "dammer-true-crime".into(), "uk".into(), phrases).unwrap();
        p.takes.push(mk_take("p002-t01", 1, true, 90));
        let pos = p.insert_phrase(0, "Вставка.", 5.0).unwrap();
        assert_eq!(pos, 1);
        assert_eq!(p.phrases.len(), 3);
        assert_eq!(p.takes[0].phrase, 2);
        p.update_phrase(1, "Оновлена вставка.", 5.0).unwrap();
        assert_eq!(p.phrases[1].text, "Оновлена вставка.");
        p.delete_phrase(1).unwrap();
        assert_eq!(p.phrases.len(), 2);
        assert_eq!(p.takes[0].phrase, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_trash_removes_only_bad_takes() {
        let dir = std::env::temp_dir().join(format!("voxtake-proj-trash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let phrases = crate::text::phrases_from_texts(&["Перша.".into()], 5.0);
        let mut p = Project::create(&dir, "test", "Перша.".into(), "dammer-true-crime".into(), "uk".into(), phrases).unwrap();
        let good = mk_take("p001-t01", 0, true, 90);
        let bad = mk_take("p001-t02", 0, false, 30);
        std::fs::write(p.take_path(&good), b"ok").unwrap();
        std::fs::write(p.take_path(&bad), b"bad").unwrap();
        p.takes.push(good.clone());
        p.takes.push(bad.clone());
        let removed = p.empty_trash().unwrap();
        assert_eq!(removed, 1);
        assert_eq!(p.takes.len(), 1);
        assert!(p.take_path(&good).exists());
        assert!(!p.take_path(&bad).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
