//! Glue the best take of every phrase into final.wav, processed for the style.

use crate::dsp;
use crate::project::{ClipEdit, Project, TakeMeta, read_wav, prepare_wav_with_progress};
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

/// Keep one cue per phrase. Break at a word boundary near the middle,
/// preferring punctuation and keeping short connectors with the next word.
fn subtitle_lines(text: &str) -> String {
    let words: Vec<_> = text.split_whitespace().collect();
    let length = words.iter().map(|w| w.chars().count()).sum::<usize>() + words.len().saturating_sub(1);
    if length <= 42 || words.len() < 2 { return words.join(" "); }
    let mut left = 0;
    let mut best = (usize::MAX, 1);
    for (i, word) in words.iter().take(words.len() - 1).enumerate() {
        let n = word.chars().count();
        left += n + usize::from(i > 0);
        let right = length - left - 1;
        let punctuation = word.ends_with([',', '.', ':', '!', '?', '…', '—', ';']);
        let penalty = if punctuation { 0 } else if n < 3 { 12 } else { 5 };
        let cost = left.abs_diff(right) + penalty + left.max(right).saturating_sub(42) * 2;
        if cost < best.0 { best = (cost, i + 1); }
    }
    let (a, b) = words.split_at(best.1);
    format!("{}\n{}", a.join(" "), b.join(" "))
}

pub fn format_srt(cues: &[(f32, f32, String)]) -> String {
    let mut out = String::new();
    for (i, (a, b, text)) in cues.iter().enumerate() {
        let end = (*b).max(*a + 0.001);
        let line = subtitle_lines(text);
        out.push_str(&format!("{}\n{} --> {}\n{}\n\n", i + 1, fmt_srt_time(*a), fmt_srt_time(end), line));
    }
    out
}

/// A take the way it goes into the final: trimmed to the speech, repeats cut out.
#[cfg(test)]
pub fn render_take(project: &Project, t: &crate::project::TakeMeta) -> Result<(Vec<f32>, u32)> {
    render_file(&project.take_path(t), t)
}

pub fn render_file(path: &std::path::Path, t: &crate::project::TakeMeta) -> Result<(Vec<f32>, u32)> {
    let (mut clip, sr, _) = render_clip(path, t)?;
    dsp::fade_file_edges(&mut clip, sr);
    Ok((clip, sr))
}

fn render_clip(path: &std::path::Path, t: &TakeMeta) -> Result<(Vec<f32>, u32, ClipEdit)> {
    let (x, sr) = read_wav(path)?;
    let total = x.len() as f32 / sr as f32;
    let edit = t.active_edit(total);
    if t.edit.is_some() {
        edit.validate(total, &t.cuts)?;
    }
    let mut cuts = if edit.cut_repeats { t.cuts.clone() } else { vec![] };
    cuts.push((0.0, edit.start));
    cuts.push((edit.end, total));
    Ok((dsp::apply_cuts(&x, sr, &cuts), sr, edit))
}

/// Keep the speaker's own rhythm between neighbouring clips. A new session,
/// a different take order or a long break is an edit rather than a speech gap.
fn recorded_gap(prev: (&TakeMeta, ClipEdit), next: (&TakeMeta, ClipEdit), max: Option<f32>) -> Option<f32> {
    if prev.0.phrase + 1 != next.0.phrase { return None; }
    let a = prev.0.origin.as_ref()?;
    let b = next.0.origin.as_ref()?;
    if a.session.is_empty() || a.session != b.session { return None; }
    let gap = b.start + f64::from(next.1.start) - a.start - f64::from(prev.1.end);
    if !(-0.08..=5.).contains(&gap) { return None; }
    Some((gap.max(0.) as f32).min(max.unwrap_or(f32::INFINITY)))
}

#[cfg(test)]
pub fn export(project: &Project, style: &Style, opts: &ExportOpts) -> Result<ExportResult> {
    export_with_progress(project, style, opts, |_, _| Ok(()))
}

pub const PUBLISH: u8 = 99;

pub fn export_with_progress(
    project: &Project, style: &Style, opts: &ExportOpts,
    mut progress: impl FnMut(u8, &str) -> Result<()>,
) -> Result<ExportResult> {
    let mut y: Vec<f32> = Vec::new();
    let mut cues = Vec::new();
    let mut missing = Vec::new();
    let mut steps = Vec::new();
    let mut rate = 0u32;
    let mut repeats = 0;
    let gap_sec = if opts.cut_pauses {
        (style.pauses.between_phrases_max_sec * 0.5).clamp(0.04, 0.6)
    } else {
        style.pauses.between_phrases_max_sec.clamp(0.15, 1.0)
    };
    let mut gap = Vec::new();
    let mut previous = None;
    let mut measured_joins = 0;
    let total = project.phrases.len();
    for (i, chosen) in project.best_takes().into_iter().enumerate() {
        progress((i * 38 / total) as u8, "Підготовка дублів")?;
        let Some(t) = chosen else {
            missing.push(i);
            continue;
        };
        let (clip, sr, edit) = render_clip(&project.take_path(t), t).map_err(|e| anyhow!("Фраза {} · {}: {e}", i + 1, t.file))?;
        if clip.is_empty() {
            return Err(anyhow!("Після обрізання у фразі {} немає звуку", i + 1));
        }
        if rate == 0 { rate = sr; }
        let clip = if sr != rate { dsp::resample(&clip, sr, rate) } else { clip };
        if t.edit.is_none_or(|edit| edit.cut_repeats) {
            repeats += t.cuts.len();
        }
        let clip = if opts.cut_pauses || opts.debreath {
            dsp::tidy_pauses(&clip, rate, opts.cut_pauses.then_some(style.pauses.inside_phrase_max_sec.max(0.12)), opts.debreath)
        } else {
            clip
        };
        // Append directly so the export buffer and all source clips never
        // have to coexist in RAM. The exact crossfade positions drive SRT.
        let xf = (rate as f32 * 0.006) as usize;
        if let Some(prev) = previous {
            let limit = opts.cut_pauses.then_some(style.pauses.between_phrases_max_sec);
            let samples = if let Some(seconds) = recorded_gap(prev, (t, edit), limit) {
                measured_joins += 1;
                (seconds * rate as f32).round() as usize + 2 * xf
            } else {
                (gap_sec * rate as f32) as usize
            };
            gap.resize(samples, 0.);
        }
        previous = Some((t, edit));
        if y.len() + gap.len() + clip.len() > (u32::MAX as usize - 128) / 3 {
            return Err(anyhow!("Запис перевищує розмір стандартного WAV. Розділи його на частини"));
        }
        y.try_reserve(gap.len() + clip.len()).map_err(|_| anyhow!("Недостатньо пам’яті для експорту"))?;
        if !y.is_empty() { dsp::append(&mut y, &gap, xf); }
        let start = dsp::append(&mut y, &clip, xf);
        if opts.write_srt {
            cues.push((start as f32 / rate as f32, y.len() as f32 / rate as f32, project.phrases[i].text.clone()));
        }
    }
    if y.is_empty() {
        return Err(anyhow!("немає жодного хорошого дубля"));
    }
    if repeats > 0 {
        steps.push(format!("вирізано повторів: {repeats}"));
    }
    if measured_joins > 0 {
        steps.push(format!("паузи за ритмом запису: {measured_joins}"));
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
    if opts.highpass {
        progress(39, "Фільтр низьких частот")?;
        dsp::highpass(&mut y, rate, 80.0);
        steps.push("фільтр 80 Гц".into());
    }
    if opts.denoise {
        dsp::denoise(&mut y, rate, |x| progress(40 + (x * 25.) as u8, "Шумозаглушення"))?;
        steps.push("шумодав".into());
    }
    if opts.eq {
        progress(66, "Обробка тембру")?;
        let g = dsp::match_tone(&mut y, rate, style.timbre.spectral_centroid_hz);
        if g != 0.0 {
            steps.push(format!("тембр {}{:.1} дБ на верхах", if g > 0.0 { "+" } else { "" }, g));
        }
    }
    if opts.compress {
        dsp::compress(&mut y, rate, style.loudness.dynamic_range_db, |x| progress(72 + (x * 8.) as u8, "Компресія"))?;
        steps.push("компресія".into());
    }
    progress(81, "Вирівнювання гучності")?;
    if opts.normalize {
        let target_lufs = opts.target_lufs_override.unwrap_or(style.loudness.target_lufs);
        dsp::loudness_normalize(&mut y, rate, target_lufs);
        steps.push(format!("{target_lufs:.1} LUFS"));
    } else {
        dsp::limit(&mut y);
    }

    dsp::fade_file_edges(&mut y, rate);
    progress(87, "Вимірювання гучності")?;
    let lufs = dsp::integrated_lufs(&y, rate);
    let peak_db = dsp::db(dsp::peak(&y));
    let path = project.dir.join("final.wav");
    let wav = prepare_wav_with_progress(&path, &y, rate, |x| progress(90 + (x * 9.) as u8, "Запис WAV"))?;

    // Last cancellation checkpoint. No final output has been touched yet.
    progress(PUBLISH, "Збереження файлів")?;
    let srt_path = if opts.write_srt && !cues.is_empty() {
        let srt_file = project.dir.join("final.srt");
        let previous = if srt_file.exists() { Some(std::fs::read(&srt_file)?) } else { None };
        crate::settings::write_atomic(&srt_file, format_srt(&cues).as_bytes())?;
        if let Err(err) = wav.persist(&path) {
            if let Some(old) = previous {
                crate::settings::write_atomic(&srt_file, &old)?;
            } else {
                std::fs::remove_file(&srt_file)?;
            }
            return Err(err.into());
        }
        steps.push("субтитри SRT".into());
        Some(srt_file.to_string_lossy().into())
    } else {
        // Keep a previous subtitle file available under a distinct name.
        // Editors which auto-load final.srt must not pair stale cues with new audio.
        let srt_file = project.dir.join("final.srt");
        let backup = if srt_file.is_file() {
            let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S-%6f");
            let backup = project.dir.join(format!("previous-{stamp}.srt"));
            anyhow::ensure!(!backup.exists(), "Назва резервної копії субтитрів уже зайнята");
            std::fs::rename(&srt_file, &backup)?;
            steps.push("попередні субтитри збережено окремо".into());
            Some(backup)
        } else {
            None
        };
        if let Err(error) = wav.persist(&path) {
            if let Some(backup) = backup {
                std::fs::rename(backup, &srt_file)?;
            }
            return Err(error.into());
        }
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
    use crate::project::write_wav;

    #[test]
    fn format_srt_outputs_valid_subrip() {
        let cues = vec![(0.0, 1.25, "Перша фраза.".into()), (1.5, 3.75, "Друга фраза.".into())];
        let srt = format_srt(&cues);
        assert!(srt.contains("1\n00:00:00,000 --> 00:00:01,250\nПерша фраза."));
        assert!(srt.contains("2\n00:00:01,500 --> 00:00:03,750\nДруга фраза."));
        let short = format_srt(&[(0., 0.051, "Звук\n\nтут.".into()), (0.08, 0.16, "Так.".into())]);
        assert!(short.contains("00:00:00,051\nЗвук тут."));
    }

    #[test]
    fn long_subtitles_break_between_words_and_keep_the_original_cue() {
        let line = "Він зупинився біля дверей, потім обережно постукав.";
        let cue = format_srt(&[(0.123, 4.567, line.into())]);
        assert_eq!(cue, "1\n00:00:00,123 --> 00:00:04,567\nВін зупинився біля дверей,\nпотім обережно постукав.\n\n");
        let cjk = "音".repeat(50);
        assert_eq!(subtitle_lines(&cjk), cjk);
        let story = "Лише пізно ввечері сусіди почули приглушені кроки, але ніхто не наважився постукати у двері.";
        let wrapped = subtitle_lines(story);
        assert_eq!(wrapped.lines().count(), 2);
        assert_eq!(wrapped.replace('\n', " "), story);
    }

    #[test]
    fn export_creates_wav_and_srt_with_metrics() {
        let work = tempfile::tempdir().unwrap();
        let dir = work.path();
        let phrases = crate::text::phrases_from_texts(&["Перша фраза.".into(), "Друга фраза.".into()], 5.0);
        let mut p = Project::create(dir, "exp", "Перша фраза. Друга фраза.".into(), "dammer-true-crime".into(), "uk".into(), phrases).unwrap();
        let sr = 16_000u32;
        let tone: Vec<f32> = (0..sr).map(|i| (2.0 * std::f32::consts::PI * 220.0 * i as f32 / sr as f32).sin() * 0.25).collect();
        for ph in 0..2 {
            let id = format!("p{:03}-t01", ph + 1);
            let t = crate::project::TakeMeta {
                id: id.clone(),
                phrase: ph,
                file: format!("{id}-s90.wav"),
                good: true,
                missing: false,
                previous_text: None,
                edit: None,
                origin: None,
                recovered: None,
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
        let old_srt = std::fs::read(p.dir.join("final.srt")).unwrap();
        let old_wav = std::fs::read(p.dir.join("final.wav")).unwrap();
        for cancel_at in [0, 40, 90, PUBLISH] {
            let mut last = 0;
            let mut options = opts.clone();
            options.normalize = false;
            options.denoise = true;
            options.write_srt = false;
            let err = export_with_progress(&p, &st, &options, |percent, _| {
                assert!(percent >= last);
                last = percent;
                anyhow::ensure!(percent < cancel_at, "cancelled at {percent}");
                Ok(())
            }).unwrap_err();
            assert!(err.to_string().contains("cancelled"));
            assert_eq!(last, cancel_at);
            assert_eq!(std::fs::read(p.dir.join("final.wav")).unwrap(), old_wav);
            assert_eq!(std::fs::read(p.dir.join("final.srt")).unwrap(), old_srt);
        }
        let opts = ExportOpts { write_srt: false, ..opts };
        let second = export(&p, &st, &opts).unwrap();
        assert!(second.srt_path.is_none() && !p.dir.join("final.srt").exists());
        let saved = std::fs::read_dir(&p.dir).unwrap().flatten()
            .find(|f| f.file_name().to_string_lossy().starts_with("previous-")).unwrap();
        assert_eq!(std::fs::read(saved.path()).unwrap(), old_srt);
        // A 930 ms clip, followed by 240 ms of actual pause. Crossfades must
        // not steal any of this pause from SRT or add phantom time to it.
        use crate::project::ClipOrigin;
        p.takes[0].origin = Some(ClipOrigin { session: "one".into(), start: 5. });
        p.takes[1].origin = Some(ClipOrigin { session: "one".into(), start: 6.17 });
        let options = ExportOpts { write_srt: true, cut_pauses: false, ..opts };
        let rhythm = export(&p, &st, &options).unwrap();
        assert!((rhythm.seconds - 2.10).abs() < 0.001);
        let subtitles = std::fs::read_to_string(p.dir.join("final.srt")).unwrap();
        assert!(subtitles.contains("00:00:01,170 --> 00:00:02,100"), "{subtitles}");
        let first = (&p.takes[0], p.takes[0].active_edit(1.));
        let second = (&p.takes[1], p.takes[1].active_edit(1.));
        assert_eq!(recorded_gap(first, second, Some(0.1)), Some(0.1));
        let manual = ClipEdit { start: 0.25, ..second.1 };
        assert!((recorded_gap(first, (second.0, manual), None).unwrap() - 0.45).abs() < 0.001);
        p.takes[1].origin.as_mut().unwrap().session = "two".into();
        let independent = export(&p, &st, &options).unwrap();
        assert!(!independent.steps.iter().any(|s| s.contains("ритмом")));
    }
}
