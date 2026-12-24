//! Build a reading style from a reference recording.
//! With recognised words: syllables from the text, phrases from punctuation.
//! Without: syllable nuclei from the energy envelope, phrases from pauses.

use crate::align::HeardWord;
use crate::dsp::{self, SR16};
use crate::style::{Loudness, Pauses, Phrasing, Pitch, Style, Tempo, Timbre};
use crate::text;

struct Ph {
    start: f32,
    end: f32,
    syl: f32,
    sentence_end: bool,
}

fn mean(v: &[f32]) -> f32 {
    if v.is_empty() { f32::NAN } else { v.iter().sum::<f32>() / v.len() as f32 }
}

fn std(v: &[f32]) -> f32 {
    let m = mean(v);
    (v.iter().map(|x| (x - m).powi(2)).sum::<f32>() / v.len().max(1) as f32).sqrt()
}

fn phrases_from_words(words: &[HeardWord]) -> Vec<Ph> {
    let mut out = Vec::new();
    let mut cur: Option<Ph> = None;
    for (i, w) in words.iter().enumerate() {
        let p = cur.get_or_insert(Ph { start: w.start, end: w.end, syl: 0.0, sentence_end: false });
        p.end = w.end;
        p.syl += text::syllables(&w.norm) as f32;
        let t = w.text.trim_end();
        let gap = words.get(i + 1).map(|n| n.start - w.end).unwrap_or(1.0);
        let sentence = t.ends_with(['.', '!', '?', '…']);
        let comma = t.ends_with([',', ';', ':', '—']) && p.end - p.start > 4.0;
        if sentence || comma || gap > 0.35 {
            let mut p = cur.take().unwrap();
            p.sentence_end = sentence;
            out.push(p);
        }
    }
    out.extend(cur);
    out
}

/// Count syllable nuclei: peaks of the smoothed loudness envelope in speech.
fn nuclei(x: &[f32], from: f32, to: f32) -> f32 {
    let hop = (SR16 / 100) as usize; // 10 ms
    let (a, b) = (((from * SR16 as f32) as usize).min(x.len()), ((to * SR16 as f32) as usize).min(x.len()));
    let env: Vec<f32> = x[a..b].chunks(hop).map(|c| dsp::db(dsp::rms(c))).collect();
    if env.len() < 5 {
        return 0.0;
    }
    // 50 ms moving average
    let sm: Vec<f32> = (0..env.len()).map(|i| {
        let lo = i.saturating_sub(2);
        let hi = (i + 3).min(env.len());
        env[lo..hi].iter().sum::<f32>() / (hi - lo) as f32
    }).collect();
    let floor = dsp::percentile(&sm, 0.95) - 25.0;
    let mut count = 0.0;
    let mut last = -100i64;
    for i in 1..sm.len() - 1 {
        if sm[i] > sm[i - 1] && sm[i] >= sm[i + 1] && sm[i] > floor {
            // a dip of 2 dB on the left since the previous peak
            let lo = (last.max(0) as usize).max(i.saturating_sub(12));
            let dip = sm[lo..i].iter().cloned().fold(f32::INFINITY, f32::min);
            if i as i64 - last >= 7 && sm[i] - dip >= 1.2 {
                count += 1.0;
                last = i as i64;
            }
        }
    }
    count
}

fn phrases_from_pauses(x: &[f32]) -> Vec<Ph> {
    let total = x.len() as f32 / SR16 as f32;
    let ps = dsp::pauses(x, 0.0, total, 0.25);
    let mut bounds = vec![0.0];
    for (a, b) in &ps {
        bounds.push(*a);
        bounds.push(*b);
    }
    bounds.push(total);
    bounds
        .chunks(2)
        .filter(|c| c.len() == 2 && c[1] - c[0] > 0.4)
        .map(|c| Ph { start: c[0], end: c[1], syl: nuclei(x, c[0], c[1]), sentence_end: true })
        .collect()
}

/// Where the phrases of a reference recording are (seconds), for playing samples.
pub fn bounds(x: &[f32], sr: u32, words: &[HeardWord]) -> Vec<(f32, f32)> {
    let phs = if words.len() >= 8 { phrases_from_words(words) } else { phrases_from_pauses(&dsp::resample(x, sr, SR16)) };
    phs.iter().filter(|p| p.end - p.start >= 1.0).map(|p| (p.start, p.end)).collect()
}

pub fn slug(name: &str) -> String {
    let s: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    if s.is_empty() { "style".into() } else { s.chars().take(40).collect() }
}

/// `x` is mono at `sr`; `words` are the recognised words (seconds) or empty.
pub fn build(x: &[f32], sr: u32, words: &[HeardWord], name: &str, language: &str, source: &str) -> Style {
    let x16 = dsp::resample(x, sr, SR16);
    let total = x16.len() as f32 / SR16 as f32;
    let phs = if words.len() >= 8 { phrases_from_words(words) } else { phrases_from_pauses(&x16) };

    // tempo per phrase, articulation time without pauses
    let mut rates = Vec::new();
    let mut inside = Vec::new();
    let mut ranges = Vec::new();
    let mut falls = Vec::new();
    for p in &phs {
        let ps = dsp::pauses(&x16, p.start, p.end, 0.12);
        let pause_len: f32 = ps.iter().map(|(a, b)| b - a).sum();
        inside.extend(ps.iter().map(|(a, b)| b - a));
        let artic = (p.end - p.start - pause_len).max(0.2);
        if p.syl >= 3.0 {
            rates.push(p.syl / artic);
        }
        let (a, b) = (((p.start * SR16 as f32) as usize).min(x16.len()), ((p.end * SR16 as f32) as usize).min(x16.len()));
        let fs: Vec<f32> = dsp::pitch_track(&x16[a.min(b)..b], SR16, 320).into_iter().filter(|f| f.is_finite()).collect();
        if fs.len() >= 8 {
            ranges.push(dsp::semitones(dsp::percentile(&fs, 0.1), dsp::percentile(&fs, 0.9)));
            let n = fs.len();
            let head = dsp::percentile(&fs[..(n * 2 / 5).max(1)], 0.5);
            let tail = dsp::percentile(&fs[n - (n / 4).max(1)..], 0.5);
            if p.sentence_end {
                falls.push(dsp::semitones(head, tail));
            }
        }
    }
    let gaps: Vec<f32> = phs.windows(2).map(|w| (w[1].start - w[0].end).max(0.0)).collect();
    let lens: Vec<f32> = phs.iter().map(|p| p.end - p.start).collect();

    // whole-file pitch, loudness, timbre
    let fs: Vec<f32> = dsp::pitch_track(&x16, SR16, 320).into_iter().filter(|f| f.is_finite()).collect();
    let (p10, p50, p90) = if fs.len() > 20 {
        (dsp::percentile(&fs, 0.1), dsp::percentile(&fs, 0.5), dsp::percentile(&fs, 0.9))
    } else {
        (120.0, 180.0, 260.0)
    };
    let (flags, _) = dsp::speech_frames(&x16);
    // 64 ms frames over the whole file, the same measure the built-in styles use
    let levels: Vec<f32> = x16.chunks(1024).map(|c| dsp::db(dsp::rms(c))).filter(|l| *l > -70.0).collect();
    let dyn_range = if levels.len() > 10 { dsp::percentile(&levels, 0.9) - dsp::percentile(&levels, 0.2) } else { 8.0 };
    let silence = flags.iter().filter(|s| !**s).count() as f32 / flags.len().max(1) as f32;
    let lufs = {
        let mut m = ebur128::EbuR128::new(1, SR16, ebur128::Mode::I).unwrap();
        let _ = m.add_frames_f32(&x16);
        m.loudness_global().map(|l| l as f32).unwrap_or(-16.0)
    };

    let rate = if rates.is_empty() { 5.5 } else { mean(&rates) };
    let rate_std = if rates.len() > 1 { std(&rates) } else { rate * 0.12 };
    let range = if p10 > 0.0 { dsp::semitones(p10, p90) } else { 10.0 };
    // without words: ~2.3 syllables a word
    let n_words = if words.len() >= 8 { words.len() as f32 } else { phs.iter().map(|p| p.syl).sum::<f32>() / 2.3 };

    Style {
        id: format!("{}-{}", slug(name).chars().take(22).collect::<String>(), chrono::Utc::now().timestamp_micros()),
        name: name.trim().to_string(),
        source: source.to_string(),
        language: language.to_string(),
        tempo: Tempo {
            syllables_per_sec: (rate * 100.0).round() / 100.0,
            syllables_per_sec_std: (rate_std * 100.0).round() / 100.0,
            // two standard deviations of the reference's own phrase tempo
            tolerance_pct: ((2.0 * rate_std / rate) * 100.0).clamp(12.0, 35.0).round(),
            words_per_min: (n_words / total.max(1.0) * 60.0).round(),
        },
        pauses: Pauses {
            between_phrases_max_sec: if gaps.is_empty() { 0.4 } else { (dsp::percentile(&gaps, 0.9) * 100.0).round() / 100.0 }.clamp(0.05, 1.5),
            inside_phrase_max_sec: if inside.is_empty() { 0.2 } else { (dsp::percentile(&inside, 0.9) * 100.0).round() / 100.0 }.clamp(0.1, 1.0),
            silence_ratio: (silence * 1000.0).round() / 1000.0,
        },
        pitch: Pitch {
            f0_median_hz: p50.round(),
            f0_p10_hz: p10.round(),
            f0_p90_hz: p90.round(),
            range_semitones: (range * 10.0).round() / 10.0,
            phrase_end_fall_semitones: if falls.is_empty() { -5.0 } else { (mean(&falls) * 10.0).round() / 10.0 },
            min_range_semitones: if ranges.is_empty() { 4.0 } else { (dsp::percentile(&ranges, 0.1) * 0.8 * 10.0).round() / 10.0 }.clamp(2.5, 10.0),
            max_end_rise_semitones: 4.0,
        },
        loudness: Loudness { dynamic_range_db: (dyn_range * 10.0).round() / 10.0, target_lufs: lufs.round().clamp(-23.0, -11.0) },
        timbre: Timbre { spectral_centroid_hz: dsp::centroid16(&x16).round() },
        phrasing: Phrasing {
            phrase_len_sec_min: if lens.is_empty() { 1.8 } else { (dsp::percentile(&lens, 0.1) * 10.0).round() / 10.0 }.clamp(1.0, 4.0),
            phrase_len_sec_max: if lens.is_empty() { 8.0 } else { (dsp::percentile(&lens, 0.95) * 10.0).round() / 10.0 }.clamp(3.0, 15.0),
        },
        builtin: false,
        has_reference: false,
    }
}
