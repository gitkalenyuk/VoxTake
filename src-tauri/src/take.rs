//! Measure a finished take against the style and score it 0-100.

use crate::align::{Alignment, HeardWord};
use crate::dsp::{self, SR16};
use crate::settings::Rules;
use crate::style::Style;
use crate::text::Phrase;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Metrics {
    pub rate: f32,
    pub target_rate: f32,
    pub f0_median: f32,
    pub range_st: f32,
    pub end_fall_st: f32,
    pub max_pause: f32,
    pub peak_db: f32,
    pub clipped: bool,
    pub accuracy: f32,
    pub repeats: usize,
    pub fillers: usize,
    /// speech start/end inside the take (seconds)
    pub speech_start: f32,
    pub speech_end: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Parts {
    pub words: u32,
    pub tempo: u32,
    pub intonation: u32,
    pub fluency: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Verdict {
    pub score: u32,
    pub good: bool,
    pub reasons: Vec<String>,
    pub parts: Parts,
}

fn inside(t: f32, cuts: &[(f32, f32)]) -> bool {
    cuts.iter().any(|(a, b)| t >= *a && t < *b)
}

fn is_statement_end(text: &str) -> bool {
    let t = text
        .trim_end()
        .trim_end_matches(['"', '»', '“', '”', ')', ']', '\''])
        .trim_end();
    let is_question = t
        .chars()
        .rev()
        .take_while(|c| matches!(c, '?' | '!' | '.' | '…'))
        .any(|c| c == '?');
    !is_question && t.ends_with(['.', '…', '!'])
}

pub fn analyze(
    audio16: &[f32],
    heard: &[HeardWord],
    al: &Alignment,
    phrase: &Phrase,
    style: &Style,
    rules: &Rules,
) -> (Metrics, Verdict) {
    let mut m = Metrics { target_rate: style.tempo.syllables_per_sec, accuracy: al.accuracy(), repeats: al.repeats, ..Default::default() };
    let mut matched_fillers: Vec<String> = al.fillers.clone();
    for w in &al.extra_words {
        let nw = crate::text::normalize(w);
        if !nw.is_empty() && rules.extra_fillers.iter().any(|f| crate::text::normalize(f) == nw) {
            matched_fillers.push(w.clone());
        }
    }
    let fillers = matched_fillers.len();
    m.fillers = fillers;

    let kept: Vec<&HeardWord> = al.matched.iter().flatten().map(|&i| &heard[i]).collect();
    let total = audio16.len() as f32 / SR16 as f32;
    let (start, end) = match (kept.iter().map(|w| w.start).reduce(f32::min), kept.iter().map(|w| w.end).reduce(f32::max)) {
        (Some(a), Some(b)) if b > a => (a, b.min(total)),
        _ => (0.0, total),
    };
    // word times from the recogniser are approximate: hold the edges on real silence
    let start = dsp::refine_start(audio16, start).min(start + 0.04).max(0.0);
    let end = dsp::refine_end(audio16, end).max(end - 0.04).min(total);
    m.speech_start = start;
    m.speech_end = end;

    let cut_len: f32 = al.cuts.iter().map(|(a, b)| (b.min(end) - a.max(start)).max(0.0)).sum();
    let ps: Vec<(f32, f32)> = dsp::pauses(audio16, start, end, 0.25).into_iter().filter(|(a, b)| !inside((a + b) / 2.0, &al.cuts)).collect();
    let pause_len: f32 = ps.iter().map(|(a, b)| b - a).sum();
    m.max_pause = ps.iter().map(|(a, b)| b - a).fold(0.0, f32::max);
    let heard_syl: u32 = al.matched.iter().enumerate().filter(|(_, x)| x.is_some()).map(|(i, _)| phrase.words[i].syl).sum();
    let artic = (end - start - cut_len - pause_len).max(0.2);
    m.rate = heard_syl as f32 / artic;

    // pitch over the kept speech
    let (a, b) = (((start * SR16 as f32) as usize).min(audio16.len()), ((end * SR16 as f32) as usize).min(audio16.len()));
    let seg = &audio16[a..b];
    let hop = 320;
    let track = dsp::pitch_track(seg, SR16, hop);
    let voiced: Vec<(f32, f32)> = track
        .iter()
        .enumerate()
        .filter(|(_, f)| f.is_finite())
        .map(|(i, f)| (start + i as f32 * hop as f32 / SR16 as f32, *f))
        .filter(|(t, _)| !inside(*t, &al.cuts))
        .collect();
    // octave slips of the pitch tracker would read as wild intonation: keep what is near the median
    let med = dsp::percentile(&voiced.iter().map(|v| v.1).collect::<Vec<_>>(), 0.5);
    let voiced: Vec<(f32, f32)> = voiced.into_iter().filter(|(_, f)| *f > med / 1.8 && *f < med * 1.8).collect();
    if voiced.len() >= 8 {
        let fs: Vec<f32> = voiced.iter().map(|v| v.1).collect();
        m.f0_median = dsp::percentile(&fs, 0.5);
        m.range_st = dsp::semitones(dsp::percentile(&fs, 0.1), dsp::percentile(&fs, 0.9));
        let n = fs.len();
        let head = dsp::percentile(&fs[..(n * 2 / 5).max(1)], 0.5);
        let tail = dsp::percentile(&fs[n - (n / 4).max(1)..], 0.5);
        m.end_fall_st = dsp::semitones(head, tail);
    }
    let pk = dsp::peak(audio16);
    m.peak_db = dsp::db(pk);
    // clipping: several samples in a row at the ceiling (a limiter peak is not a clip)
    let mut run = 0;
    m.clipped = audio16.iter().any(|s| {
        run = if s.abs() >= 0.995 { run + 1 } else { 0 };
        run >= 3
    });

    // ---- verdict ----
    let mut v = Verdict::default();
    let tol = rules.tempo_tolerance_pct.unwrap_or(style.tempo.tolerance_pct) / 100.0 * if phrase.est_sec < 1.5 { 1.5 } else { 1.0 };
    let dev = (m.rate - m.target_rate) / m.target_rate;

    v.parts.words = (m.accuracy.powi(2) * 100.0).round() as u32;
    v.parts.tempo = ((1.0 - (dev.abs() / (tol * 2.0)).min(1.0)) * 100.0).round() as u32;
    let want_fall = style.pitch.phrase_end_fall_semitones.min(-1.0);
    let range_part = (m.range_st / style.pitch.range_semitones.max(1.0)).clamp(0.0, 1.0);
    let ends_statement = is_statement_end(&phrase.text);
    let fall_part = if ends_statement { (m.end_fall_st / want_fall).clamp(0.0, 1.0) } else { 1.0 };
    v.parts.intonation = ((range_part * 0.5 + fall_part * 0.5) * 100.0).round() as u32;
    let long_pause = m.max_pause > rules.max_inside_pause_sec;
    let flu = 100i32 - 25 * fillers as i32 - if long_pause { 30 } else { 0 } - if m.clipped { 20 } else { 0 };
    v.parts.fluency = flu.clamp(0, 100) as u32;
    v.score = (v.parts.words as f32 * 0.5 + v.parts.tempo as f32 * 0.2 + v.parts.intonation as f32 * 0.2 + v.parts.fluency as f32 * 0.1).round() as u32;

    if m.accuracy < 0.6 {
        // whatever the rules say, half a phrase is not a take
        v.reasons.push("фразу не дочитано".into());
    } else if rules.words && m.accuracy < rules.min_word_accuracy {
        let miss = al.missing(&phrase.words);
        v.reasons.push(if miss.is_empty() { "не ті слова".into() } else { format!("пропущено: {}", miss.join(", ")) });
    }
    let read = m.accuracy >= 0.6;
    if read && rules.tempo && dev.abs() > tol {
        v.reasons.push(if dev > 0.0 { format!("швидко: {:.1} скл/с замість {:.1}", m.rate, m.target_rate) } else { format!("повільно: {:.1} скл/с замість {:.1}", m.rate, m.target_rate) });
    }
    if read && rules.intonation && voiced.len() >= 8 {
        if m.range_st < style.pitch.min_range_semitones {
            v.reasons.push(format!("монотонно: {:.0} пт діапазону", m.range_st));
        }
        if ends_statement && m.end_fall_st > style.pitch.max_end_rise_semitones {
            v.reasons.push("кінець речення йде вгору, як питання".into());
        }
    }
    if rules.fluency {
        if fillers > 0 {
            v.reasons.push(format!("запинка: «{}»", matched_fillers.first().cloned().unwrap_or_else(|| "…".into())));
        }
        if long_pause {
            v.reasons.push(format!("довга пауза {:.1} с", m.max_pause));
        }
    }
    if m.clipped {
        v.reasons.push("перевантаження мікрофона".into());
    }
    v.good = v.reasons.is_empty() && v.score >= rules.min_score;
    if v.reasons.is_empty() && !v.good {
        v.reasons.push(format!("оцінка {} нижче порогу {}", v.score, rules.min_score));
    }
    (m, v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_statement_endings() {
        assert!(is_statement_end("Він пішов додому."));
        assert!(is_statement_end("«Він пішов додому.»"));
        assert!(is_statement_end("Зупинись!"));
        assert!(is_statement_end("...у 1991 році)."));
        assert!(is_statement_end("Що? Він пішов."));
        assert!(!is_statement_end("Чому?!"));
        assert!(!is_statement_end("Правда?.."));
        assert!(!is_statement_end("Невже?…"));
        assert!(!is_statement_end("Ти прийдеш?"));
        assert!(!is_statement_end("«Невже?!»"));
    }

    #[test]
    fn extra_filler_reports_actual_word() {
        let p = crate::text::phrase_from_text("Він пішов додому", 0, 5.0);
        let h = vec![
            HeardWord::new("Він", 0.0, 0.3),
            HeardWord::new("короче", 0.3, 0.7),
            HeardWord::new("пішов", 0.7, 1.1),
            HeardWord::new("додому", 1.1, 1.6),
        ];
        let al = crate::align::align(&p.words, &h, 5.0);
        let st = crate::style::builtin().into_iter().next().unwrap();
        let mut rules = Rules::default();
        rules.tempo = false;
        rules.intonation = false;
        rules.extra_fillers = vec!["короче".into()];
        let audio = vec![0.1f32; 16_000 * 2];
        let (m, v) = analyze(&audio, &h, &al, &p, &st, &rules);
        assert_eq!(m.fillers, 1);
        assert!(v.reasons.iter().any(|r| r.contains("короче")), "{:?}", v.reasons);
    }
}
