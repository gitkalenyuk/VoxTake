//! Script text -> phrases with a reading score (stresses and pauses).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WordMark {
    /// the word as written, with its punctuation
    pub text: String,
    /// normalised form used for matching
    pub norm: String,
    pub syl: u32,
    /// logical stress (the word to lean on)
    pub stress: bool,
    /// 0 none, 1 short pause (comma, dash), 2 long pause (end of sentence)
    pub pause_after: u8,
    /// a number, an abbreviation, a word in another script: the recogniser writes these
    /// its own way ("400 млн" comes back as "четыреста миллионов"), so a miss does not count
    #[serde(default)]
    pub soft: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Phrase {
    pub idx: usize,
    pub text: String,
    pub words: Vec<WordMark>,
    pub syllables: u32,
    pub est_sec: f32,
}

const VOWELS: &str = "аеёиоуыэюяєіїaeiouyàèéìòùáíóúäöüâêîôûëïãõåøæœýÿ";

fn is_cyrillic(c: char) -> bool {
    ('\u{0400}'..='\u{04FF}').contains(&c)
}

pub fn normalize(w: &str) -> String {
    w.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(|c| c.to_lowercase())
        .map(|c| if c == 'ё' { 'е' } else { c })
        .collect()
}

pub fn syllables(norm: &str) -> u32 {
    if norm.chars().all(|c| c.is_ascii_digit()) {
        // numbers are read as several words: ~2 syllables a digit
        return (norm.len() as u32 * 2).max(1);
    }
    let has_cyrillic = norm.chars().any(is_cyrillic);
    if !has_cyrillic {
        // vowel groups for latin-script languages (including accented vowels)
        let mut n = 0;
        let mut prev = false;
        for c in norm.chars() {
            let v = VOWELS.contains(c);
            if v && !prev {
                n += 1;
            }
            prev = v;
        }
        // English-style silent trailing -e only for pure-ASCII words
        if norm.ends_with('e') && n > 1 && norm.is_ascii() {
            n -= 1;
        }
        return n.max(1);
    }
    (norm.chars().filter(|c| VOWELS.contains(*c)).count() as u32).max(1)
}

fn pause_of(tok: &str) -> u8 {
    let t = tok.trim_end_matches(['"', '»', '“', '”', ')', '\'']);
    if t.ends_with(['.', '!', '?', '…']) {
        2
    } else if t.ends_with([',', ';', ':', '—', '–']) {
        1
    } else {
        0
    }
}

const CONJ: &[&str] = &[
    "и", "а", "но", "или", "который", "которая", "которые", "что", "когда", "чтобы", "і", "й", "та",
    "але", "або", "що", "який", "яка", "які", "коли", "щоб", "and", "but", "or", "that", "which",
    "when", "because", "e", "ma", "che", "quando",
];

const ABBR: &[&str] = &[
    "млн", "млрд", "тис", "тыс", "грн", "руб", "км", "кг", "см", "мм", "св", "ст", "рр", "гг", "ін", "др", "тд", "тп", "mr", "mrs", "dr", "vs", "etc",
];

fn tokenize(text: &str) -> Vec<WordMark> {
    let mut out: Vec<WordMark> = Vec::new();
    let mut sentence_start = true;
    let cyr = text.chars().filter(|&c| is_cyrillic(c)).count();
    let lat = text.chars().filter(|&c| c.is_alphabetic() && !is_cyrillic(c)).count();
    for tok in text.split_whitespace() {
        let norm = normalize(tok);
        if norm.is_empty() {
            // a lone dash or punctuation: a short pause after the previous word
            if let Some(last) = out.last_mut() {
                last.pause_after = last.pause_after.max(pause_of(tok).max(1));
                last.text.push(' ');
                last.text.push_str(tok);
                sentence_start = last.pause_after == 2;
            }
            continue;
        }
        let first_upper = tok
            .chars()
            .find(|c| c.is_alphanumeric())
            .map(|c| c.is_uppercase())
            .unwrap_or(false);
        let is_num = norm.chars().any(|c| c.is_ascii_digit());
        let pa = pause_of(tok);
        let foreign = if cyr >= lat {
            norm.chars().any(|c| c.is_alphabetic() && !is_cyrillic(c))
        } else {
            norm.chars().any(is_cyrillic)
        };
        let soft = is_num || foreign || ABBR.contains(&norm.as_str());
        out.push(WordMark {
            text: tok.to_string(),
            syl: syllables(&norm),
            // names and numbers carry stress
            stress: (first_upper && !sentence_start) || is_num,
            norm,
            pause_after: pa,
            soft,
        });
        sentence_start = pa == 2;
    }
    out
}

fn finish(words: Vec<WordMark>, idx: usize, rate: f32) -> Phrase {
    let mut words = words;
    // the last content word before every pause carries the logical stress
    let mut last_content: Option<usize> = None;
    for i in 0..words.len() {
        if words[i].norm.chars().count() >= 4 {
            last_content = Some(i);
        }
        if (words[i].pause_after > 0 || i + 1 == words.len())
            && let Some(j) = last_content.take()
        {
            words[j].stress = true;
        }
    }
    let syllables: u32 = words.iter().map(|w| w.syl).sum();
    let text = words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
    Phrase { idx, text, est_sec: syllables as f32 / rate, syllables, words }
}

/// Split a script into phrases sized for one breath of the style.
pub fn split(text: &str, rate: f32, min_sec: f32, max_sec: f32) -> Vec<Phrase> {
    let rate = rate.max(1.0);
    let target = max_sec * 0.65;
    let words = tokenize(text);
    let mut chunks: Vec<Vec<WordMark>> = Vec::new();
    let mut cur: Vec<WordMark> = Vec::new();
    let mut last_cut: Option<usize> = None; // index in cur after which a cut is allowed
    let est = |ws: &[WordMark]| ws.iter().map(|w| w.syl).sum::<u32>() as f32 / rate;

    for (i, w) in words.iter().enumerate() {
        let next_is_conj = words.get(i + 1).map(|n| CONJ.contains(&n.norm.as_str())).unwrap_or(false);
        cur.push(w.clone());
        let e = est(&cur);
        if w.pause_after == 2 {
            chunks.push(std::mem::take(&mut cur));
            last_cut = None;
            continue;
        }
        let can_cut = w.pause_after == 1 || next_is_conj;
        if can_cut {
            if e >= target {
                chunks.push(std::mem::take(&mut cur));
                last_cut = None;
                continue;
            }
            last_cut = Some(cur.len());
        }
        if e > max_sec {
            let at = last_cut.unwrap_or(cur.len());
            let rest = cur.split_off(at);
            chunks.push(std::mem::take(&mut cur));
            cur = rest;
            last_cut = None;
        }
    }
    if !cur.is_empty() {
        chunks.push(cur);
    }
    // merge a too-short piece into its neighbour inside the same sentence
    let mut merged: Vec<Vec<WordMark>> = Vec::new();
    for c in chunks {
        let short = est(&c) < min_sec;
        if let Some(prev) = merged.last_mut() {
            let prev_ends_sentence = prev.last().map(|w| w.pause_after == 2).unwrap_or(true);
            if short && !prev_ends_sentence && est(prev) + est(&c) <= max_sec * 1.25 {
                prev.extend(c);
                continue;
            }
        }
        merged.push(c);
    }
    merged
        .into_iter()
        .enumerate()
        .map(|(i, ws)| finish(ws, i, rate))
        .collect()
}

/// Projects made by an older version have no `soft` marks: put them in from the text.
pub fn refresh_marks(p: &mut Phrase) {
    let fresh = tokenize(&p.text);
    if fresh.len() == p.words.len() {
        for (w, f) in p.words.iter_mut().zip(fresh) {
            w.soft = f.soft;
        }
    }
}

/// Rebuild one phrase after the user edited its text by hand.
pub fn phrase_from_text(text: &str, idx: usize, rate: f32) -> Phrase {
    finish(tokenize(text), idx, rate.max(1.0))
}

/// Rebuild a sequence of phrases from plain text lines.
pub fn phrases_from_texts(texts: &[String], rate: f32) -> Vec<Phrase> {
    texts.iter().enumerate().map(|(i, t)| phrase_from_text(t, i, rate)).collect()
}

pub fn decode_script(bytes: &[u8]) -> anyhow::Result<String> {
    let raw = if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        anyhow::ensure!(bytes.len().is_multiple_of(2), "Неповний текст UTF-16");
        let decode = if bytes[0] == 0xff { u16::from_le_bytes } else { u16::from_be_bytes };
        let codes: Vec<_> = bytes[2..].as_chunks::<2>().0.iter().copied().map(decode).collect();
        String::from_utf16(&codes)?
    } else {
        std::str::from_utf8(bytes)
            .map_err(|_| anyhow::anyhow!("Збережи файл у UTF-8 або UTF-16 із позначкою кодування"))?
            .to_owned()
    };
    Ok(strip_subtitles(&raw))
}

fn cue_timing(line: &str) -> bool {
    let Some((a, b)) = line.split_once("-->") else { return false };
    let timestamp = |s: &str| {
        let value = s.split_whitespace().next().unwrap_or_default();
        value.contains(':') && value.chars().all(|c| c.is_ascii_digit() || matches!(c, ':' | ',' | '.'))
    };
    timestamp(a) && timestamp(b)
}

/// Keep cue contents (including all-digit lines) and ignore metadata, IDs and notes.
pub fn strip_subtitles(raw: &str) -> String {
    let trimmed = raw.trim_start_matches('\u{feff}');
    if !trimmed.lines().any(cue_timing) {
        return trimmed.to_owned();
    }
    let mut out: Vec<String> = Vec::new();
    let mut cur: Vec<String> = Vec::new();
    let mut in_cue = false;
    let mut note = false;
    for line in trimmed.lines() {
        let l = line.trim();
        if !in_cue && matches!(l.split_whitespace().next(), Some("NOTE" | "STYLE" | "REGION")) {
            note = true;
        }
        if l.is_empty() || (!note && cue_timing(l)) {
            if !cur.is_empty() {
                out.push(cur.join(" "));
                cur.clear();
            }
            in_cue = !l.is_empty();
            note = false;
            continue;
        }
        if !in_cue {
            continue;
        }
        let clean = strip_angle_tags(l).replace("&nbsp;", " ").replace("&lt;", "<").replace("&gt;", ">").replace("&amp;", "&");
        let clean = clean.trim();
        if !clean.is_empty() {
            cur.push(clean.to_string());
        }
    }
    if !cur.is_empty() {
        out.push(cur.join(" "));
    }
    out.join("\n")
}

fn strip_angle_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn splits_reference_paragraph() {
        let t = "Летом 1991 года обычное трехэтажное здание Oxford Apartments в Милуоки ничем не выделялось среди бедного квартала, кроме тяжелого почти невыносимого запаха, который соседи годами списывали на неисправную канализацию. Схема была отработана до автоматизма.";
        let p = split(t, 6.77, 1.8, 8.2);
        assert!(p.len() >= 3, "{:#?}", p.iter().map(|x| &x.text).collect::<Vec<_>>());
        assert!(p.iter().all(|x| x.est_sec <= 8.2 * 1.25));
        assert_eq!(p.last().unwrap().text, "Схема была отработана до автоматизма.");
    }
    #[test]
    fn norm() {
        assert_eq!(normalize("«Её,"), "ее");
        assert_eq!(syllables("неправдою"), 4);
    }
    #[test]
    fn accented_latin_syllables_and_tokenize() {
        assert_eq!(syllables("più"), 1);
        assert_eq!(syllables("perché"), 2);
        assert_eq!(syllables("città"), 2);
        assert_eq!(syllables("für"), 1);
        assert_eq!(syllables("niño"), 2);
        assert_eq!(syllables("straße"), 2);
        assert_eq!(syllables("eau"), 1);
        assert_eq!(syllables("time"), 1);

        let p = phrase_from_text("Perché è più città!", 0, 5.0);
        assert!(p.words.iter().all(|w| !w.soft));
    }
    #[test]
    fn builds_phrases_from_texts() {
        let texts = vec!["Перша фраза.".to_string(), "Друга фраза!".to_string()];
        let phrases = phrases_from_texts(&texts, 5.0);
        assert_eq!(phrases.len(), 2);
        assert_eq!(phrases[0].idx, 0);
        assert_eq!(phrases[0].text, "Перша фраза.");
        assert_eq!(phrases[1].idx, 1);
        assert_eq!(phrases[1].text, "Друга фраза!");
    }
    #[test]
    fn strips_srt_and_vtt_to_plain_text() {
        let srt = "1\n00:00:01,000 --> 00:00:03,000\n<i>Перша</i> фраза.\n\n2\n00:00:03,500 --> 00:00:05,000\nДруга\nлінія.\n";
        assert_eq!(strip_subtitles(srt), "Перша фраза.\nДруга лінія.");
        let vtt = "WEBVTT\n\n00:01.000 --> 00:02.500\nПривіт світ!\n";
        assert_eq!(strip_subtitles(vtt), "Привіт світ!");
        let plain = "Звичайний текст без субтитрів.";
        assert_eq!(strip_subtitles(plain), plain);
    }

    #[test]
    fn keeps_numbers_and_ignores_vtt_blocks_and_labels() {
        let raw = "WEBVTT\r\n\r\nNOTE приватна примітка\r\nне читати\r\n\r\nintro\r\n00:01.000 --> 00:02.500 align:start\r\n2026\r\n\r\nnext\r\n00:04.000 --> 00:05.000\r\nІван &amp; Марія";
        assert_eq!(strip_subtitles(raw), "2026\nІван & Марія");
        assert_eq!(strip_subtitles("\u{feff}Текст --> фінал"), "Текст --> фінал");
    }

    #[test]
    fn reads_windows_utf16_and_keeps_standalone_punctuation() {
        let bytes: Vec<_> = "\u{feff}Голос — це ти.".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let decoded = decode_script(&bytes).unwrap();
        assert_eq!(phrase_from_text(&decoded, 0, 5.).text, "Голос — це ти.");
        assert!(decode_script(&[255, 254, 1]).is_err());
    }
}
