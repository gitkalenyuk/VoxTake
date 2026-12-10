//! Glue the best take of every phrase into final.wav, processed for the style.

use crate::dsp;
use crate::project::{Project, read_wav, write_wav};
use crate::settings::ExportOpts;
use crate::style::Style;
use anyhow::{Result, anyhow};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct ExportResult {
    pub path: String,
    pub srt_path: Option<String>,
    pub seconds: f32,
    pub lufs: Option<f32>,
    pub peak_db: f32,
    /// phrases without a good take (left out)
    pub missing: Vec<usize>,
    /// what was done to the sound, for the report in the UI
    pub steps: Vec<String>,
}

fn fmt_srt_time(sec: f32) -> String {
    let ms_total = (sec.max(0.0) * 1000.0).round() as u64;
    let ms = ms_total % 1000;
    let s_total = ms_total / 1000;
    let s = s_total % 60;
    let m = (s_total / 60) % 60;
    let h = s_total / 3600;
    format!("{h:02}:{m:02}:{s:02},{ms:03}")
}

pub fn format_srt(cues: &[(f32, f32, String)]) -> String {
    let mut out = String::new();
    for (i, (a, b, text)) in cues.iter().enumerate() {
        let end = (*b).max(*a + 0.1);
        out.push_str(&format!("{}\n{} --> {}\n{}\n\n", i + 1, fmt_srt_time(*a), fmt_srt_time(end), text.trim()));
    }
    out
}

/// A take the way it goes into the final: trimmed to the speech, repeats cut out.
pub fn render_take(project: &Project, t: &crate::project::TakeMeta) -> Result<(Vec<f32>, u32)> {
    let (x, sr) = read_wav(&project.take_path(t))?;
    let total = x.len() as f32 / sr as f32;
    let a = (t.metrics.speech_start - 0.01).max(0.0);
    let b = (t.metrics.speech_end + 0.02).min(total);
    let mut cuts = t.cuts.clone();
    cuts.push((0.0, a));
    cuts.push((b, total));
    Ok((dsp::apply_cuts(&x, sr, &cuts), sr))
}

pub fn export(project: &Project, style: &Style, opts: &ExportOpts) -> Result<ExportResult> {
    let mut pieces: Vec<(Vec<f32>, String)> = Vec::new();
    let mut missing = Vec::new();
    let mut steps = Vec::new();
    let mut rate = 0u32;
    let mut repeats = 0;
    for i in 0..project.phrases.len() {
        let Some(t) = project.best_take(i) else {
            missing.push(i);
            continue;
        };
        let (y, sr) = render_take(project, t)?;
        if rate == 0 {
            rate = sr;
        }
        let y = if sr != rate { dsp::resample(&y, sr, rate) } else { y };
        repeats += t.cuts.len();
        let y = if opts.cut_pauses || opts.debreath {
            dsp::tidy_pauses(&y, rate, opts.cut_pauses.then_some(style.pauses.inside_phrase_max_sec.max(0.12)), opts.debreath)
        } else {
            y
        };
        pieces.push((y, project.phrases[i].text.clone()));
    }
    if pieces.is_empty() {
        return Err(anyhow!("немає жодного хорошого дубля"));
    }
    if repeats > 0 {
        steps.push(format!("вирізано повторів: {repeats}"));
    }
    if opts.cut_pauses {
        steps.push(format!(
            "паузи до {:.2} с / між фразами {:.2} с",
            style.pauses.inside_phrase_max_sec, style.pauses.between_phrases_max_sec
        ));
    }
    if opts.debreath {
        steps.push("вдихи прибрано".into());
    }
    // the gap between phrases the style keeps
    let gap_sec = if opts.cut_pauses {
        (style.pauses.between_phrases_max_sec * 0.5).clamp(0.04, 0.6)
    } else {
        style.pauses.between_phrases_max_sec.clamp(0.15, 1.0)
    };
    let gap = vec![0.0f32; (rate as f32 * gap_sec) as usize];
    let xf = (rate as f32 * 0.006) as usize;
    let mut seq: Vec<&[f32]> = Vec::new();
    let mut cues: Vec<(f32, f32, String)> = Vec::with_capacity(pieces.len());
    let mut cur_len = 0usize;
    for (i, (p, text)) in pieces.iter().enumerate() {
        if i > 0 {
            let n = xf.min(cur_len).min(gap.len());
            cur_len = cur_len - n + gap.len();
            seq.push(&gap);
        }
        let n = if cur_len == 0 { 0 } else { xf.min(cur_len).min(p.len()) };
        let start = cur_len - n;
        cur_len = start + p.len();
        cues.push((start as f32 / rate as f32, cur_len as f32 / rate as f32, text.clone()));
        seq.push(p);
    }
    let mut y = dsp::join(&seq, xf);
    if opts.highpass {
        dsp::highpass(&mut y, rate, 80.0);
        steps.push("фільтр 80 Гц".into());
    }
    if opts.denoise {
        y = dsp::denoise(&y, rate);
        steps.push("шумодав".into());
    }
    if opts.eq {
        let g = dsp::match_tone(&mut y, rate, style.timbre.spectral_centroid_hz);
        if g != 0.0 {
            steps.push(format!("тембр {}{:.1} дБ на верхах", if g > 0.0 { "+" } else { "" }, g));
        }
    }
    if opts.compress {
        dsp::compress(&mut y, rate, style.loudness.dynamic_range_db);
        steps.push("компресія".into());
    }
    if opts.normalize {
        let target_lufs = opts.target_lufs_override.unwrap_or(style.loudness.target_lufs);
        dsp::loudness_normalize(&mut y, rate, target_lufs);
        steps.push(format!("{target_lufs:.1} LUFS"));
    } else {
        dsp::limit(&mut y);
    }

    let lufs = dsp::integrated_lufs(&y, rate);
    let peak_db = dsp::db(dsp::peak(&y));
    let path = project.dir.join("final.wav");
    write_wav(&path, &y, rate)?;

    let srt_path = if opts.write_srt && !cues.is_empty() {
        let srt_file = project.dir.join("final.srt");
        crate::settings::write_atomic(&srt_file, format_srt(&cues).as_bytes())?;
        steps.push("субтитри SRT".into());
        Some(srt_file.to_string_lossy().into())
    } else {
        None
    };

    Ok(ExportResult {
        path: path.to_string_lossy().into(),
        srt_path,
        seconds: y.len() as f32 / rate as f32,
        lufs,
        peak_db,
        missing,
        steps,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_srt_outputs_valid_subrip() {
        let cues = vec![(0.0, 1.25, "Перша фраза.".into()), (1.5, 3.75, "Друга фраза.".into())];
        let srt = format_srt(&cues);
        assert!(srt.contains("1\n00:00:00,000 --> 00:00:01,250\nПерша фраза."));
        assert!(srt.contains("2\n00:00:01,500 --> 00:00:03,750\nДруга фраза."));
    }

    #[test]
    fn export_creates_wav_and_srt_with_metrics() {
        let dir = std::env::temp_dir().join(format!("voxtake-export-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let phrases = crate::text::phrases_from_texts(&["Перша фраза.".into(), "Друга фраза.".into()], 5.0);
        let mut p = Project::create(&dir, "exp", "Перша фраза. Друга фраза.".into(), "dammer-true-crime".into(), "uk".into(), phrases).unwrap();
        let sr = 16_000u32;
        let tone: Vec<f32> = (0..sr).map(|i| (2.0 * std::f32::consts::PI * 220.0 * i as f32 / sr as f32).sin() * 0.25).collect();
        for ph in 0..2 {
            let id = format!("p{:03}-t01", ph + 1);
            let t = crate::project::TakeMeta {
                id: id.clone(),
                phrase: ph,
                file: format!("{id}-s90.wav"),
                good: true,
                forced: false,
                verdict: crate::take::Verdict { score: 90, good: true, reasons: vec![], parts: Default::default() },
                metrics: crate::take::Metrics { speech_start: 0.05, speech_end: 0.95, ..Default::default() },
                cuts: vec![],
                heard: String::new(),
                created: String::new(),
            };
            write_wav(&p.take_path(&t), &tone, sr).unwrap();
            p.takes.push(t);
        }
        let st = crate::style::builtin().into_iter().next().unwrap();
        let opts = ExportOpts::default();
        let res = export(&p, &st, &opts).unwrap();
        assert!(std::path::Path::new(&res.path).exists());
        assert!(res.srt_path.as_deref().map(std::path::Path::new).is_some_and(|x| x.exists()));
        assert!(res.lufs.is_some());
        assert!(res.peak_db <= -0.9);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
