//! Audition and rescue short excerpts from VoxTake's 16-bit mono safety copies.
//! A multi-hour session only needs a header read, then a seek into one window.

use crate::project::{self, Project, TakeMeta};
use crate::take::{Metrics, Verdict};
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use std::io::BufReader;
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Segment {
    pub file: String,
    pub start: f64,
    pub end: f64,
}

#[derive(Debug, Serialize)]
pub struct Recording {
    file: String,
    seconds: f64,
    sample_rate: u32,
}

type Reader = hound::WavReader<BufReader<std::fs::File>>;

fn reader(dir: &Path, file: &str) -> Result<Reader> {
    ensure!(project::session_filename(file), "Невідома назва резервного запису");
    let raw = dir.join("raw");
    let path = raw.join(file);
    ensure!(!raw.is_symlink() && !path.is_symlink() && path.is_file(), "Резервний запис недоступний");
    let input = hound::WavReader::open(path)?;
    let spec = input.spec();
    ensure!(spec.channels == 1 && spec.bits_per_sample == 16 && spec.sample_format == hound::SampleFormat::Int
        && (8000..=192000).contains(&spec.sample_rate), "Непідтримуваний формат резервного запису");
    Ok(input)
}

pub fn list(dir: &Path) -> Result<Vec<Recording>> {
    let raw = dir.join("raw");
    if !raw.try_exists()? { return Ok(Vec::new()); }
    ensure!(!raw.is_symlink(), "Невідома папка резервних записів");
    let mut items = Vec::new();
    for file in std::fs::read_dir(raw)?.flatten() {
        let Some(file) = file.file_name().to_str().map(str::to_owned) else { continue };
        let Ok(input) = reader(dir, &file) else { continue };
        let sample_rate = input.spec().sample_rate;
        let seconds = f64::from(input.duration()) / f64::from(sample_rate);
        if seconds >= 0.05 {
            items.push(Recording { file, seconds, sample_rate });
        }
    }
    items.sort_by(|a, b| b.file.cmp(&a.file));
    Ok(items)
}

impl Segment {
    pub fn read(&self, dir: &Path) -> Result<(Vec<f32>, u32)> {
        let mut input = reader(dir, &self.file)?;
        let sr = input.spec().sample_rate;
        let rate = f64::from(sr);
        let duration = f64::from(input.duration()) / rate;
        ensure!(self.start.is_finite() && self.end.is_finite() && self.start >= 0. && self.end <= duration + 0.0001
            && (0.049999..=60.0001).contains(&(self.end - self.start)), "Вибери від 0,05 до 60 секунд у межах запису");
        let from = (self.start * rate).round() as u32;
        let to = ((self.end * rate).round() as u32).min(input.duration());
        ensure!(to > from, "Вибрана ділянка порожня");
        input.seek(from)?;
        let n = (to - from) as usize;
        let samples = input.samples::<i16>().take(n)
            .map(|s| s.map(|x| f32::from(x) / 32768.))
            .collect::<Result<Vec<_>, _>>()?;
        ensure!(samples.len() == n, "Резервна копія обривається. Вибери коротший фрагмент");
        Ok((samples, sr))
    }
}

/// A manual recovery can fill an empty phrase, but never silently override
/// an already selected or scored take. It is independent of the raw file.
pub fn add_take(pr: &mut Project, phrase: usize, expected: &str, segment: Segment, clip: &[f32], rate: u32) -> Result<()> {
    ensure!(pr.phrases.get(phrase).is_some_and(|p| p.text == expected), "Фраза змінилася. Вибери її ще раз");
    let id = pr.next_take_id(phrase, 0);
    let meta = TakeMeta {
        file: format!("{id}-s0.wav"),
        id,
        phrase,
        good: true,
        missing: false,
        previous_text: None,
        edit: None,
        origin: Some(project::ClipOrigin { session: segment.file.clone(), start: segment.start }),
        recovered: Some(segment),
        forced: false,
        verdict: Verdict { good: true, ..Default::default() },
        metrics: Metrics {
            speech_end: clip.len() as f32 / rate as f32,
            peak_db: crate::dsp::db(crate::dsp::peak(clip)),
            ..Default::default()
        },
        cuts: Vec::new(),
        heard: String::new(),
        created: chrono::Local::now().to_rfc3339(),
    };
    let path = pr.take_path(&meta);
    let mut next = pr.clone();
    if pr.best_take(phrase).is_none() {
        next.final_file = None;
        next.final_srt = None;
    }
    next.takes.push(meta);
    project::write_wav(&path, clip, rate)?;
    if let Err(e) = pr.commit(next) {
        return Err(anyhow::anyhow!("Не вдалося зберегти зміни. Фрагмент збережено у {}. {e}", path.display()));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recovery_reads_only_the_requested_range_and_keeps_source_intact() {
        let root = tempfile::tempdir().unwrap();
        let text = "Збережена фраза.";
        let mut p = Project::create(root.path(), "Recovery", text.into(), "natural-voice".into(), "uk".into(),
            crate::text::split(text, 5., 1., 8.)).unwrap();
        let file = "session-20240101-123456-000000000.wav".to_owned();
        let raw = p.dir.join("raw").join(&file);
        let mut writer = hound::WavWriter::create(&raw, hound::WavSpec {
            channels: 1, sample_rate: 16000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int,
        }).unwrap();
        for i in 0..16000 {
            writer.write_sample(if (4000..12000).contains(&i) { 4096i16 } else { 0i16 }).unwrap();
        }
        writer.finalize().unwrap();
        let untouched = std::fs::read(&raw).unwrap();
        std::fs::copy(&raw, p.dir.join("raw/session-not-mine.wav")).unwrap();
        std::fs::write(p.dir.join("raw/session-20230101-114455.wav"), b"broken").unwrap();
        let items = list(&p.dir).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].seconds, 1.);
        let segment = Segment { file, start: 0.25, end: 0.75 };
        for bad in [
            Segment { file: "../session-20240101-123456.wav".into(), ..segment.clone() },
            Segment { start: -0.5, ..segment.clone() },
            Segment { end: 0.251, ..segment.clone() },
            Segment { end: 61., ..segment.clone() },
        ] { assert!(bad.read(&p.dir).is_err()); }
        let (clip, sr) = segment.read(&p.dir).unwrap();
        assert_eq!(clip.len(), 8000);
        assert!(clip.iter().all(|v| *v == 0.125));
        assert!(add_take(&mut p, 0, "інша фраза", segment.clone(), &clip, sr).is_err());
        assert_eq!(p.takes.len(), 0);
        add_take(&mut p, 0, text, segment.clone(), &clip, sr).unwrap();
        let mut p = Project::open(&p.dir).unwrap();
        assert_eq!(p.covered(), 1);
        assert_eq!(p.summary().avg_score, None);
        let id = p.best_take(0).unwrap().id.clone();
        assert_eq!(p.takes[0].recovered.as_ref().unwrap().start, 0.25);
        p.set_good(&id, true, true).unwrap();
        add_take(&mut p, 0, text, segment, &clip, sr).unwrap();
        assert_eq!(p.best_take(0).unwrap().id, id);
        assert_eq!(untouched, std::fs::read(&raw).unwrap());
        std::fs::remove_file(raw).unwrap();
        assert_eq!(crate::export::render_take(&p, &p.takes[0]).unwrap().0.len(), 8000);
    }
}
