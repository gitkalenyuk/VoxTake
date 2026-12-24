//! Match recognised words to the script phrase, find restarts (repeats)
//! and decide which of two readings of the same words to keep.

use crate::text::{WordMark, normalize};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HeardWord {
    pub text: String,
    pub norm: String,
    pub start: f32,
    pub end: f32,
}

impl HeardWord {
    pub fn new(text: &str, start: f32, end: f32) -> Self {
        Self { text: text.trim().to_string(), norm: normalize(text), start, end }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Alignment {
    /// for each script word: the heard word kept for it
    pub matched: Vec<Option<usize>>,
    /// highest script word reached (for the prompter highlight)
    pub reached: Option<usize>,
    /// audio ranges (seconds, take-relative) to remove: repeated readings
    pub cuts: Vec<(f32, f32)>,
    pub repeats: usize,
    pub extra_words: Vec<String>,
    pub fillers: Vec<String>,
    /// script words a miss counts for, and how many of them were heard
    pub hard_total: usize,
    pub hard_matched: usize,
}

impl Alignment {
    pub fn accuracy(&self) -> f32 {
        if self.matched.is_empty() {
            return 0.0;
        }
        if self.hard_total > 0 {
            return self.hard_matched as f32 / self.hard_total as f32;
        }
        self.matched.iter().filter(|m| m.is_some()).count() as f32 / self.matched.len() as f32
    }
    pub fn missing(&self, script: &[WordMark]) -> Vec<String> {
        self.matched
            .iter()
            .enumerate()
            .filter(|(i, m)| m.is_none() && !script[*i].soft)
            .map(|(i, _)| script[i].text.clone())
            .collect()
    }
}

pub const FILLERS: &[&str] = &[
    "э", "ээ", "эээ", "эм", "мм", "ммм", "ну", "е", "ее", "еее", "ем", "uh", "um", "uhm", "erm", "hmm",
];

fn lev(a: &[char], b: &[char]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let c = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + c);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// fuzzy word equality, tolerant to recogniser spelling and endings
pub fn similar(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (ca, cb): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let n = ca.len().max(cb.len());
    if n <= 2 {
        return false;
    }
    let d = lev(&ca, &cb);
    (1.0 - d as f32 / n as f32) >= if n <= 4 { 0.74 } else { 0.68 }
}

struct Restart {
    /// first script word of the repeat
    from: usize,
    /// last script word read before the restart
    upto: usize,
    /// start of the earlier reading of `from`
    old_start: f32,
    /// end of the earlier reading of `upto`
    old_end: f32,
    /// heard index where the new reading starts
    new_heard: usize,
}

/// Align heard words to the script. `target_rate` (syllables/s) chooses the
/// better of two readings when the reader repeated a piece.
pub fn align(script: &[WordMark], heard: &[HeardWord], target_rate: f32) -> Alignment {
    let mut out = Alignment { matched: vec![None; script.len()], ..Default::default() };
    // every reading of every script word, in order
    let mut occ: Vec<Vec<usize>> = vec![Vec::new(); script.len()];
    let mut restarts: Vec<Restart> = Vec::new();
    let mut p = 0usize; // next expected script word

    let chars = |w: &str| w.chars().count();
    // Consecutive takes overlap. The previous line can end with several words
    // from the middle of this one. Prefer a confirmed opening over that suffix,
    // but keep genuine restarts when there was already an opening word.
    let prefix = script.len().min(3);
    let opening = (prefix >= 2).then(|| {
        heard.windows(prefix).position(|run| {
            run[0].norm == script[0].norm && run[1..].iter().zip(&script[1..]).all(|(a,b)| similar(&a.norm, &b.norm))
        })
    }).flatten();
    // A missed first word still leaves a reliable anchor when at least
    // three consecutive tokens agree exactly. Do not mark the missing
    // word correct, or skip a genuine first attempt at this sentence.
    let skip = opening.or_else(|| {
        (script.len() >= 4).then(|| heard.windows(3).position(|run| {
            run.iter().zip(&script[1..4]).all(|(a, b)| a.norm == b.norm)
        })).flatten()
    }).filter(|&i| !heard[..i].iter().any(|w| similar(&w.norm, &script[0].norm))).unwrap_or(0);
    for (hi, h) in heard.iter().enumerate() {
        if h.norm.is_empty() {
            continue;
        }
        if hi < skip && !FILLERS.contains(&h.norm.as_str()) {
            out.extra_words.push(h.text.clone());
            continue;
        }
        if FILLERS.contains(&h.norm.as_str()) && !script.get(p).is_some_and(|w| w.norm == h.norm) {
            out.fillers.push(h.text.clone());
            continue;
        }
        let next = heard[hi + 1..].iter().map(|w| w.norm.as_str()).find(|n| !n.is_empty() && !FILLERS.contains(n)).unwrap_or("");
        let next_is = |j: usize| script.get(j).map(|n| similar(&n.norm, next)).unwrap_or(false);
        // the expected word
        if p < script.len() && similar(&script[p].norm, &h.norm) {
            occ[p].push(hi);
            p += 1;
            continue;
        }
        // a few words skipped: a short word alone proves nothing, the next one must agree too
        let fwd = (p + 1..(p + 4).min(script.len())).find(|&j| similar(&script[j].norm, &h.norm) && (chars(&h.norm) >= 4 || next_is(j + 1)));
        if let Some(j) = fwd {
            occ[j].push(hi);
            p = j + 1;
            continue;
        }
        // re-sync after a gap the recogniser skipped: two words in a row must agree
        let resync = ((p + 4)..script.len().min(p + 60)).find(|&j| similar(&script[j].norm, &h.norm) && next_is(j + 1));
        if let Some(j) = resync {
            occ[j].push(hi);
            p = j + 1;
            continue;
        }
        // backward: the reader went back to re-read. Two words in a row, or the word just read said again.
        let back_from = p.saturating_sub(12);
        let back = (back_from..p)
            .rev()
            .find(|&j| !occ[j].is_empty() && similar(&script[j].norm, &h.norm) && (next_is(j + 1) || (j + 1 == p && chars(&h.norm) >= 4)));
        if let Some(j) = back {
            // the earlier reading of j..p-1
            let old_first = *occ[j].last().unwrap();
            let upto = (j..p).rev().find(|&k| !occ[k].is_empty()).unwrap_or(j);
            let old_last = *occ[upto].last().unwrap();
            restarts.push(Restart { from: j, upto, old_start: heard[old_first].start, old_end: heard[old_last].end, new_heard: hi });
            occ[j].push(hi);
            p = j + 1;
            continue;
        }
        out.extra_words.push(h.text.clone());
    }

    out.repeats = restarts.len();
    let syl = |a: usize, b: usize| script[a..=b].iter().map(|w| w.syl).sum::<u32>() as f32;

    // resolve restarts
    for (ri, r) in restarts.iter().enumerate() {
        let new_start = heard[r.new_heard].start;
        // the new reading of `upto`, read after the restart
        let new_end = occ[r.upto].iter().copied().filter(|&i| i >= r.new_heard).map(|i| heard[i].end).next();
        match new_end {
            None => {
                // the re-reading never got as far as the first one: it is the piece to drop
                let until = restarts.get(ri + 1).map(|n| heard[n.new_heard].start).unwrap_or_else(|| heard.last().map(|w| w.end).unwrap_or(new_start));
                out.cuts.push((new_start, until));
                for k in r.from..=r.upto {
                    if let Some(&i) = occ[k].iter().rev().find(|&&i| i < r.new_heard) {
                        out.matched[k] = Some(i);
                    }
                }
            }
            Some(ne) => {
                // a re-read is the better one by default; the first reading wins only when
                // it is a real piece (3+ words) and clearly closer to the tempo of the style
                let n = syl(r.from, r.upto);
                let old_dev = (n / (r.old_end - r.old_start).max(0.05) - target_rate).abs();
                let new_dev = (n / (ne - new_start).max(0.05) - target_rate).abs();
                let keep_old = r.upto - r.from >= 2 && old_dev + target_rate * 0.15 < new_dev;
                if keep_old {
                    out.cuts.push((r.old_end, ne));
                    for k in r.from..=r.upto {
                        if let Some(&i) = occ[k].iter().rev().find(|&&i| i < r.new_heard) {
                            out.matched[k] = Some(i);
                        }
                    }
                } else {
                    out.cuts.push((r.old_start, new_start));
                    for k in r.from..=r.upto {
                        if let Some(&i) = occ[k].iter().find(|&&i| i >= r.new_heard) {
                            out.matched[k] = Some(i);
                        }
                    }
                }
            }
        }
    }
    for k in 0..script.len() {
        if out.matched[k].is_none() {
            out.matched[k] = occ[k].last().copied();
        }
    }
    out.reached = (0..script.len()).rev().find(|&k| !occ[k].is_empty());
    out.hard_total = script.iter().filter(|w| !w.soft).count();
    out.hard_matched = script.iter().zip(out.matched.iter()).filter(|(w, m)| !w.soft && m.is_some()).count();
    out.cuts = merge(out.cuts);
    out
}

fn merge(mut v: Vec<(f32, f32)>) -> Vec<(f32, f32)> {
    v.retain(|(a, b)| a.is_finite() && b.is_finite() && b > a);
    v.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<(f32, f32)> = Vec::new();
    for (a, b) in v {
        if let Some(l) = out.last_mut()
            && a <= l.1
        {
            l.1 = l.1.max(b);
            continue;
        }
        out.push((a, b));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::text::phrase_from_text;

    fn heard(words: &[(&str, f32, f32)]) -> Vec<HeardWord> {
        words.iter().map(|(t, a, b)| HeardWord::new(t, *a, *b)).collect()
    }

    #[test]
    fn overlapping_tail_cannot_hide_a_confirmed_phrase_opening() {
        let p = phrase_from_text("Слухай, як співає вітер у горах восени.", 0, 6.0);
        let h: Vec<_> = "вітер у горах навесні слухай як співає вітер у горах восени"
            .split_whitespace().enumerate().map(|(i,w)| HeardWord::new(w, i as f32, (i+1) as f32)).collect();
        let a = align(&p.words, &h, 6.);
        assert_eq!(a.accuracy(), 1.);
        assert_eq!(a.matched[0], Some(4));
        assert_eq!(a.repeats, 0);
        assert!(a.cuts.is_empty());
    }

    #[test]
    fn a_missed_first_word_does_not_make_an_overlapping_tail_the_opening() {
        let p = phrase_from_text("Ask what you can do for your country.", 0, 5.);
        let h: Vec<_> = "country can do for you as what you can do for your country"
            .split_whitespace().enumerate().map(|(i,w)| HeardWord::new(w, i as f32, (i+1) as f32)).collect();
        let a = align(&p.words, &h, 5.);
        assert_eq!(a.matched[0], None);
        assert_eq!(a.matched[1], Some(6));
        assert_eq!(a.hard_matched, 7);
        assert_eq!(a.missing(&p.words), ["Ask"]);
        assert!(a.cuts.is_empty());
    }

    #[test]
    fn intentional_interjection_is_not_a_stumble() {
        let p = phrase_from_text("Ну що, почнемо?", 0, 6.0);
        let h = heard(&[("Ну", 0., 0.1), ("що", 0.1, 0.3), ("почнемо", 0.4, 1.)]);
        let a = align(&p.words, &h, 6.);
        assert!(a.fillers.is_empty());
        assert_eq!(a.accuracy(), 1.);
    }

    #[test]
    fn repeat_is_cut() {
        let p = phrase_from_text("І так вони зрозуміли що це було неправдою", 0, 6.0);
        let h = heard(&[
            ("І", 0.0, 0.1), ("так", 0.1, 0.3), ("вони", 0.3, 0.6), ("зрозуміли", 0.6, 1.1), ("що", 1.1, 1.2),
            ("це", 1.2, 1.3), ("було", 1.3, 1.5), ("непра", 1.5, 1.8),
            ("це", 2.2, 2.3), ("було", 2.3, 2.5), ("неправдою", 2.5, 3.0),
        ]);
        let a = align(&p.words, &h, 6.0);
        assert_eq!(a.repeats, 1);
        assert_eq!(a.accuracy(), 1.0);
        assert_eq!(a.cuts.len(), 1);
        assert!((a.cuts[0].0 - 1.2).abs() < 1e-3 && (a.cuts[0].1 - 2.2).abs() < 1e-3, "{:?}", a.cuts);
    }

    #[test]
    fn hallucinated_tail_is_not_a_restart() {
        let p = phrase_from_text("Он убил автостопщика, поддавшись импульсу не отпускать человека, который согласился разделить одиночество.", 0, 6.0);
        let mut words: Vec<(String, f32, f32)> = p.words.iter().enumerate().map(|(i, w)| (w.text.clone(), i as f32 * 0.4, i as f32 * 0.4 + 0.35)).collect();
        let t = words.len() as f32 * 0.4;
        for (k, w) in ["После", "этого", "он", "не", "мог", "снять"].iter().enumerate() {
            words.push((w.to_string(), t + k as f32 * 0.3, t + k as f32 * 0.3 + 0.25));
        }
        let h: Vec<HeardWord> = words.iter().map(|(w, a, b)| HeardWord::new(w, *a, *b)).collect();
        let a = align(&p.words, &h, 6.0);
        assert_eq!(a.repeats, 0, "{:?}", a.cuts);
        assert!(a.cuts.is_empty());
        assert_eq!(a.accuracy(), 1.0);
    }

    #[test]
    fn unfinished_reread_is_dropped() {
        let p = phrase_from_text("Схема была отработана до полного автоматизма.", 0, 6.0);
        let h = heard(&[
            ("Схема", 0.0, 0.4), ("была", 0.4, 0.7), ("отработана", 0.7, 1.3), ("до", 1.3, 1.4), ("полного", 1.4, 1.8), ("автоматизма", 1.8, 2.5),
            ("была", 2.9, 3.2), ("отработана", 3.2, 3.8),
        ]);
        let a = align(&p.words, &h, 6.0);
        assert_eq!(a.accuracy(), 1.0);
        assert_eq!(a.cuts, vec![(2.9, 3.8)]);
        assert_eq!(a.matched[5], Some(5));
    }

    #[test]
    fn leading_words_of_previous_phrase_are_extras() {
        let p = phrase_from_text("и бороться с тяжелым алкоголизмом, но тьма внутри лишь набирала силу.", 0, 6.0);
        let h = heard(&[
            ("служить", 0.0, 0.3), ("в", 0.3, 0.35), ("армии", 0.35, 0.8),
            ("и", 0.8, 0.9), ("бороться", 0.9, 1.4), ("с", 1.4, 1.5), ("тяжелым", 1.5, 1.9), ("алкоголизмом", 1.9, 2.6),
            ("но", 2.6, 2.7), ("тьма", 2.7, 3.0), ("внутри", 3.0, 3.4), ("лишь", 3.4, 3.6), ("набирала", 3.6, 4.1), ("силу", 4.1, 4.5),
        ]);
        let a = align(&p.words, &h, 6.0);
        assert_eq!(a.accuracy(), 1.0);
        assert!(a.cuts.is_empty(), "{:?}", a.cuts);
        assert_eq!(a.matched[0], Some(3));
    }

    #[test]
    fn numbers_and_abbreviations_do_not_fail_a_phrase() {
        let p = phrase_from_text("Канал vlog 4u збирає близько 400 млн переглядів щотижня.", 0, 6.0);
        assert!(p.words[1].soft && p.words[2].soft && p.words[5].soft && p.words[6].soft);
        let h = heard(&[("Канал", 0.0, 0.4), ("влог", 0.4, 0.7), ("фор", 0.7, 0.9), ("ю", 0.9, 1.0), ("збирає", 1.0, 1.5), ("близько", 1.5, 2.0), ("чотириста", 2.0, 2.6), ("мільйонів", 2.6, 3.2), ("переглядів", 3.2, 3.8), ("щотижня", 3.8, 4.4)]);
        let a = align(&p.words, &h, 6.0);
        assert_eq!(a.accuracy(), 1.0);
        assert!(a.missing(&p.words).is_empty());
        assert_eq!(a.reached, Some(8));
    }

    #[test]
    fn missing_word() {
        let p = phrase_from_text("Схема была отработана до автоматизма.", 0, 6.0);
        let h = heard(&[("Схема", 0.0, 0.4), ("отработана", 0.5, 1.0), ("до", 1.0, 1.1), ("автоматизма", 1.1, 1.8)]);
        let a = align(&p.words, &h, 6.0);
        assert_eq!(a.missing(&p.words), vec!["была".to_string()]);
    }
}
