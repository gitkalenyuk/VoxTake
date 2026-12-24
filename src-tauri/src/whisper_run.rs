//! How Whisper is loaded and called. One file, compiled into the app and into the GPU worker,
//! so both recognise in exactly the same way.

use whisper_rs::{DtwMode, DtwModelPreset, DtwParameters, FullParams, SamplingStrategy, WhisperContextParameters, WhisperState};

pub struct Word {
    pub text: String,
    pub start: f32,
    pub end: f32,
}

/// Word times come from DTW over the attention of the model: far more exact than the
/// default heuristic, and it needs to know which model family the file is.
fn dtw_preset(model_path: &str) -> Option<DtwModelPreset> {
    let name = model_path.replace('\\', "/").rsplit('/').next().unwrap_or("").to_lowercase();
    let en = name.contains(".en");
    Some(if name.contains("large-v3-turbo") {
        DtwModelPreset::LargeV3Turbo
    } else if name.contains("large-v3") {
        DtwModelPreset::LargeV3
    } else if name.contains("large-v2") {
        DtwModelPreset::LargeV2
    } else if name.contains("medium") {
        if en { DtwModelPreset::MediumEn } else { DtwModelPreset::Medium }
    } else if name.contains("small") {
        if en { DtwModelPreset::SmallEn } else { DtwModelPreset::Small }
    } else if name.contains("base") {
        if en { DtwModelPreset::BaseEn } else { DtwModelPreset::Base }
    } else if name.contains("tiny") {
        if en { DtwModelPreset::TinyEn } else { DtwModelPreset::Tiny }
    } else {
        return None;
    })
}

pub fn context_params(model_path: &str, use_gpu: bool) -> WhisperContextParameters<'static> {
    let mut p = WhisperContextParameters { use_gpu, flash_attn: false, ..Default::default() }; // DTW needs the attention weights
    if let Some(model_preset) = dtw_preset(model_path) {
        p.dtw_parameters = DtwParameters { mode: DtwMode::ModelPreset { model_preset }, dtw_mem_size: 128 * 1024 * 1024 };
    }
    p
}

// Short, unfinished audio can make a fast decoder repeat an entire phrase
// until it reaches its token limit. Keep the first pass only for live tracking.
fn trim_loop(words: &mut Vec<&str>) {
    for i in 0..words.len() {
        let rest = &words[i..];
        for n in 1..=(rest.len() / 3).min(16) {
            if rest[..n] == rest[n..2*n] && rest[..n] == rest[2*n..3*n] {
                words.truncate(i + n);
                return;
            }
        }
    }
}

/// `fast` is the live pass: words only, no word times, no retries, a bounded decode.
/// The full pass gives word-level times and is the one the verdict uses.
pub fn run(st: &mut WhisperState, audio: &[f32], language: Option<&str>, prompt: &str, fast: bool, n_threads: i32) -> Result<Vec<Word>, String> {
    if audio.len() < 2_400 {
        return Ok(vec![]);
    }
    let secs = audio.len() as f32 / 16_000.0;
    // whisper needs at least 1 s; pad short audio with silence
    let mut audio = audio.to_vec();
    if audio.len() < 17_600 {
        audio.resize(17_600, 0.0);
    }
    let mut p = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    p.set_n_threads(n_threads);
    p.set_language(language.or(Some("auto")));
    p.set_print_progress(false);
    p.set_print_realtime(false);
    p.set_print_special(false);
    p.set_print_timestamps(false);
    p.set_no_context(true);
    p.set_suppress_blank(true);
    p.set_suppress_nst(true);
    p.set_temperature(0.0);
    if !prompt.is_empty() {
        p.set_initial_prompt(prompt);
    }
    if fast {
        p.set_temperature_inc(0.0);
        p.set_no_timestamps(true);
        p.set_single_segment(true);
        p.set_token_timestamps(false);
        // a shorter audio context is what makes the live pass quick
        p.set_audio_ctx(((secs / 30.0 * 1500.0) as i32 + 256).clamp(512, 1500));
        // fast speech is ~10 tokens a second; a decode that runs away (a repetition loop)
        // stops soon after that
        p.set_max_tokens(((secs * 14.0) as i32 + 20).clamp(40, 300));
    } else {
        p.set_single_segment(false);
        p.set_token_timestamps(true);
    }
    st.full(p, &audio).map_err(|e| format!("{e:?}"))?;

    let mut out = Vec::new();
    if fast {
        let text: String = st.as_iter().filter_map(|seg| seg.to_str_lossy().ok().map(|c| c.to_string())).collect::<Vec<_>>().join(" ");
        let mut words: Vec<&str> = text.split_whitespace().collect();
        trim_loop(&mut words);
        let n = words.len().max(1) as f32;
        for (i, w) in words.iter().enumerate() {
            // no word times in the live pass: spread them evenly, only the order matters
            out.push(Word { text: w.to_string(), start: secs * i as f32 / n, end: secs * (i + 1) as f32 / n });
        }
        return Ok(out);
    }

    // words from tokens: a token that begins with a space begins a word
    struct Raw {
        bytes: Vec<u8>,
        start: f32,
        fallback_end: f32,
    }
    let mut raw: Vec<Raw> = Vec::new();
    for seg in st.as_iter() {
        let seg_end = seg.end_timestamp() as f32 / 100.0;
        for i in 0..seg.n_tokens() {
            let Some(tok) = seg.get_token(i) else { continue };
            let Ok(bytes) = tok.to_bytes() else { continue };
            if bytes.is_empty() || bytes.starts_with(b"[_") || bytes.starts_with(b"<|") {
                continue;
            }
            let d = tok.token_data();
            // DTW marks a token about a tenth of a second after its real onset
            let t = if d.t_dtw >= 0 { (d.t_dtw as f32 / 100.0 - 0.1).max(0.0) } else { d.t0.max(0) as f32 / 100.0 };
            let t_end = if d.t1 > 0 { (d.t1 as f32 / 100.0).max(t) } else { seg_end.max(t) };
            if bytes[0] == b' ' || raw.is_empty() {
                raw.push(Raw { bytes: bytes.to_vec(), start: t, fallback_end: t_end });
            } else if let Some(w) = raw.last_mut() {
                w.bytes.extend_from_slice(bytes);
                w.fallback_end = w.fallback_end.max(t_end);
            }
        }
    }
    for i in 0..raw.len() {
        let text = String::from_utf8_lossy(&raw[i].bytes).trim().to_string();
        if text.is_empty() {
            continue;
        }
        let start = raw[i].start.min(secs);
        // a word lasts until the next one begins
        let end = match raw.get(i + 1) {
            Some(n) if n.start > start => n.start,
            _ => raw[i].fallback_end.max(start + 0.05),
        }
        .min(secs.max(start));
        out.push(Word { text, start, end });
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_decode_discards_loops_but_keeps_an_ordinary_reread() {
        let mut words = vec!["а", "потім", "дощ", "потім", "дощ", "потім", "дощ", "потім"];
        trim_loop(&mut words);
        assert_eq!(words, ["а", "потім", "дощ"]);
        let mut words = vec!["ні", "ні", "потім"];
        trim_loop(&mut words);
        assert_eq!(words.len(), 3);
    }
}
