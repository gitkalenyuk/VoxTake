//! Signal processing: levels, pitch (YIN), voice activity, resampling,
//! and the export chain (pause shrinking, compression, loudness).

pub const SR16: u32 = 16_000;

pub fn db(x: f32) -> f32 {
    20.0 * x.max(1e-9).log10()
}

pub fn rms(x: &[f32]) -> f32 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt()
}

pub fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0f32, |m, v| m.max(v.abs()))
}

struct BiquadLpf {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    x1: f64,
    x2: f64,
    y1: f64,
    y2: f64,
}

impl BiquadLpf {
    fn butterworth(sample_rate: f64, cutoff_hz: f64) -> Self {
        let w0 = 2.0 * std::f64::consts::PI * cutoff_hz / sample_rate;
        let cos_w0 = w0.cos();
        let alpha = w0.sin() / std::f64::consts::SQRT_2;
        let a0 = 1.0 + alpha;
        let b1 = (1.0 - cos_w0) / a0;
        let b0 = b1 * 0.5;
        Self {
            b0,
            b1,
            b2: b0,
            a1: -2.0 * cos_w0 / a0,
            a2: (1.0 - alpha) / a0,
            x1: 0.0,
            x2: 0.0,
            y1: 0.0,
            y2: 0.0,
        }
    }

    #[inline]
    fn step(&mut self, x: f32) -> f32 {
        let x0 = x as f64;
        let y0 = self.b0 * x0 + self.b1 * self.x1 + self.b2 * self.x2 - self.a1 * self.y1 - self.a2 * self.y2;
        self.x2 = self.x1;
        self.x1 = x0;
        self.y2 = self.y1;
        self.y1 = y0;
        y0 as f32
    }
}

/// Linear-interpolation resampler with anti-aliasing low-pass filter on downsampling.
pub struct Resampler {
    ratio: f64, // in / out
    pos: f64,
    last: f32,
    lpf: Option<BiquadLpf>,
}

impl Resampler {
    pub fn new(in_rate: u32, out_rate: u32) -> Self {
        let in_rate = in_rate.max(1);
        let out_rate = out_rate.max(1);
        let ratio = in_rate as f64 / out_rate as f64;
        let lpf = (in_rate > out_rate).then(|| BiquadLpf::butterworth(in_rate as f64, 0.45 * out_rate as f64));
        Self { ratio, pos: 0.0, last: 0.0, lpf }
    }
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        if input.is_empty() {
            return;
        }
        if self.ratio == 1.0 {
            out.extend_from_slice(input);
            return;
        }
        let mut prev = self.last;
        // position is measured with index -1 = self.last
        for (k, &sample) in input.iter().enumerate() {
            let cur = match self.lpf.as_mut() {
                Some(f) => f.step(sample),
                None => sample,
            };
            while self.pos <= k as f64 {
                let frac = (self.pos - (k as isize - 1) as f64) as f32;
                out.push(prev + (cur - prev) * frac);
                self.pos += self.ratio;
            }
            prev = cur;
        }
        self.pos -= input.len() as f64;
        self.last = prev;
    }
}

pub fn resample(input: &[f32], in_rate: u32, out_rate: u32) -> Vec<f32> {
    let in_rate = in_rate.max(1);
    let out_rate = out_rate.max(1);
    if in_rate == out_rate {
        return input.to_vec();
    }
    let mut r = Resampler::new(in_rate, out_rate);
    let mut out = Vec::with_capacity(input.len() * out_rate as usize / in_rate as usize + 2);
    r.process(input, &mut out);
    out
}

/// YIN fundamental frequency estimate; None when the frame is unvoiced.
pub fn yin(frame: &[f32], sr: f32, fmin: f32, fmax: f32) -> Option<f32> {
    let max_tau = (sr / fmin) as usize;
    let min_tau = ((sr / fmax) as usize).max(2);
    if frame.len() < max_tau + 64 {
        return None;
    }
    let w = frame.len() - max_tau;
    let mut d = vec![0.0f32; max_tau + 1];
    for tau in 1..=max_tau {
        let mut s = 0.0;
        for j in 0..w {
            let diff = frame[j] - frame[j + tau];
            s += diff * diff;
        }
        d[tau] = s;
    }
    let mut cmnd = vec![1.0f32; max_tau + 1];
    let mut running = 0.0;
    for tau in 1..=max_tau {
        running += d[tau];
        cmnd[tau] = if running > 0.0 { d[tau] * tau as f32 / running } else { 1.0 };
    }
    let mut tau = min_tau;
    while tau < max_tau {
        if cmnd[tau] < 0.15 {
            while tau + 1 < max_tau && cmnd[tau + 1] < cmnd[tau] {
                tau += 1;
            }
            // parabolic interpolation around the minimum
            let (a, b, c) = (cmnd[tau - 1], cmnd[tau], cmnd[tau + 1]);
            let den = a + c - 2.0 * b;
            let shift = if den.abs() > 1e-9 { 0.5 * (a - c) / den } else { 0.0 };
            let t = tau as f32 + shift.clamp(-1.0, 1.0);
            return Some(sr / t);
        }
        tau += 1;
    }
    None
}

/// Pitch track (Hz, NaN when unvoiced) with a hop in samples.
pub fn pitch_track(x: &[f32], sr: u32, hop: usize) -> Vec<f32> {
    if x.len() < 128 || hop == 0 {
        return vec![];
    }
    let frame = 1024usize.min(x.len());
    let gate = (db(rms(x)) - 25.0).max(-55.0);
    let mut out = Vec::new();
    let mut i = 0;
    while i + frame <= x.len() {
        let f = &x[i..i + frame];
        let v = if db(rms(f)) > gate { yin(f, sr as f32, 60.0, 400.0).unwrap_or(f32::NAN) } else { f32::NAN };
        out.push(v);
        i += hop;
    }
    out
}

fn speech_threshold(levels: &[f32]) -> f32 {
    let voice = percentile(levels, 0.95);
    // Let a steady room floor fluctuate without breaking a one-second pause
    // into many isolated 10 ms gaps. On continuous speech, cap the adaptive
    // part well below the loud syllables so soft consonants remain audible.
    let room = percentile(levels, 0.10);
    (voice - 30.).max((room + 6.).min(voice - 22.)).max(-52.)
}

/// Frame-level speech flags (10 ms frames) for 16 kHz audio.
pub fn speech_frames(x: &[f32]) -> (Vec<bool>, usize) {
    let hop = (SR16 / 100) as usize;
    let levels: Vec<f32> = x.chunks(hop).map(|c| db(rms(c))).collect();
    if levels.is_empty() {
        return (vec![], hop);
    }
    let thr = speech_threshold(&levels);
    (levels.iter().map(|l| *l > thr).collect(), hop)
}

/// Silent runs (start_sec, end_sec) inside [from, to] for 16 kHz audio.
pub fn pauses(x: &[f32], from: f32, to: f32, min_len: f32) -> Vec<(f32, f32)> {
    let (flags, hop) = speech_frames(x);
    let fs = hop as f32 / SR16 as f32;
    let mut out = Vec::new();
    let mut start: Option<usize> = None;
    for (i, s) in flags.iter().enumerate() {
        let t = i as f32 * fs;
        if t < from || t > to {
            continue;
        }
        if !s {
            start.get_or_insert(i);
        } else if let Some(st) = start.take() {
            let (a, b) = (st as f32 * fs, i as f32 * fs);
            if b - a >= min_len {
                out.push((a, b));
            }
        }
    }
    out
}

pub fn semitones(a: f32, b: f32) -> f32 {
    12.0 * (b / a).log2()
}

pub fn percentile(v: &[f32], p: f32) -> f32 {
    let mut s: Vec<f32> = v.iter().copied().filter(|x| x.is_finite()).collect();
    if s.is_empty() {
        return f32::NAN;
    }
    s.sort_by(f32::total_cmp);
    let p = p.clamp(0.0, 1.0);
    s[((s.len() - 1) as f32 * p).round() as usize]
}

// ---------------- export chain ----------------

/// Remove [a,b) ranges (seconds) with short crossfades.
pub fn apply_cuts(x: &[f32], sr: u32, cuts: &[(f32, f32)]) -> Vec<f32> {
    let mut cuts: Vec<(usize, usize)> = cuts
        .iter()
        .map(|(a, b)| (((a * sr as f32) as usize).min(x.len()), ((b * sr as f32) as usize).min(x.len())))
        .filter(|(a, b)| b > a)
        .collect();
    cuts.sort();
    let mut pieces: Vec<&[f32]> = Vec::new();
    let mut pos = 0;
    for (a, b) in cuts {
        if a > pos {
            pieces.push(&x[pos..a]);
        }
        pos = pos.max(b);
    }
    if pos < x.len() {
        pieces.push(&x[pos..]);
    }
    join(&pieces, (sr as f32 * 0.008) as usize)
}

/// Concatenate with an equal-power crossfade of `xf` samples.
pub fn join(pieces: &[&[f32]], xf: usize) -> Vec<f32> {
    let mut out: Vec<f32> = Vec::new();
    for p in pieces {
        append(&mut out, p, xf);
    }
    out
}

/// Append one clip, returning its sample-accurate starting offset for subtitles.
pub fn append(out: &mut Vec<f32>, p: &[f32], xf: usize) -> usize {
    let n = xf.min(out.len()).min(p.len());
    let base = out.len() - n;
    for i in 0..n {
        let t = (i as f32 + 0.5) / n as f32;
        let (g_out, g_in) = ((t * std::f32::consts::FRAC_PI_2).cos(), (t * std::f32::consts::FRAC_PI_2).sin());
        out[base + i] = out[base + i] * g_out + p[i] * g_in;
    }
    out.extend_from_slice(&p[n..]);
    base
}

/// Tidy the pauses of a piece of speech:
/// `debreath` turns isolated breaths into pauses and ducks every pause,
/// `max_sec` (when given) shortens the pauses that are longer than the style allows.
pub fn tidy_pauses(x: &[f32], sr: u32, max_sec: Option<f32>, debreath: bool) -> Vec<f32> {
    let x16 = resample(x, sr, SR16);
    let (mut speech, hop) = speech_frames(&x16);
    if speech.is_empty() {
        return x.to_vec();
    }
    let fs = hop as f32 / SR16 as f32;
    let levels: Vec<f32> = x16.chunks(hop).map(|c| db(rms(c))).collect();
    let p95 = percentile(&levels, 0.95);
    if debreath {
        // a breath: a short, quiet, unvoiced island with silence on both sides
        let n = speech.len();
        let mut i = 0;
        while i < n {
            if !speech[i] {
                i += 1;
                continue;
            }
            let a = i;
            while i < n && speech[i] {
                i += 1;
            }
            let b = i;
            let dur = (b - a) as f32 * fs;
            let quiet_before = a == 0 || (a >= 6 && speech[a - 6..a].iter().all(|s| !s));
            let quiet_after = b == n || (b + 6 <= n && speech[b..b + 6].iter().all(|s| !s));
            let peak_lvl = levels[a..b].iter().cloned().fold(f32::MIN, f32::max);
            if (0.12..=0.7).contains(&dur) && quiet_before && quiet_after && peak_lvl < p95 - 16.0 {
                let seg = &x16[a * hop..(b * hop).min(x16.len())];
                let track = pitch_track(seg, SR16, 160);
                let voiced = track.iter().filter(|f| f.is_finite()).count();
                if track.is_empty() || (voiced as f32) < track.len() as f32 * 0.3 {
                    speech[a..b].iter_mut().for_each(|s| *s = false);
                }
            }
        }
    }
    // silent runs in seconds
    let mut runs: Vec<(f32, f32)> = Vec::new();
    let mut start: Option<usize> = None;
    for (i, s) in speech.iter().chain(std::iter::once(&true)).enumerate() {
        if !s {
            start.get_or_insert(i);
        } else if let Some(st) = start.take() {
            runs.push((st as f32 * fs, i as f32 * fs));
        }
    }
    let mut y = x.to_vec();
    if debreath {
        // duck (not mute) what is left of the pauses: no pumping, no dead digital silence
        const FLOOR: f32 = 0.1;
        for (a, b) in runs.iter().filter(|(a, b)| b - a >= 0.15) {
            let (ia, ib) = (((a + 0.02) * sr as f32) as usize, (((b - 0.02) * sr as f32) as usize).min(y.len()));
            if ib <= ia {
                continue;
            }
            let n = ib - ia;
            let ramp = (sr as usize / 80).min(n / 2).max(1);
            for i in 0..n {
                let k = if i < ramp {
                    i as f32 / ramp as f32
                } else if i >= n - ramp {
                    (n - 1 - i) as f32 / ramp as f32
                } else {
                    1.0
                };
                y[ia + i] *= 1.0 - k * (1.0 - FLOOR);
            }
        }
    }
    match max_sec {
        Some(max_sec) => {
            let keep = max_sec / 2.0;
            let cuts: Vec<(f32, f32)> = runs.iter().filter(|(a, b)| b - a > max_sec).map(|(a, b)| (a + keep, b - keep)).collect();
            apply_cuts(&y, sr, &cuts)
        }
        None => y,
    }
}

/// Where the speech really starts near `t` (seconds, 16 kHz audio): the last quiet frame before it.
pub fn refine_start(x16: &[f32], t: f32) -> f32 {
    speech_onset(x16, t, 12)
}

/// When the first word was misheard, an ordinary word space immediately
/// before the first match should not win over the pause between sentences.
pub fn incomplete_start(x16: &[f32], t: f32) -> f32 {
    speech_onset(x16, t, 22)
}

fn speech_onset(x16: &[f32], t: f32, gap: usize) -> f32 {
    // DTW can mark a short first word near its *end*. Look back only as far
    // as a clear attack following a pause, to keep the initial consonant.
    let hop = SR16 as usize / 100;
    let at = ((t * 100.0).round() as usize).min(x16.len() / hop);
    let first = at.saturating_sub(74);
    let last = (at + 8).min(x16.len() / hop);
    let levels: Vec<_> = (first..last).map(|i| db(rms(&x16[i*hop..(i+1)*hop]))).collect();
    if levels.len() >= gap + 5 {
        let threshold = (percentile(&levels, 0.95) - 21.0).max(-55.0);
        for i in (gap..=levels.len() - 5).rev() {
            if first + i > at + 2 || levels[i] < threshold { continue; }
            if levels[i-gap..i].iter().all(|l| *l < threshold)
                && levels[i..i+5].iter().filter(|l| **l >= threshold).count() >= 3
            {
                // Padding helps with soft consonants, but in a clean digital
                // pause the last quiet frame is already a safe boundary.
                let pad = if levels[i-4..i].iter().all(|l| *l < -75.0) { 1 } else { 4 };
                return (first + i - pad) as f32 / 100.0;
            }
        }
    }
    refine_edge(x16, t, -0.14, 0.03, false)
}

/// A final word can be timestamped in the middle of its last syllable or
/// at the end of microphone padding. Use the actual decay into quiet when
/// it is near that word, without crossing a distinct pause into new speech.
pub fn final_word_end(x16: &[f32], t: f32) -> Option<f32> {
    let hop = SR16 as usize / 100;
    let frames = x16.len() / hop;
    let at = ((t * 100.).round() as usize).min(frames);
    if frames < 15 || frames - at > 100 { return None; }
    let first = at.saturating_sub(85);
    let levels: Vec<_> = (first..frames).map(|i| db(rms(&x16[i*hop..(i+1)*hop]))).collect();
    let loud = percentile(&levels, 0.95);
    // Trailing digital padding must not make a noisy room look silent.
    let active: Vec<_> = levels.iter().copied().filter(|v| *v > -80.).collect();
    let room = percentile(&active, 0.10);
    if room > -49. && loud - room >= 18. {
        // A noisy floor may never drop below the absolute quiet threshold.
        // Find a sustained return to that floor following a clear voiced
        // region. One isolated spike is not another syllable.
        let floor = (room + 6.).min(loud - 20.);
        let local = at - first;
        let begin = local.saturating_sub(45).max(10);
        let finish = (local + 40).min(levels.len().saturating_sub(14));
        if let Some(i) = (begin..=finish).find(|&i| {
            levels[i] < floor
                && levels[i.saturating_sub(30)..i].iter().filter(|v| **v > floor + 4.).count() >= 4
                && levels[i..i+14].iter().filter(|v| **v >= floor).count() <= 1
                && levels[i..i+14].iter().all(|v| *v < floor + 6.)
                && !levels[i..local.max(i)].windows(5).any(|s| s.iter().all(|v| *v > floor + 6.))
        }) {
            return Some((first + i + 5) as f32 * 0.01);
        }
    }
    let threshold = (loud - 28.).clamp(-56., -43.);
    let end = levels.iter().rposition(|v| *v >= threshold)? + 1;
    if levels.len() - end < 8 || end < 6 || first + end > at + 50 { return None; }
    if levels[end-6..end].iter().filter(|v| **v >= threshold).count() < 3 { return None; }
    if first + end > at && levels[at-first..end].windows(14).any(|s| s.iter().all(|v| *v < threshold)) {
        return None;
    }
    let pad = if levels[end..end+3].iter().all(|v| *v < -75.) { 1 } else { 3 };
    Some((first + end + pad) as f32 * 0.01)
}

/// Where the speech really ends near `t`: the first quiet frame after it.
pub fn refine_end(x16: &[f32], t: f32) -> f32 {
    // An isolated dip inside a soft word ending is not a boundary. If the
    // speaker pauses, prefer the start of sustained quiet plus a short tail.
    let hop = SR16 as usize / 100;
    let at = ((t * 100.0).round() as usize).min(x16.len() / hop);
    let first = at.saturating_sub(65);
    let last = (at + 40).min(x16.len() / hop);
    let levels: Vec<_> = (first..last).map(|i| db(rms(&x16[i*hop..(i+1)*hop]))).collect();
    if levels.len() >= 14 {
        let threshold = (percentile(&levels, 0.95) - 24.0).max(-55.0);
        for i in at.saturating_sub(first + 3)..=levels.len() - 14 {
            if levels[i..i+14].iter().all(|l| *l < threshold) {
                let tail = if levels[i..i+3].iter().all(|l| *l < -75.0) { 1 } else { 3 };
                return (first + i + tail) as f32 / 100.0;
            }
        }
    }
    refine_edge(x16, t, -0.03, 0.14, true)
}

fn refine_edge(x16: &[f32], t: f32, from: f32, to: f32, earliest: bool) -> f32 {
    let hop = (SR16 / 100) as usize;
    let total = x16.len() / hop;
    let a = (((t + from) * 100.0).floor().max(0.0) as usize).min(total);
    let b = (((t + to) * 100.0).ceil().max(0.0) as usize).min(total);
    if b <= a + 2 {
        return t;
    }
    let lv: Vec<f32> = (a..b).map(|i| db(rms(&x16[i * hop..(i + 1) * hop]))).collect();
    let min = lv.iter().cloned().fold(f32::MAX, f32::min);
    let max = lv.iter().cloned().fold(f32::MIN, f32::max);
    if max - min < 8.0 {
        // no dip to hold on to: speech runs straight through
        return t;
    }
    let quiet = |l: &f32| *l <= min + 3.0;
    let idx = if earliest { lv.iter().position(quiet) } else { lv.iter().rposition(quiet) };
    match idx {
        Some(i) => (a + i) as f32 / 100.0 + 0.005,
        None => t,
    }
}

/// Spectral centroid of the speech frames up to 8 kHz, in Hz.
pub fn centroid(x: &[f32], sr: u32) -> f32 {
    use rustfft::{FftPlanner, num_complex::Complex};
    let n = if sr <= 24_000 { 2048 } else { 4096 };
    if x.len() < n {
        return 0.0;
    }
    let fft = FftPlanner::<f32>::new().plan_fft_forward(n);
    let win: Vec<f32> = (0..n)
        .map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / n as f32).cos())
        .collect();
    let gate = db(rms(x)) - 15.0;
    let max_bin = ((8000.0 * n as f64 / sr as f64).floor() as usize + 1).min(n / 2);
    let mut buf = vec![Complex::new(0.0f32, 0.0); n];
    let (mut num, mut den) = (0.0f64, 0.0f64);
    for frame in x.chunks(n).filter(|c| c.len() == n && db(rms(c)) > gate) {
        for i in 0..n {
            buf[i] = Complex::new(frame[i] * win[i], 0.0);
        }
        fft.process(&mut buf);
        for (k, c) in buf.iter().take(max_bin).enumerate() {
            let freq = k as f64 * sr as f64 / n as f64;
            if freq > 8000.0 {
                break;
            }
            let m = c.norm() as f64;
            num += m * freq;
            den += m;
        }
    }
    if den > 0.0 { (num / den) as f32 } else { 0.0 }
}

/// Spectral centroid of the speech frames of 16 kHz audio, in Hz.
pub fn centroid16(x: &[f32]) -> f32 {
    centroid(x, SR16)
}

/// Gentle spectral noise reduction: per-bin noise floor from the quietest frames, Wiener-style gain.
pub fn denoise(x: &mut [f32], sr: u32, mut progress: impl FnMut(f32) -> anyhow::Result<()>) -> anyhow::Result<()> {
    use rustfft::{FftPlanner, num_complex::Complex};
    let n = if sr <= 24_000 { 1024 } else { 2048 };
    let hop = n / 4;
    if x.len() < n * 4 {
        return Ok(());
    }
    let mut planner = FftPlanner::<f32>::new();
    let fwd = planner.plan_fft_forward(n);
    let inv = planner.plan_fft_inverse(n);
    let win: Vec<f32> = (0..n).map(|i| (0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / n as f32).cos()).sqrt()).collect();
    let frames = (x.len() - n) / hop + 1;
    let bins = n / 2 + 1;
    let mut scratch = vec![Complex::default(); fwd.get_inplace_scratch_len().max(inv.get_inplace_scratch_len())];
    let spectrum = |x: &[f32], f: usize, buf: &mut [Complex<f32>], scratch: &mut [Complex<f32>]| {
        for i in 0..n {
            buf[i] = Complex::new(x[f * hop + i] * win[i], 0.0);
        }
        fwd.process_with_scratch(buf, scratch);
    };
    // noise floor: the 10th percentile of each bin over (at most 1500) frames
    let step = (frames / 1500).max(1);
    let mut mags: Vec<Vec<f32>> = vec![Vec::with_capacity(frames / step + 1); bins];
    let mut buf = vec![Complex::new(0.0f32, 0.0); n];
    let mut f = 0;
    while f < frames {
        spectrum(x, f, &mut buf, &mut scratch);
        for k in 0..bins {
            mags[k].push(buf[k].norm());
        }
        f += step;
    }
    let noise: Vec<f32> = mags.iter().map(|m| percentile(m, 0.1)).collect();
    drop(mags);

    const FLOOR: f32 = 0.25; // never more than 12 dB of reduction
    // At frame f, all samples before f * hop have been consumed. Keep just
    // one overlap-add window and overwrite the finished prefix of x.
    let mut out = vec![0.0f32; n];
    let mut norm = vec![0.0f32; n];
    let mut prev = vec![1.0f32; bins];
    for f in 0..frames {
        if f % 128 == 0 { progress(f as f32 / frames as f32)?; }
        spectrum(x, f, &mut buf, &mut scratch);
        for k in 0..bins {
            let snr = buf[k].norm() / (noise[k] * 5.0 + 1e-9);
            let g = (snr * snr / (1.0 + snr * snr)).max(FLOOR);
            // fast attack, slow release: no musical noise
            let g = g.max(prev[k] * 0.8);
            prev[k] = g;
            buf[k] *= g;
            if k > 0 && k < n / 2 {
                buf[n - k] *= g;
            }
        }
        inv.process_with_scratch(&mut buf, &mut scratch);
        for i in 0..n {
            out[i] += buf[i].re / n as f32 * win[i];
            norm[i] += win[i] * win[i];
        }
        let ready = if f + 1 == frames { n } else { hop };
        for i in 0..ready {
            if norm[i] > 1e-3 { x[f * hop + i] = out[i] / norm[i]; }
        }
        for window in [&mut out, &mut norm] {
            window.copy_within(hop.., 0);
            window[n - hop..].fill(0.0);
        }
    }
    progress(1.)
}

/// Tilt the tone toward the brightness of the style with one high shelf (at most 5 dB either way).
/// Returns the gain that was applied, in dB.
pub fn match_tone(x: &mut [f32], sr: u32, target_centroid_hz: f32) -> f32 {
    if target_centroid_hz <= 0.0 {
        return 0.0;
    }
    let cur = centroid(x, sr);
    if cur <= 0.0 {
        return 0.0;
    }
    let gain_db = ((target_centroid_hz / cur).log2() * 10.0).clamp(-5.0, 5.0);
    if gain_db.abs() < 0.5 {
        return 0.0;
    }
    // RBJ high shelf at 2.5 kHz
    let a = 10f32.powf(gain_db / 40.0);
    let w0 = 2.0 * std::f32::consts::PI * 2500.0 / sr as f32;
    let (sn, cs) = (w0.sin(), w0.cos());
    let alpha = sn / 2.0 * std::f32::consts::SQRT_2;
    let k = 2.0 * a.sqrt() * alpha;
    let b0 = a * ((a + 1.0) + (a - 1.0) * cs + k);
    let b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cs);
    let b2 = a * ((a + 1.0) + (a - 1.0) * cs - k);
    let a0 = (a + 1.0) - (a - 1.0) * cs + k;
    let a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cs);
    let a2 = (a + 1.0) - (a - 1.0) * cs - k;
    let (b0, b1, b2, a1, a2) = (b0 / a0, b1 / a0, b2 / a0, a1 / a0, a2 / a0);
    let (mut x1, mut x2, mut y1, mut y2) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
    for s in x.iter_mut() {
        let y = b0 * *s + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
        x2 = x1;
        x1 = *s;
        y2 = y1;
        y1 = y;
        *s = y;
    }
    gain_db
}

/// Feed-forward compressor sized from the dynamic range of the style.
pub fn compress(x: &mut [f32], sr: u32, dynamic_range_db: f32, mut progress: impl FnMut(f32) -> anyhow::Result<()>) -> anyhow::Result<()> {
    let ratio = if dynamic_range_db <= 6.0 { 4.0 } else if dynamic_range_db <= 10.0 { 2.5 } else { 1.6 };
    let level = db(rms(x));
    let thr = level - (dynamic_range_db * 0.6).max(3.0);
    let att = (-1.0 / (0.005 * sr as f32)).exp();
    let rel = (-1.0 / (0.090 * sr as f32)).exp();
    let mut env = 0.0f32;
    let len = x.len();
    for (i, s) in x.iter_mut().enumerate() {
        if i % 262_144 == 0 { progress(i as f32 / len as f32)?; }
        let lvl = s.abs();
        env = if lvl > env { att * env + (1.0 - att) * lvl } else { rel * env + (1.0 - rel) * lvl };
        let e_db = db(env);
        let gain_db = if e_db > thr { (thr - e_db) * (1.0 - 1.0 / ratio) } else { 0.0 };
        *s *= 10f32.powf(gain_db / 20.0);
    }
    progress(1.)
}

/// 2nd-order Butterworth high-pass filter to attenuate low-frequency rumble and plosives.
pub fn highpass(x: &mut [f32], sr: u32, cutoff_hz: f32) {
    if x.is_empty() || sr == 0 || cutoff_hz <= 0.0 || cutoff_hz >= sr as f32 * 0.45 {
        return;
    }
    let w0 = 2.0 * std::f64::consts::PI * cutoff_hz as f64 / sr as f64;
    let cos_w0 = w0.cos();
    let alpha = w0.sin() / std::f64::consts::SQRT_2;
    let a0 = 1.0 + alpha;
    let b0 = ((1.0 + cos_w0) * 0.5) / a0;
    let b1 = -(1.0 + cos_w0) / a0;
    let b2 = b0;
    let a1 = (-2.0 * cos_w0) / a0;
    let a2 = (1.0 - alpha) / a0;
    let (mut x1, mut x2, mut y1, mut y2) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for s in x.iter_mut() {
        let x0 = *s as f64;
        let y0 = b0 * x0 + b1 * x1 + b2 * x2 - a1 * y1 - a2 * y2;
        x2 = x1;
        x1 = x0;
        y2 = y1;
        y1 = y0;
        *s = y0 as f32;
    }
}

/// Measure integrated loudness in LUFS using EBU R128.
pub fn integrated_lufs(x: &[f32], sr: u32) -> Option<f32> {
    if x.is_empty() || sr == 0 {
        return None;
    }
    let mut m = ebur128::EbuR128::new(1, sr, ebur128::Mode::I).ok()?;
    m.add_frames_f32(x).ok()?;
    let l = m.loudness_global().ok()? as f32;
    l.is_finite().then_some(l)
}

/// Normalise to integrated LUFS, then keep peaks under -1 dBFS.
pub fn loudness_normalize(x: &mut [f32], sr: u32, target_lufs: f32) {
    if let Some(l) = integrated_lufs(x, sr) {
        let g = 10f32.powf((target_lufs - l) / 20.0);
        x.iter_mut().for_each(|s| *s *= g);
    }
    limit(x);
}

/// Soft limiter: nothing above -1 dBFS.
pub fn limit(x: &mut [f32]) {
    let ceiling = 10f32.powf(-1.0 / 20.0);
    let k = ceiling * 0.9;
    for s in x.iter_mut() {
        let a = s.abs();
        if a > k {
            let limited = k + (ceiling - k) * ((a - k) / (ceiling - k)).tanh();
            *s = limited.copysign(*s);
        }
    }
}

/// A manual cut can land midway through a waveform. Ease the transition
/// to silence over 3 ms, without moving any sample or subtitle timestamp.
pub fn fade_file_edges(x: &mut [f32], sr: u32) {
    let n = (sr as usize * 3 / 1000).min(x.len() / 2);
    for i in 0..n {
        let gain = 0.5 - 0.5 * (std::f32::consts::PI * i as f32 / n as f32).cos();
        x[i] *= gain;
        x[x.len() - 1 - i] *= gain;
    }
}

/// Downsampled peaks for drawing a waveform.
pub fn peaks(x: &[f32], n: usize) -> Vec<f32> {
    if x.is_empty() || n == 0 {
        return vec![];
    }
    let step = (x.len() as f32 / n as f32).max(1.0);
    (0..n.min(x.len()))
        .map(|i| {
            let a = (i as f32 * step) as usize;
            let b = (((i + 1) as f32 * step) as usize).min(x.len()).max(a + 1);
            peak(&x[a..b])
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn tone(freq: f32, secs: f32, sr: u32, amp: f32) -> Vec<f32> {
        (0..(secs * sr as f32) as usize).map(|i| (2.0 * std::f32::consts::PI * freq * i as f32 / sr as f32).sin() * amp).collect()
    }
    #[test]
    fn yin_finds_200hz() {
        let f = yin(&tone(200.0, 0.064, 16000, 1.0), 16000.0, 60.0, 400.0).unwrap();
        assert!((f - 200.0).abs() < 2.0, "{f}");
    }
    #[test]
    fn resample_len() {
        let y = resample(&vec![0.0; 48000], 48000, 16000);
        assert!((y.len() as i64 - 16000).abs() <= 2);
    }
    #[test]
    fn resample_attenuates_aliasing_high_freq() {
        let high = tone(12_000.0, 0.5, 48_000, 1.0);
        let low = tone(1_000.0, 0.5, 48_000, 1.0);
        let mut r_high = Resampler::new(48_000, 16_000);
        let mut high_out = Vec::new();
        for chunk in high.chunks(1024) {
            r_high.process(chunk, &mut high_out);
        }
        let mut r_low = Resampler::new(48_000, 16_000);
        let mut low_out = Vec::new();
        for chunk in low.chunks(1024) {
            r_low.process(chunk, &mut low_out);
        }
        let skip = 200;
        let high_ratio = rms(&high_out[skip..]) / rms(&high);
        let low_ratio = rms(&low_out[skip..]) / rms(&low);
        assert!(high_ratio < 0.4, "12 kHz should be attenuated, got ratio {high_ratio}");
        assert!(low_ratio > 0.95, "1 kHz passband should be preserved, got ratio {low_ratio}");
    }
    #[test]
    fn long_pause_is_shortened() {
        let sr = 16000;
        let mut x = tone(180.0, 1.0, sr, 0.5);
        x.extend(vec![0.0; sr as usize]);
        x.extend(tone(180.0, 1.0, sr, 0.5));
        let y = tidy_pauses(&x, sr, Some(0.2), true);
        let secs = y.len() as f32 / sr as f32;
        assert!((secs - 2.2).abs() < 0.08, "{secs}");
    }
    #[test]
    fn denoise_lowers_hiss_keeps_tone() {
        let sr = 16000;
        let mut seed = 1u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            ((seed >> 8) as f32 / 8_388_608.0 - 1.0) * 0.01
        };
        let mut x: Vec<f32> = (0..sr as usize).map(|_| noise()).collect();
        x.extend(tone(300.0, 1.0, sr, 0.4).iter().map(|s| s + noise()));
        let mut y = x.clone();
        denoise(&mut y, sr, |_| Ok(())).unwrap();
        let (hiss_in, hiss_out) = (rms(&x[2000..12000]), rms(&y[2000..12000]));
        let (tone_in, tone_out) = (rms(&x[20000..30000]), rms(&y[20000..30000]));
        assert!(hiss_out < hiss_in * 0.6, "{hiss_in} -> {hiss_out}");
        assert!((tone_out / tone_in - 1.0).abs() < 0.1, "{tone_in} -> {tone_out}");
    }
    #[test]
    fn tone_match_brightens() {
        let sr = 16000;
        let mut x: Vec<f32> = tone(200.0, 1.0, sr, 0.3).iter().zip(tone(3000.0, 1.0, sr, 0.03)).map(|(a, b)| a + b).collect();
        let before = centroid16(&x);
        let g = match_tone(&mut x, sr, before * 1.5);
        assert!(g > 0.5 && centroid16(&x) > before);
    }
    #[test]
    fn centroid_48k_matches_16k_and_caps_at_8khz() {
        let sr = 48_000;
        let x48: Vec<f32> = tone(200.0, 1.0, sr, 0.3)
            .iter()
            .zip(tone(3000.0, 1.0, sr, 0.03))
            .zip(tone(12000.0, 1.0, sr, 0.2))
            .map(|((a, b), c)| a + b + c)
            .collect();
        let x48_sub: Vec<f32> = tone(200.0, 1.0, sr, 0.3).iter().zip(tone(3000.0, 1.0, sr, 0.03)).map(|(a, b)| a + b).collect();
        let c_with_hf = centroid(&x48, sr);
        let c_no_hf = centroid(&x48_sub, sr);
        let c16 = centroid16(&resample(&x48_sub, sr, SR16));
        assert!((c_with_hf - c_no_hf).abs() < 20.0, "12 kHz energy should be excluded: {c_with_hf} vs {c_no_hf}");
        assert!((c_no_hf - c16).abs() < 50.0, "48k centroid should match 16k centroid: {c_no_hf} vs {c16}");
    }
    #[test]
    fn a_fluctuating_noise_floor_does_not_break_up_pauses() {
        let mut levels = vec![-11.; 300];
        levels.extend([-42., -40., -37., -39.].repeat(25));
        let gate = speech_threshold(&levels);
        assert!(levels[300..].iter().all(|l| *l < gate));
        assert!(gate < -32.);
        assert_eq!(speech_threshold(&[-10., -11., -12., -10., -10.]), -32.);
        assert_eq!(speech_threshold(&[-90., -40., -10., -15., -12.]), -40.);
    }

    #[test]
    fn edges_snap_to_silence() {
        let sr = 16000;
        let mut x = vec![0.0; 3200];
        x.extend(tone(200.0, 0.5, sr, 0.5));
        x.extend(vec![0.0; 3200]);
        assert!((refine_start(&x, 0.25) - 0.2).abs() < 0.03);
        assert!((refine_end(&x, 0.63) - 0.7).abs() < 0.03);
    }
    #[test]
    fn terminal_word_over_room_noise_keeps_a_tail_without_following_the_noise() {
        let hop = SR16 as usize / 100;
        let mut x = vec![0.012; 150 * hop];
        x[10*hop..86*hop].fill(0.35);
        x[93*hop..94*hop].fill(0.027);
        for at in [0.78, 0.90, 1.13] {
            let end = final_word_end(&x, at).unwrap();
            assert!((0.89..0.94).contains(&end), "{at} -> {end}");
        }
        x[93*hop..120*hop].fill(0.18);
        assert!(final_word_end(&x, 1.17).unwrap() >= 1.20);
    }

    #[test]
    fn terminal_word_uses_sustained_decay_and_does_not_cross_a_pause() {
        let hop = SR16 as usize / 100;
        let mut x = vec![0.001; 150 * hop];
        x[10*hop..63*hop].fill(0.35);
        x[63*hop..86*hop].fill(0.035);
        let trimmed = &x[..96*hop];
        let a = final_word_end(trimmed, 0.50).unwrap();
        let b = final_word_end(&x, 1.49).unwrap();
        assert!((0.86..0.91).contains(&a));
        assert!((a - b).abs() < 0.01);
        x[105*hop..115*hop].fill(0.3);
        assert_eq!(final_word_end(&x, 0.80), None);
        assert_eq!(final_word_end(&[], 0.), None);
    }
    #[test]
    fn speech_edges_keep_a_short_attack_and_a_quiet_ending() {
        let hop = SR16 as usize / 100;
        let mut x = vec![0.001; 150 * hop];
        x[30*hop..64*hop].fill(0.25);
        x[65*hop..76*hop].fill(0.025);
        assert!(refine_start(&x, 0.68) <= 0.30);
        assert!(refine_end(&x, 0.64) >= 0.76);
        assert!(refine_end(&x, 0.64) < 0.90);
        assert_eq!(refine_start(&[], 0.), 0.);
        assert_eq!(refine_end(&[], 0.), 0.);
    }

    #[test]
    fn percentile_ignores_nan() {
        assert!(percentile(&[], 0.5).is_nan());
        assert!(percentile(&[f32::NAN, f32::INFINITY], 0.5).is_nan());
        assert_eq!(percentile(&[f32::NAN, 10.0, 20.0, 30.0], 0.5), 20.0);
    }
    #[test]
    fn pitch_track_empty_safe() {
        assert!(pitch_track(&[], 16_000, 320).is_empty());
        assert!(pitch_track(&[0.1; 100], 16_000, 320).is_empty());
        assert!(pitch_track(&[0.1; 2048], 16_000, 0).is_empty());
    }
    #[test]
    fn file_edges_are_smooth_and_leave_the_middle_untouched() {
        for rate in [16_000, 44_100, 48_000, 96_000] {
            let mut x = vec![-0.4; rate as usize];
            fade_file_edges(&mut x, rate);
            assert_eq!(x[0], 0.);
            assert_eq!(*x.last().unwrap(), 0.);
            let n = rate as usize * 3 / 1000;
            assert!(x[..n].windows(2).all(|p| p[0] >= p[1]));
            assert!(x[x.len()-n..].windows(2).all(|p| p[0] <= p[1]));
            assert!(x[n..x.len()-n].iter().all(|v| *v == -0.4));
        }
        fade_file_edges(&mut [], 16_000);
        fade_file_edges(&mut [0.2], 16_000);
    }

    #[test]
    fn highpass_attenuates_rumble_keeps_voice() {
        let sr = 16_000;
        let mut rumble = tone(25.0, 1.0, sr, 0.5);
        let mut voice = tone(220.0, 1.0, sr, 0.5);
        let rumble_in = rms(&rumble[1000..]);
        let voice_in = rms(&voice[1000..]);
        highpass(&mut rumble, sr, 80.0);
        highpass(&mut voice, sr, 80.0);
        assert!(rms(&rumble[1000..]) < rumble_in * 0.2);
        assert!(rms(&voice[1000..]) > voice_in * 0.95);
    }
}
