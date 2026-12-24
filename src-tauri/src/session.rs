//! The karaoke engine: follows the reader through the phrases, closes takes,
//! checks them, rolls back without stopping, and keeps the good takes.

use crate::align::{self, Alignment, HeardWord};
use crate::audio::{self, Capture};
use crate::cloud::{self, CloudCfg};
use crate::dsp::{self, Resampler, SR16};
use crate::project::{ClipOrigin, Project, TakeMeta, write_wav};
use crate::settings::Settings;
use crate::stt::{Job, Stt};
use crate::style::Style;
use crate::take;
use anyhow::{Result, anyhow};
use crossbeam_channel::{Receiver, Sender, TryRecvError, bounded, unbounded};
use parking_lot::Mutex;
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Events go out through this (the Tauri app handle in the app, a collector in tests).
pub type Emit = Arc<dyn Fn(&str, serde_json::Value) + Send + Sync>;

const SEC: usize = SR16 as usize;

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Idle,
    Recording,
    Paused,
}

#[derive(Serialize, Clone)]
pub struct StateEvent {
    pub mode: Mode,
    pub phrase: usize,
    pub phrases: usize,
    pub covered: usize,
    /// seconds into the session when the current take began
    pub take_started: Option<f32>,
    pub device: Option<String>,
    pub model_ready: bool,
    pub ready: bool,
    pub engine: String,
    pub recognizer_device: String,
    /// takes still waiting for their verdict
    pub pending: usize,
    pub exporting: bool,
    pub loading_model: bool,
    pub project_dir: Option<String>,
}

#[derive(Serialize, Clone)]
struct Meter {
    db: f32,
    peak_db: f32,
    noise_db: f32,
    clip: bool,
    f0: Option<f32>,
    t: f32,
}

#[derive(Serialize, Clone)]
struct Progress {
    phrase: usize,
    reached: Option<usize>,
    matched: Vec<bool>,
    rate: Option<f32>,
}

#[derive(Serialize, Clone)]
struct Rollback {
    phrase: usize,
    reasons: Vec<String>,
    manual: bool,
}

/// The take being read right now. Sample positions are absolute (since the session began).
struct Live {
    phrase: usize,
    start16: usize,
    last_voice16: usize,
    heard: Vec<HeardWord>,
    align: Alignment,
    partial: Option<Receiver<Result<Vec<HeardWord>>>>,
    /// where the audio of the live pass in flight (or the last one) ended
    last_partial16: usize,
    /// end of the audio of the latest live pass in which the phrase was not finished yet
    unfinished16: Option<usize>,
    /// the phrase is read through: close the take once the audio reaches this point
    close_at: Option<usize>,
    /// live tempo between two passes (word times of a live pass are too rough for it)
    prev_syl: u32,
    prev_pass16: usize,
    rate: Option<f32>,
    /// the reader keeps talking but no new word of the phrase arrives
    stalled_passes: u32,
    stalled_from16: usize,
    /// rough place where the phrase ended, from where its last word sits in the heard text
    boundary16: Option<usize>,
    /// how much audio of the previous phrase this take carries at its head
    head16: usize,
}

impl Live {
    fn new(phrase: usize, start16: usize, last_voice16: usize, head16: usize) -> Self {
        Self {
            phrase, start16, last_voice16, head16,
            heard: vec![], align: Alignment::default(), partial: None,
            last_partial16: start16, unfinished16: None, close_at: None,
            prev_syl: 0, prev_pass16: start16, rate: None,
            stalled_passes: 0, stalled_from16: start16, boundary16: None,
        }
    }
}

/// The overlap protects words at continuous joins. When recognition only
/// heard the previous line, a long quiet gap across that join gives us a
/// second, independent window. Never skip speech on ordinary short breaths.
pub(crate) fn after_overlap(audio: &[f32], head16: usize) -> Option<usize> {
    if head16 == 0 || head16 >= audio.len() {
        return None;
    }
    let boundary = head16 as f32 / SEC as f32;
    let duration = audio.len() as f32 / SEC as f32;
    dsp::pauses(audio, 0., duration, 0.8).into_iter()
        .find(|&(from, to)| from <= boundary + 0.15 && to >= boundary - 0.15 && to + 0.2 < duration)
        .map(|(_, to)| ((to - 0.4) * SEC as f32).round() as usize)
}

pub(crate) fn restore_word_times(words: &mut [HeardWord], offset16: usize) {
    let seconds = offset16 as f32 / SEC as f32;
    for word in words {
        word.start += seconds;
        word.end += seconds;
    }
}

/// A closed take waiting for the full recognition pass. It owns its audio.
struct Pending {
    phrase: usize,
    audio16: Vec<f32>,
    raw: Vec<f32>,
    sample_rate: u32,
    /// A manual seek or rollback cancels automatic navigation, not saving.
    follow: bool,
    rx: Receiver<Result<Vec<HeardWord>>>,
    /// the prompter already moved on when the take closed
    advanced: bool,
    /// absolute position of the first sample of the take
    start16: usize,
    head16: usize,
    /// A retry uses a suffix of the original take. Audio stays intact.
    retry_offset16: usize,
    /// the follower waits for this verdict before it starts another take
    hold: bool,
    /// rejected by the rollback hotkey before the verdict came
    manual_bad: bool,
    /// accepted by the "good take" hotkey before the verdict came
    manual_good: bool,
}

pub struct Engine {
    emit: Emit,
    stt: Stt,
    pub model_ready: bool,
    pub loading_model: bool,
    pub exporting: bool,
    /// where the loaded model runs: CPU, CUDA, Vulkan, Metal
    pub device: String,
    pub cloud_key: Option<String>,
    pub settings: Settings,
    pub style: Option<Style>,
    pub project: Option<Project>,
    mode: Mode,
    capture: Option<Capture>,
    release_when_idle: bool,
    preview_hidden: bool,
    shutdown: bool,
    meter_peak: f32,
    /// audio comes from outside (tests), not from a microphone
    external: bool,
    audio_tx: Sender<Vec<f32>>,
    tap: audio::Tap,
    monitor: Option<audio::Monitor>,
    sr_raw: u32,
    session_id: String,
    /// sliding windows of the session audio; `base_*` is the absolute index of element 0
    raw: Vec<f32>,
    base_raw: usize,
    s16: Vec<f32>,
    base16: usize,
    /// the next take may not start before this absolute sample
    floor16: usize,
    /// the last take closed on a running reader: the next one continues from `floor16`
    running_on: bool,
    /// the live passes lost the reader: no new take until the verdict of the last one says where they are
    hold: bool,
    /// overlap the next take starts with (audio that belongs to the phrase before it)
    head16: usize,
    resampler: Resampler,
    tail16: VecDeque<f32>,
    noise_db: f32,
    speech_db: f32,
    pub phrase: usize,
    live: Option<Live>,
    pending: Vec<Pending>,
    /// (phrase, take id, when) of the latest verdicts, for the hotkeys
    last_takes: Vec<(usize, String, Instant)>,
    last_meter: Instant,
    session_wav: Option<hound::WavWriter<std::io::BufWriter<std::fs::File>>>,
}

pub type Shared = Arc<Mutex<Engine>>;

impl Engine {
    pub fn new(emit: Emit, stt: Stt, settings: Settings) -> (Shared, Receiver<Vec<f32>>) {
        let (tx, rx) = bounded::<Vec<f32>>(512);
        let e = Engine {
            emit,
            stt,
            model_ready: false,
            loading_model: false,
            exporting: false,
            device: "CPU".into(),
            cloud_key: cloud::get_key(&settings.stt_engine),
            settings,
            style: None,
            project: None,
            mode: Mode::Idle,
            capture: None,
            release_when_idle: false,
            preview_hidden: false,
            shutdown: false,
            meter_peak: 0.0,
            external: false,
            audio_tx: tx,
            tap: audio::new_tap(),
            monitor: None,
            sr_raw: 48_000,
            session_id: String::new(),
            raw: Vec::new(),
            base_raw: 0,
            s16: Vec::new(),
            base16: 0,
            floor16: 0,
            running_on: false,
            hold: false,
            head16: 0,
            resampler: Resampler::new(48_000, SR16),
            tail16: VecDeque::with_capacity(2048),
            noise_db: -60.0,
            speech_db: -45.0,
            phrase: 0,
            live: None,
            pending: Vec::new(),
            last_takes: Vec::new(),
            last_meter: Instant::now(),
            session_wav: None,
        };
        (Arc::new(Mutex::new(e)), rx)
    }

    /// The engine thread: audio in, results in, events out.
    pub fn run(shared: Shared, rx: Receiver<Vec<f32>>) {
        std::thread::Builder::new()
            .name("engine".into())
            .spawn(move || loop {
                match rx.recv_timeout(Duration::from_millis(40)) {
                    Ok(chunk) => shared.lock().on_audio(&chunk),
                    Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                    Err(_) => break,
                }
                shared.lock().poll();
            })
            .expect("engine thread");
    }

    fn send<T: Serialize>(&self, event: &str, payload: T) {
        (self.emit)(event, serde_json::to_value(payload).unwrap_or(serde_json::Value::Null));
    }

    fn send_take(&self, take: &TakeMeta) {
        #[derive(Serialize)]
        struct TakeEvent<'a> {
            project_dir: &'a std::path::Path,
            #[serde(flatten)]
            take: &'a TakeMeta,
        }
        if let Some(project) = &self.project {
            self.send("take", TakeEvent { project_dir: &project.dir, take });
        }
    }

    /// Absolute position of "now" in 16 kHz samples.
    fn now16(&self) -> usize {
        self.base16 + self.s16.len()
    }

    fn slice16(&self, a: usize, b: usize) -> &[f32] {
        let a = a.clamp(self.base16, self.now16()) - self.base16;
        let b = b.clamp(self.base16, self.now16()) - self.base16;
        &self.s16[a..b.max(a)]
    }

    fn raw_pos(&self, abs16: usize) -> usize {
        (abs16 as f64 * self.sr_raw as f64 / SR16 as f64) as usize
    }

    fn raw_slice(&self, a16: usize, b16: usize) -> &[f32] {
        let end = self.base_raw + self.raw.len();
        let a = self.raw_pos(a16).clamp(self.base_raw, end) - self.base_raw;
        let b = if b16 >= self.now16() { end } else { self.raw_pos(b16).clamp(self.base_raw, end) } - self.base_raw;
        &self.raw[a..b.max(a)]
    }

    /// Forget audio before `upto16`: memory stays flat however long the session is.
    fn trim(&mut self, upto16: usize) {
        let upto16 = upto16.clamp(self.base16, self.now16());
        self.s16.drain(..upto16 - self.base16);
        self.base16 = upto16;
        let upto_raw = self.raw_pos(upto16).clamp(self.base_raw, self.base_raw + self.raw.len());
        self.raw.drain(..upto_raw - self.base_raw);
        self.base_raw = upto_raw;
    }

    pub fn state(&self) -> StateEvent {
        StateEvent {
            mode: self.mode,
            phrase: self.phrase,
            phrases: self.project.as_ref().map(|p| p.phrases.len()).unwrap_or(0),
            covered: self.project.as_ref().map(|p| p.covered()).unwrap_or(0),
            take_started: self.live.as_ref().map(|l| l.start16 as f32 / SR16 as f32),
            device: self.capture.as_ref().map(|c| c.device.clone()),
            model_ready: self.model_ready,
            ready: !self.loading_model && self.can_recognize(),
            engine: self.engine_label(),
            recognizer_device: self.device.clone(),
            pending: self.pending.len(),
            exporting: self.exporting,
            loading_model: self.loading_model,
            project_dir: self.project.as_ref().map(|p| p.dir.to_string_lossy().to_string()),
        }
    }

    pub fn emit_state(&self) {
        self.send("state", self.state());
    }

    pub fn emit_error(&self, msg: String) {
        self.send("error", msg);
    }

    pub fn pending_count(&self) -> usize {
        self.pending.len()
    }

    pub fn has_capture(&self) -> bool {
        self.capture.is_some()
    }

    pub fn is_idle(&self) -> bool {
        self.mode == Mode::Idle
    }

    pub fn require_idle(&self) -> Result<()> {
        anyhow::ensure!(!self.shutdown, "Програма завершує роботу");
        anyhow::ensure!(self.is_idle(), "Спершу зупини запис");
        anyhow::ensure!(self.pending.is_empty(), "Зачекай, доки завершиться перевірка дублів");
        anyhow::ensure!(!self.exporting, "Дочекайся завершення експорту");
        Ok(())
    }

    /// Audio is pushed in by the caller (tests) instead of a microphone.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn external_audio(&mut self, sample_rate: u32) -> Sender<Vec<f32>> {
        self.external = true;
        self.capture = None;
        self.sr_raw = sample_rate;
        self.resampler = Resampler::new(sample_rate, SR16);
        self.audio_tx.clone()
    }

    pub fn request_capture(&mut self) -> Result<()> {
        anyhow::ensure!(!self.preview_hidden, "Попередній перегляд мікрофона призупинено в треї");
        self.release_when_idle = false;
        self.ensure_capture()
    }

    /// Settings saves and slow IPC calls can race the window going into the tray.
    /// Only a native return to the main window can re-enable an idle preview.
    pub fn set_preview_hidden(&mut self, hidden: bool) {
        if self.preview_hidden == hidden {
            return;
        }
        self.preview_hidden = hidden;
        if let Err(err) = self.sync_preview() {
            self.emit_error(format!("Мікрофон: {err}"));
        }
        self.emit_state();
    }

    fn ensure_capture(&mut self) -> Result<()> {
        anyhow::ensure!(!self.shutdown, "Програма завершує роботу");
        if self.external || self.capture.is_some() {
            return Ok(());
        }
        let c = audio::start_capture(self.settings.input_device.clone(), self.audio_tx.clone(), self.tap.clone())?;
        self.sr_raw = c.sample_rate;
        self.resampler = Resampler::new(c.sample_rate, SR16);
        self.tail16.clear();
        self.meter_peak = 0.0;
        self.speech_db = -45.0;
        self.noise_db = -60.0;
        self.capture = Some(c);
        Ok(())
    }

    /// Let go of the microphone when nothing is being recorded (the window went to the tray).
    pub fn release_capture(&mut self) {
        self.release_when_idle = true;
        if self.mode == Mode::Idle && !self.external {
            self.capture = None;
            self.emit_state();
        }
    }

    pub fn restart_capture(&mut self) -> Result<()> {
        self.require_idle()?;
        self.capture = None;
        let result = self.request_capture();
        self.emit_state();
        result
    }

    /// A preview is opt-in. Stopping a session always releases a microphone
    /// opened just for recording, even when the studio is still visible.
    pub fn sync_preview(&mut self) -> Result<()> {
        if !self.preview_hidden && self.project.is_some() && self.settings.preview_mic {
            self.request_capture()
        } else {
            self.release_capture();
            Ok(())
        }
    }

    /// Switch to another project: nothing of the old session may leak into it.
    pub fn set_project(&mut self, project: Project, style: Style) -> Result<()> {
        self.require_idle()?;
        self.last_takes.clear();
        self.live = None;
        self.phrase = project.best_takes().iter().position(Option::is_none).unwrap_or(0);
        self.project = Some(project);
        self.style = Some(style);
        Ok(())
    }

    pub fn close_project(&mut self) -> Result<()> {
        self.require_idle()?;
        self.last_takes.clear();
        self.project = None;
        self.style = None;
        self.phrase = 0;
        self.release_capture();
        Ok(())
    }

    // ---------------- commands ----------------

    pub fn start(&mut self) -> Result<()> {
        if self.mode == Mode::Recording {
            return Ok(());
        }
        if self.mode == Mode::Paused {
            self.toggle_pause();
            return Ok(());
        }
        self.require_idle()?;
        anyhow::ensure!(!self.loading_model, "Модель ще завантажується");
        if self.project.is_none() {
            return Err(anyhow!("спершу створи або відкрий проєкт"));
        }
        if !self.can_recognize() {
            return Err(anyhow!("встанови локальну модель або додай ключ хмарного провайдера"));
        }
        self.ensure_capture()?;
        if self.mode == Mode::Idle {
            // a new session: positions start from zero (pending takes own their audio)
            self.raw.clear();
            self.s16.clear();
            self.base_raw = 0;
            self.base16 = 0;
            self.floor16 = 0;
            self.running_on = false;
            self.head16 = 0;
            self.last_takes.clear();
            self.resampler = Resampler::new(self.sr_raw, SR16);
            self.session_id = format!("session-{}.wav", chrono::Local::now().format("%Y%m%d-%H%M%S-%9f"));
            if self.settings.keep_raw
                && let Some(p) = &self.project
            {
                let spec = hound::WavSpec { channels: 1, sample_rate: self.sr_raw, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
                let path = p.dir.join("raw").join(&self.session_id);
                let writer = std::fs::File::create_new(path).map_err(hound::Error::from)
                    .and_then(|file| hound::WavWriter::new(std::io::BufWriter::new(file), spec));
                match writer {
                    Ok(writer) => self.session_wav = Some(writer),
                    Err(error) => {
                        if self.release_when_idle || !self.settings.preview_mic {
                            self.release_capture();
                        }
                        return Err(anyhow!("Не вдалося створити резервний запис: {error}"));
                    }
                }
            }
            self.start_monitor();
        }
        if let Some(m) = &self.monitor {
            m.set_playing(true);
        }
        self.mode = Mode::Recording;
        self.live = None;
        self.hold = false;
        self.emit_state();
        Ok(())
    }

    fn start_monitor(&mut self) {
        self.monitor = None;
        if self.external {
            return;
        }
        let m = &self.settings.monitor;
        let music = m.music.clone().filter(|p| p.exists() && m.music_volume > 0.0);
        if m.mode == "off" && music.is_none() {
            return;
        }
        let cfg = audio::MonitorCfg {
            mode: m.mode.clone(),
            voice_volume: m.voice_volume.clamp(0.0, 2.0),
            music,
            music_volume: m.music_volume.clamp(0.0, 1.0),
            dynamic_range_db: self.style.as_ref().map(|s| s.loudness.dynamic_range_db).unwrap_or(8.0),
            in_rate: self.sr_raw,
        };
        match audio::Monitor::start(cfg, self.tap.clone()) {
            Ok(m) => self.monitor = Some(m),
            Err(e) => self.send("error", format!("Моніторинг не запустився: {e}")),
        }
    }

    pub fn stop(&mut self) {
        if self.mode == Mode::Idle {
            return;
        }
        // A short final line can finish before the first live pass returns.
        if let Some(l) = self.live.take()
            && (l.align.reached.is_some() || !l.heard.is_empty()
                || l.last_voice16.saturating_sub(l.start16 + l.head16) >= SEC / 6)
        {
            let end = self.now16();
            self.close_take(l, end, false, end);
        }
        self.mode = Mode::Idle;
        self.monitor = None;
        if let Some(w) = self.session_wav.take() && let Err(e) = w.finalize() {
            self.emit_error(format!("Не вдалося завершити резервний запис: {e}"));
        }
        self.hold = false;
        if self.release_when_idle || !self.settings.preview_mic {
            self.capture = None;
        }
        self.emit_state();
    }

    /// The tray can request exit while the last phrase is still in the worker.
    pub fn begin_shutdown(&mut self) -> bool {
        if self.shutdown { return false; }
        self.shutdown = true;
        self.release_when_idle = true;
        self.stop();
        self.capture = None;
        true
    }

    pub fn recover_pending(&mut self) {
        for p in std::mem::take(&mut self.pending) {
            self.on_final(p, Err(anyhow!("Перевірку перервано під час виходу")));
        }
    }

    pub fn toggle_start(&mut self) -> Result<()> {
        if self.mode == Mode::Idle {
            self.start()
        } else {
            self.stop();
            Ok(())
        }
    }

    pub fn toggle_pause(&mut self) {
        self.mode = match self.mode {
            // The recording clock and sample buffers stop on pause. Preserve the
            // live phrase so that stopping here or continuing later keeps it.
            Mode::Recording => Mode::Paused,
            Mode::Paused => {
                self.resampler = Resampler::new(self.sr_raw, SR16);
                Mode::Recording
            },
            Mode::Idle => Mode::Idle,
        };
        if let Some(m) = &self.monitor {
            m.set_playing(self.mode == Mode::Recording);
        }
        self.emit_state();
    }

    fn trace(&self, what: &str) {
        let t = self.now16() as f32 / SEC as f32;
        self.send("trace", format!("{t:7.2}s ph{} {what}", self.phrase + 1));
    }

    /// Drop the reading in progress; the next take starts from here.
    fn discard_live(&mut self) {
        if self.live.is_some() {
            self.trace("discard");
        }
        self.live = None;
        self.floor16 = self.now16();
        self.running_on = false;
        self.hold = false;
    }

    pub fn goto(&mut self, phrase: usize) {
        let n = self.project.as_ref().map(|p| p.phrases.len()).unwrap_or(0);
        if n == 0 {
            return;
        }
        for p in &mut self.pending {
            p.follow = false;
        }
        self.last_takes.clear();
        self.phrase = phrase.min(n - 1);
        self.discard_live();
        self.emit_state();
    }

    pub fn next(&mut self) {
        self.goto(self.phrase + 1);
    }

    pub fn prev(&mut self) {
        self.goto(self.phrase.saturating_sub(1));
    }

    /// Jump to the next phrase that still lacks a good take. Returns false if all phrases are covered.
    pub fn jump_uncovered(&mut self) -> bool {
        let Some(p) = self.project.as_ref() else { return false };
        let n = p.phrases.len();
        if n == 0 {
            return false;
        }
        let chosen = p.best_takes();
        let current = self.phrase.min(n - 1);
        let target = ((current + 1)..n)
            .chain(0..=current)
            .find(|&i| chosen[i].is_none());
        if let Some(idx) = target {
            self.goto(idx);
            true
        } else {
            false
        }
    }

    /// Manual rollback: the current reading is bad, read the phrase again.
    pub fn rollback(&mut self) {
        if self.mode != Mode::Recording { return; }
        let reading = self.live.as_ref().is_some_and(|l| l.align.reached.is_some() || l.last_voice16.saturating_sub(l.start16 + l.head16) >= SEC / 3);
        if !reading
            && let Some(ph) = self.phrase_recently_closed()
        {
            // the reader stumbled at the end of the phrase that just closed
            if let Some(p) = self.pending.iter_mut().rev().find(|p| p.phrase == ph && p.follow) {
                p.manual_bad = true;
                p.manual_good = false;
            } else if let Some((_, id, _)) = self.last_takes.iter().rev().find(|(p, ..)| *p == ph).cloned()
                && let Some(pr) = self.project.as_mut()
            {
                if let Err(e) = pr.set_good(&id, false, false) {
                    self.emit_error(e.to_string());
                    return;
                }
                if let Some(m) = pr.takes.iter().find(|t| t.id == id).cloned() {
                    self.send_take(&m);
                }
            }
            self.phrase = ph;
        } else if reading && let Some(l) = self.live.take() {
            let end = self.now16();
            self.close_take(l, end, false, end);
            if let Some(p) = self.pending.last_mut() {
                p.manual_bad = true;
            }
        }
        for p in &mut self.pending {
            p.follow = false;
        }
        self.discard_live();
        self.tick();
        self.send("rollback", Rollback { phrase: self.phrase, reasons: vec!["ручний відкат".into()], manual: true });
        self.emit_state();
    }

    /// "This take is good": accept the latest take of this or the previous phrase.
    pub fn mark_good(&mut self) {
        if self.mode == Mode::Idle { return; }
        let reading = self.live.as_ref().is_some_and(|l| l.align.reached.is_some()
            || l.last_voice16.saturating_sub(l.start16 + l.head16) >= SEC / 5);
        if reading && let Some(l) = self.live.take() {
            let end = self.now16();
            self.close_take(l, end, true, end);
            if let Some(p) = self.pending.last_mut() {
                p.manual_good = true;
            }
            return;
        }
        let cand = [self.phrase, self.phrase.saturating_sub(1)];
        for ph in cand {
            if let Some(p) = self.pending.iter_mut().rev().find(|p| p.phrase == ph && p.follow) {
                p.manual_good = true;
                p.manual_bad = false;
                return;
            }
            if let Some((_, id, _)) = self.last_takes.iter().rev().find(|(p, ..)| *p == ph).cloned() {
                if let Some(pr) = self.project.as_mut() {
                    if let Err(e) = pr.set_good(&id, true, true) {
                        self.emit_error(e.to_string());
                        return;
                    }
                    let meta = pr.takes.iter().find(|t| t.id == id).cloned();
                    if let Some(m) = meta {
                        self.send_take(&m);
                    }
                }
                if self.phrase == ph {
                    self.next();
                }
                self.emit_state();
                return;
            }
        }
    }

    fn phrase_recently_closed(&self) -> Option<usize> {
        if let Some(p) = self.pending.iter().rev().find(|p| p.follow) {
            return Some(p.phrase);
        }
        self.last_takes.last().filter(|(_, _, t)| t.elapsed() < Duration::from_secs(4)).map(|(p, ..)| *p)
    }

    fn tick(&self) {
        if self.settings.tick_sound && !self.external {
            audio::play_tick();
        }
    }

    // ---------------- audio ----------------

    fn on_audio(&mut self, chunk: &[f32]) {
        let mut c16 = Vec::with_capacity(chunk.len() / 2 + 2);
        self.resampler.process(chunk, &mut c16);
        for s in &c16 {
            if self.tail16.len() >= 2048 {
                self.tail16.pop_front();
            }
            self.tail16.push_back(*s);
        }
        let lvl = dsp::db(dsp::rms(&c16));
        let voiced = self.is_voice(lvl, c16.len() as f32 / SR16 as f32);

        if self.mode == Mode::Recording {
            self.raw.extend_from_slice(chunk);
            self.s16.extend_from_slice(&c16);
            if let Some(w) = self.session_wav.as_mut() {
                let sec = w.duration() / self.sr_raw;
                let result = chunk.iter().try_for_each(|s| w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16));
                // hound::flush also updates the WAV length fields. An interrupted
                // recording is readable up to the last completed second.
                let result = result.and_then(|()| if w.duration() / self.sr_raw != sec { w.flush() } else { Ok(()) });
                if let Err(e) = result {
                    self.session_wav = None;
                    self.emit_error(format!("Збій резервного запису: {e}"));
                }
            }
            self.follow(voiced);
            if self.live.is_none() {
                // keep only what the next take may still need
                let now = self.now16();
                if !self.hold && !self.keeps_floor(now) {
                    self.floor16 = now.saturating_sub(SEC / 2).max(self.floor16);
                    self.running_on = false;
                }
                self.trim(self.floor16);
            }
        }

        self.meter_peak = self.meter_peak.max(dsp::peak(chunk));
        if self.last_meter.elapsed() >= Duration::from_millis(33) {
            self.last_meter = Instant::now();
            let tail: Vec<f32> = self.tail16.iter().copied().collect();
            let f0 = if voiced && tail.len() >= 1024 { dsp::yin(&tail[tail.len() - 1024..], SR16 as f32, 60.0, 400.0) } else { None };
            let pk = std::mem::take(&mut self.meter_peak);
            self.send("meter", Meter { db: lvl, peak_db: dsp::db(pk), noise_db: self.noise_db, clip: pk > 0.985, f0, t: self.now16() as f32 / SR16 as f32 });
        }
    }

    /// Voice activity from two slow trackers: the loud end (speech) and the quiet end (room).
    /// Dense, compressed reading has no real quiet, so there only the loud end decides.
    fn is_voice(&mut self, lvl: f32, dt: f32) -> bool {
        self.speech_db = if lvl > self.speech_db { lvl } else { (self.speech_db - 1.5 * dt).max(-45.0) };
        self.noise_db = if lvl < self.noise_db { lvl.max(-80.0) } else { (self.noise_db + 1.5 * dt).min(self.speech_db) };
        let thr = if self.speech_db - self.noise_db >= 20.0 {
            (self.noise_db + 8.0).max(self.speech_db - 30.0)
        } else {
            self.speech_db - 25.0
        };
        lvl > thr.max(-52.0)
    }

    /// Audio since `floor16` still belongs to the next take.
    fn keeps_floor(&self, now: usize) -> bool {
        let gap = now.saturating_sub(self.floor16);
        gap <= 2 * SEC || (self.running_on && gap <= 25 * SEC)
    }

    fn est_sec(&self, ph: usize) -> f32 {
        self.project.as_ref().and_then(|p| p.phrases.get(ph)).map(|p| p.est_sec).unwrap_or(4.0)
    }

    fn n_words(&self, ph: usize) -> usize {
        self.project.as_ref().and_then(|p| p.phrases.get(ph)).map(|p| p.words.len()).unwrap_or(0)
    }

    /// The phrase counts as read through when the reader got to its last words.
    fn nearly_complete(&self, l: &Live) -> bool {
        let n = self.n_words(l.phrase);
        match l.align.reached {
            Some(r) => n > 0 && r + 1 + (n / 6).min(2) >= n,
            None => false,
        }
    }

    /// Follow the reader inside the current phrase.
    fn follow(&mut self, voiced: bool) {
        let now = self.now16();
        if self.hold {
            return;
        }
        if self.live.is_none() {
            if !voiced {
                return;
            }
            // a reader who runs on: the new take begins exactly where the last one let go
            let start = if self.keeps_floor(now) { self.floor16 } else { now.saturating_sub(SEC / 4).max(self.floor16) };
            self.trace(&format!("take starts at {:.2}", start as f32 / SEC as f32));
            let head = if self.running_on { self.head16.min(now - start) } else { 0 };
            self.live = Some(Live::new(self.phrase, start, now, head));
            self.emit_state();
        }
        let est = self.est_sec(self.phrase);
        // a live partial pass for the prompter highlight (cloud passes cost money: less often)
        let every = if self.model_ready { SEC * 7 / 10 } else { SEC * 3 / 2 };
        let want = {
            let l = self.live.as_mut().unwrap();
            if voiced {
                l.last_voice16 = now;
            }
            l.partial.is_none() && now - l.last_partial16 >= every && now - l.start16 >= SEC * 8 / 10
        };
        if want {
            let (start, ph) = {
                let l = self.live.as_ref().unwrap();
                (l.start16, l.phrase)
            };
            let rx = self.recognize(self.slice16(start, now).to_vec(), self.prev_text(ph), true);
            let l = self.live.as_mut().unwrap();
            l.partial = Some(rx);
            l.last_partial16 = now;
        }
        let l = self.live.as_ref().unwrap();
        let silence = (now - l.last_voice16) as f32 / SEC as f32;
        // time on this phrase itself, without the overlap at the head of the take
        let dur = (now - l.start16).saturating_sub(l.head16) as f32 / SEC as f32;
        let n_words = self.n_words(l.phrase);

        // The phrase is read through. The live pass only tells that it happened before its
        // audio ended, and after the last pass that did not show it; both takes keep a margin
        // and the full pass finds the exact edges.
        if let Some(at) = l.close_at
            && now >= at
        {
            if self.project.as_ref().is_some_and(|p| l.phrase + 1 == p.phrases.len()) {
                // There is no next line to protect. Replaying a two-second
                // head here can score the very same ending as a second take.
                // Keep a little extra tail when the live pass arrived late.
                let end = now.min(at + SEC * 2 / 5);
                let last = self.live.take().unwrap();
                self.close_take(last, end, false, end);
                return;
            }
            let before = l.unfinished16.unwrap_or(l.start16).saturating_sub(SEC);
            let rough = l.boundary16.map(|b| b.saturating_sub(SEC * 3 / 2)).unwrap_or(0);
            let next_from = before.max(rough).max(l.start16 + SEC * 3 / 10).min(at);
            self.head16 = at - next_from;
            self.running_on = true;
            self.trace(&format!("phrase read through; take ends {:.2}, next from {:.2}", at as f32 / SEC as f32, next_from as f32 / SEC as f32));
            let l = self.live.take().unwrap();
            self.close_take(l, at, true, next_from);
            return;
        }
        if silence > 0.8 && now - l.start16 > SEC {
            if l.align.reached.is_none() {
                // noise, a cough, or words that are not this phrase: not a reading
                if l.partial.is_none() || silence > 2.0 {
                    if l.last_voice16.saturating_sub(l.start16 + l.head16) >= SEC / 6 {
                        let end = (l.last_voice16 + SEC * 15 / 100).min(now);
                        let l = self.live.take().unwrap();
                        self.close_take(l, end, false, end);
                    } else {
                        self.discard_live();
                        self.emit_state();
                    }
                }
                return;
            }
            let advance = self.nearly_complete(l);
            self.trace(&format!("pause {silence:.2}s, reached {:?}/{n_words}", l.align.reached));
            let end16 = (l.last_voice16 + SEC * 15 / 100).min(now);
            let l = self.live.take().unwrap();
            self.close_take(l, end16, advance, end16);
            return;
        }
        if dur > (est * 2.5).max(est + 6.0) {
            // The reader talks on but the live passes cannot place them. Keep every sample,
            // and let the full pass say where the phrase ended.
            self.trace(&format!("too long {dur:.1}s, reached {:?}/{n_words}: waiting for the verdict", l.align.reached));
            let start = l.start16;
            let l = self.live.take().unwrap();
            self.close_take(l, now, false, start);
            self.hold = true;
            self.running_on = true;
            self.head16 = 0;
            if let Some(p) = self.pending.last_mut() {
                p.hold = true;
            }
        }
    }

    /// The cloud engine, when it is chosen and has a key.
    pub fn cloud_ready(&self) -> Option<(String, CloudCfg, String)> {
        let id = &self.settings.stt_engine;
        if !cloud::is_provider(id) {
            return None;
        }
        let key = self.cloud_key.clone()?;
        Some((id.clone(), self.settings.cloud.get(id).cloned().unwrap_or_default(), key))
    }

    pub fn can_recognize(&self) -> bool {
        self.model_ready || self.cloud_ready().is_some()
    }

    /// Partial passes run locally when a model is loaded; the verdict uses the chosen engine.
    pub fn recognize(&self, audio: Vec<f32>, prompt: String, partial: bool) -> Receiver<Result<Vec<HeardWord>>> {
        self.recognize_in(audio, prompt, partial, self.lang())
    }

    pub fn recognize_in(&self, audio: Vec<f32>, prompt: String, partial: bool, language: Option<String>) -> Receiver<Result<Vec<HeardWord>>> {
        let (tx, rx) = unbounded();
        let cloud = self.cloud_ready();
        let local = match (&cloud, partial) {
            (None, _) => true,
            (Some(_), true) => self.model_ready,
            (Some(_), false) => false,
        };
        if local {
            self.stt.submit(Job { audio, language, prompt, fast: partial, reply: tx });
        } else {
            let (id, cfg, key) = cloud.unwrap();
            std::thread::spawn(move || {
                let _ = tx.send(cloud::transcribe(&id, &cfg, &key, &audio, language.as_deref()));
            });
        }
        rx
    }

    pub fn engine_label(&self) -> String {
        match self.cloud_ready() {
            Some((id, ..)) => cloud::PROVIDERS.iter().find(|p| p.0 == id).map(|p| p.1.to_string()).unwrap_or(id),
            None if self.model_ready => format!("Whisper {} · {}", self.settings.stt_model, self.device),
            None => String::new(),
        }
    }

    fn lang(&self) -> Option<String> {
        let l = self.project.as_ref().map(|p| p.language.clone()).unwrap_or_else(|| self.settings.language.clone());
        if l.is_empty() || l == "auto" { None } else { Some(l) }
    }

    fn prev_text(&self, ph: usize) -> String {
        if ph == 0 {
            return String::new();
        }
        self.project.as_ref().and_then(|p| p.phrases.get(ph - 1)).map(|p| p.text.clone()).unwrap_or_default()
    }

    /// Send a take for the full check; move the prompter on right away.
    /// `next_from`: where the next take may begin (a little before the estimated boundary).
    fn close_take(&mut self, l: Live, end16: usize, advance: bool, next_from: usize) {
        let end16 = end16.clamp(l.start16 + 1, self.now16().max(l.start16 + 1));
        let advance = advance && self.project.as_ref().is_some_and(|p| l.phrase + 1 < p.phrases.len());
        let audio16 = self.slice16(l.start16, end16).to_vec();
        let raw = self.raw_slice(l.start16, end16).to_vec();
        let rx = self.recognize(audio16.clone(), String::new(), false);
        self.pending.push(Pending {
            phrase: l.phrase, audio16, raw, sample_rate: self.sr_raw, follow: true, rx,
            advanced: advance, start16: l.start16, head16: l.head16, retry_offset16: 0,
            hold: false, manual_bad: false, manual_good: false,
        });
        self.floor16 = next_from.min(end16);
        if next_from >= end16 {
            self.running_on = false;
        }
        self.trim(self.floor16);
        if advance {
            self.phrase = l.phrase + 1;
        }
        self.emit_state();
    }

    // ---------------- results ----------------

    fn poll(&mut self) {
        while let Ok(change) = self.stt.changes.try_recv() {
            if self.loading_model { continue; }
            self.model_ready = change.recovered;
            if change.recovered {
                self.device = "CPU".into();
                self.send("info", change.message);
            } else {
                self.device.clear();
                self.emit_error(change.message);
                if !self.can_recognize() && !self.is_idle() {
                    self.stop();
                }
            }
            self.emit_state();
        }
        if let Some(capture) = self.capture.as_ref() {
            let dropped = capture.dropped_samples();
            let fault = capture.fault();
            if dropped > 0 && self.mode == Mode::Recording {
                let ms = dropped as f64 * 1000.0 / self.sr_raw as f64;
                self.emit_error(format!("Пропущено {ms:.0} мс звуку. Перевір поточний дубль"));
            }
            if let Some(fault) = fault {
                self.capture = None;
                self.stop();
                self.emit_state();
                self.emit_error(format!("Зв’язок із мікрофоном втрачено. Перевір підключення. {fault}"));
            }
        }
        // live partial results
        let mut got = None;
        if let Some(l) = self.live.as_mut()
            && let Some(rx) = &l.partial
        {
            match rx.try_recv() {
                Ok(r) => {
                    l.partial = None;
                    got = r.ok();
                }
                Err(TryRecvError::Disconnected) => l.partial = None,
                Err(TryRecvError::Empty) => {}
            }
        }
        if let Some(words) = got {
            self.on_partial(words);
        }
        // final verdicts, in order
        while let Some(p) = self.pending.first() {
            match p.rx.try_recv() {
                Ok(r) => {
                    let p = self.pending.remove(0);
                    self.on_final(p, r);
                }
                Err(TryRecvError::Disconnected) => {
                    let p = self.pending.remove(0);
                    self.on_final(p, Err(anyhow!("Рушій перервав перевірку")));
                }
                Err(TryRecvError::Empty) => break,
            }
        }
    }

    fn on_partial(&mut self, words: Vec<HeardWord>) {
        let (Some(pr), Some(st)) = (&self.project, &self.style) else { return };
        let Some(l) = self.live.as_mut() else { return };
        let Some(phrase) = pr.phrases.get(l.phrase) else { return };
        let rate_target = st.tempo.syllables_per_sec;
        let n = phrase.words.len();
        l.align = align::align(&phrase.words, &words, rate_target);
        // reading ahead: the first words of the next phrase heard after this one
        let mut ahead = false;
        let mut first_next: Option<usize> = None;
        if let Some(next) = pr.phrases.get(l.phrase + 1) {
            let mut script = phrase.words.clone();
            script.extend(next.words.iter().take(4).cloned());
            let ext = align::align(&script, &words, rate_target);
            let own = ext.matched[..n].iter().filter(|m| m.is_some()).count();
            let seen: Vec<usize> = (n..script.len()).filter_map(|k| ext.matched[k]).collect();
            let last_own = ext.matched[..n].iter().flatten().max().copied().unwrap_or(0);
            ahead = own * 2 >= n && ext.matched.get(n).is_some_and(Option::is_some) && seen.len() >= 2 && seen.iter().all(|&i| i > last_own);
            if ahead {
                first_next = ext.matched[n];
            }
        }
        let pass_end = l.last_partial16;
        let last_needed = phrase.words.iter().rposition(|w| !w.soft).unwrap_or(n.saturating_sub(1));
        let done = n > 0 && l.align.reached.map(|r| r >= last_needed).unwrap_or(false);
        // the live pass has no word times; the share of the text before the end of the phrase
        // gives the place well enough to bound the overlap of the next take
        let chars = |ws: &[HeardWord]| ws.iter().map(|w| w.norm.chars().count() + 1).sum::<usize>() as f32;
        let own_end = first_next.or_else(|| if done { l.align.matched.last().copied().flatten().map(|i| i + 1) } else { None });
        if let Some(k) = own_end {
            let all = chars(&words).max(1.0);
            let frac = (chars(&words[..k.min(words.len())]) / all).clamp(0.0, 1.0);
            l.boundary16 = Some(l.start16 + (frac * (pass_end - l.start16) as f32) as usize);
        }
        let syl_now: u32 = l.align.matched.iter().enumerate().filter(|(_, m)| m.is_some()).map(|(i, _)| phrase.words[i].syl).sum();
        if syl_now > l.prev_syl {
            l.stalled_passes = 0;
            l.stalled_from16 = pass_end;
        } else {
            l.stalled_passes += 1;
        }
        // Past the expected length, still talking, and nothing new matches: the end of the
        // phrase was misheard and the reader is already further on.
        let est = phrase.est_sec;
        let long = (pass_end.saturating_sub(l.start16)) as f32 / SEC as f32 > est * 1.5 + 2.5;
        let moved_on = long && l.stalled_passes >= 3 && l.align.reached.map(|r| (r + 1) * 2 >= n).unwrap_or(false);
        if l.close_at.is_none() {
            if ahead {
                // the next phrase is already in this audio: the take can end right here
                l.close_at = Some(pass_end);
            } else if moved_on {
                l.unfinished16 = Some(l.stalled_from16);
                l.close_at = Some(pass_end);
            } else if done {
                // the last word is in: give it a moment to sound out
                l.close_at = Some(pass_end + SEC * 6 / 10);
            } else {
                l.unfinished16 = Some(pass_end);
            }
        }
        let heard_text: String = words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ");
        l.heard = words;
        let dbg = format!("live pass to {:.2}: reached {:?}/{n} ahead {ahead} | {heard_text}", pass_end as f32 / SEC as f32, l.align.reached);
        // tempo between two passes: syllables gained over the audio gained
        let syl: u32 = l.align.matched.iter().enumerate().filter(|(_, m)| m.is_some()).map(|(i, _)| phrase.words[i].syl).sum();
        let dt = pass_end.saturating_sub(l.prev_pass16) as f32 / SEC as f32;
        if l.prev_syl > 0 && syl > l.prev_syl && dt > 0.3 {
            let inst = (syl - l.prev_syl) as f32 / dt;
            l.rate = Some(match l.rate {
                Some(r) => r * 0.5 + inst * 0.5,
                None => inst,
            });
        }
        if syl > 0 {
            l.prev_syl = syl;
            l.prev_pass16 = pass_end;
        }
        let ev = Progress { phrase: l.phrase, reached: l.align.reached, matched: l.align.matched.iter().map(|m| m.is_some()).collect(), rate: l.rate };
        self.send("progress", ev);
        self.trace(&dbg);
    }

    fn on_final(&mut self, mut p: Pending, r: Result<Vec<HeardWord>>) {
        let failed = r.as_ref().err().map(|e| e.to_string());
        let mut words = r.unwrap_or_default();
        if p.retry_offset16 > 0 {
            restore_word_times(&mut words, p.retry_offset16);
        }
        if p.hold && p.follow {
            self.hold = false;
            self.running_on = false;
            self.floor16 = self.now16();
        }
        if let Some(reason) = &failed {
            self.emit_error(format!("Розпізнавання: {reason}. Перевір дубль вручну."));
        }
        let Some(st) = self.style.clone() else { return };
        let Some(phrase) = self.project.as_ref().and_then(|pr| pr.phrases.get(p.phrase)).cloned() else { return };
        let mut al = align::align(&phrase.words, &words, st.tempo.syllables_per_sec);
        let unverified = words.is_empty() || al.reached.is_none();
        // Only retry a missed local pass once. Don't bill a cloud provider
        // twice or reorder the pending verdicts (including on manual seeks).
        if unverified && failed.is_none() && p.retry_offset16 == 0 && !p.hold
            && !p.manual_bad && !p.manual_good && !self.shutdown && self.model_ready
            && self.cloud_ready().is_none()
            && let Some(skip) = after_overlap(&p.audio16, p.head16)
        {
            self.trace(&format!("retry after overlap at +{:.2}s", skip as f32 / SEC as f32));
            p.rx = self.recognize(p.audio16[skip..].to_vec(), String::new(), false);
            p.retry_offset16 = skip;
            self.pending.insert(0, p);
            return;
        }
        if unverified && failed.is_none() && !p.manual_bad && !p.manual_good
            && words.is_empty() && p.audio16.chunks(SEC / 50).filter(|x| dsp::db(dsp::rms(x)) > -52.0).take(8).count() < 8
        {
            // Ignore isolated clicks and silence, but keep speech missed by the model.
            self.emit_state();
            return;
        }
        let (metrics, mut verdict) = if unverified {
            let reason = if failed.is_some() { "Збій розпізнавання" }
                else if words.is_empty() { "Слів не розпізнано. Перевір вручну" }
                else { "Слова не збігаються" };
            (take::Metrics {
                speech_end: p.raw.len() as f32 / p.sample_rate as f32,
                peak_db: dsp::db(dsp::peak(&p.raw)),
                ..Default::default()
            }, take::Verdict { reasons: vec![reason.into()], ..Default::default() })
        } else {
            take::analyze(&p.audio16, &words, &mut al, &phrase, &st, &self.settings.rules)
        };
        let take_end = metrics.speech_end;
        if p.manual_bad {
            verdict.good = false;
            verdict.reasons.insert(0, "ручний відкат".into());
        }
        let good = (verdict.good || p.manual_good) && !p.manual_bad;

        let pr = self.project.as_mut().unwrap();
        let id = pr.next_take_id(p.phrase, verdict.score);
        let meta = TakeMeta {
            file: format!("{id}-s{}.wav", verdict.score),
            id: id.clone(),
            phrase: p.phrase,
            good,
            missing: false,
            previous_text: None,
            edit: None,
            origin: Some(ClipOrigin { session: self.session_id.clone(), start: p.start16 as f64 / SEC as f64 }),
            recovered: None,
            forced: p.manual_good && good,
            verdict: verdict.clone(),
            metrics,
            cuts: al.cuts.clone(),
            heard: words.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" "),
            created: chrono::Local::now().to_rfc3339(),
        };
        let path = pr.take_path(&meta);
        if let Err(e) = write_wav(&path, &p.raw, p.sample_rate) {
            self.send("error", format!("Дубль не збережено: {e}"));
            self.emit_state();
            return;
        }
        let mut next = pr.clone();
        if meta.forced {
            for other in next.takes.iter_mut().filter(|t| t.phrase == meta.phrase) {
                other.forced = false;
            }
        }
        if good {
            next.final_file = None;
        }
        next.takes.push(meta.clone());
        if let Err(e) = pr.commit(next) {
            self.emit_error(format!("Не вдалося оновити проєкт: {e}. Звук збережено у {}", path.display()));
            self.emit_state();
            return;
        }
        if p.follow {
            self.last_takes.push((p.phrase, id, Instant::now()));
            if self.last_takes.len() > 16 {
                self.last_takes.remove(0);
            }
        }
        self.send_take(&meta);

        if !p.follow {
            self.emit_state();
            return;
        }
        if !good && !p.manual_bad && self.mode == Mode::Recording && p.phrase <= self.phrase {
            // After a pause the speaker may already be rereading this line
            // while its previous attempt is being checked. Keep that speech.
            let retry = self.phrase == p.phrase && !p.advanced && !p.hold;
            self.phrase = p.phrase;
            if !retry {
                for pending in &mut self.pending {
                    pending.follow = false;
                }
                self.discard_live();
            }
            self.tick();
            self.send("rollback", Rollback { phrase: p.phrase, reasons: verdict.reasons, manual: false });
        } else if good && !p.advanced && self.phrase == p.phrase {
            // closed without moving on, but the take is fine: go on from where the phrase ended
            let n = self.project.as_ref().map(|x| x.phrases.len()).unwrap_or(0);
            if p.phrase + 1 < n {
                self.phrase = p.phrase + 1;
                if p.hold {
                    // the audio after the phrase is still here: the next take catches up from it
                    let end = p.start16 + (take_end * SEC as f32) as usize;
                    self.live = None;
                    self.floor16 = end.saturating_sub(SEC / 2).clamp(self.base16, self.now16());
                    self.running_on = true;
                    self.head16 = SEC / 2;
                    self.trace(&format!("verdict: phrase ended at {:.2}, catching up", end as f32 / SEC as f32));
                } else {
                    // A short pause can close a phrase before its partial pass
                    // reaches the last word. While the final pass runs, speech
                    // for the next phrase may already be live or even queued.
                    // Keep the samples, discarding only the stale alignment.
                    for next in self.pending.iter_mut().filter(|next| next.follow && next.phrase == p.phrase) {
                        next.phrase = self.phrase;
                    }
                    if let Some(l) = self.live.take() {
                        self.live = Some(Live::new(self.phrase, l.start16, l.last_voice16, l.head16));
                        self.trace("late verdict: kept speech after the pause");
                    }
                }
            }
        } else if p.hold {
            // a held take that was not this phrase read well: start clean
            self.floor16 = self.now16();
            self.running_on = false;
        }
        let pr = self.project.as_ref().unwrap();
        if pr.covered() == pr.phrases.len() && self.pending.is_empty() {
            self.send("complete", pr.summary());
        }
        self.emit_state();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup() -> (tempfile::TempDir, Shared) {
        let dir = tempfile::tempdir().unwrap();
        let settings = Settings { keep_raw: false, ..Default::default() };
        let style = crate::style::builtin().remove(0);
        let text = "Раз. Два.";
        let project = Project::create(
            dir.path(), "Test", text.into(), style.id.clone(), "uk".into(),
            crate::text::split(text, 5., 1., 8.),
        ).unwrap();
        let (engine, _) = Engine::new(Arc::new(|_, _| {}), Stt::spawn(), settings);
        {
            let mut en = engine.lock();
            en.model_ready = true;
            en.set_project(project, style).unwrap();
            en.external_audio(SR16);
            en.start().unwrap();
        }
        (dir, engine)
    }

    fn short_take(en: &mut Engine) {
        en.on_audio(&vec![0.1; SEC / 3]);
        assert!(en.live.is_some());
        en.stop();
        assert_eq!(en.pending_count(), 1);
    }

    #[test]
    fn late_partial_on_last_line_never_reuses_it_as_the_next_take() {
        let (_dir, shared) = setup();
        let mut en = shared.lock();
        en.goto(1);
        en.on_audio(&vec![0.1; SEC]);
        en.live.as_mut().unwrap().close_at = Some(SEC);
        en.on_audio(&vec![0.12; SEC / 3]);
        let end = en.now16();
        assert_eq!(en.floor16, end);
        assert!(!en.running_on && !en.pending[0].advanced);
        assert_eq!(en.pending[0].raw.len(), end);
        en.on_audio(&vec![0.23; SEC / 3]);
        assert_eq!(en.live.as_ref().unwrap().start16, end);
        en.stop();
        assert_eq!(en.pending.len(), 2);
        assert!(en.pending[1].raw.iter().all(|&s| s == 0.23));
    }

    #[test]
    fn retry_after_overlap_uses_only_a_pause_at_the_join() {
        let mut clip = vec![0.1; SEC * 4];
        clip[SEC..2 * SEC].fill(0.);
        assert_eq!(after_overlap(&clip, 0), None);
        assert_eq!(after_overlap(&clip, SEC / 2), None);
        assert_eq!(after_overlap(&clip, 3 * SEC), None);
        assert_eq!(after_overlap(&clip, SEC + SEC / 2), Some(SEC * 8 / 5));
        clip[SEC..SEC + SEC / 2].fill(0.1);
        assert_eq!(after_overlap(&clip, SEC + SEC / 2), None);
    }

    #[test]
    fn retry_is_bounded_and_keeps_the_whole_original_take() {
        for matched in [true, false] {
            let (_dir, shared) = setup();
            let mut en = shared.lock();
            let mut input = vec![0.1; SEC * 5 / 2];
            input[SEC..SEC * 2].fill(0.);
            for block in input.chunks(SEC / 10) {
                en.on_audio(block);
            }
            en.stop();
            let mut take = en.pending.remove(0);
            take.head16 = SEC + SEC / 2;
            en.on_final(take, Ok(vec![HeardWord::new("хибно", 0.1, 0.5)]));
            let retry = en.pending.remove(0);
            assert_eq!(retry.retry_offset16, SEC * 8 / 5);
            assert_eq!(retry.raw.len(), SEC * 5 / 2);
            let words = if matched { vec![HeardWord::new("Раз", 0.4, 0.85)] } else { vec![] };
            en.on_final(retry, Ok(words));
            assert!(en.pending.is_empty());
            let pr = en.project.as_ref().unwrap();
            assert_eq!(pr.takes.len(), 1);
            let saved = &pr.takes[0];
            assert_eq!(hound::WavReader::open(pr.take_path(saved)).unwrap().duration() as usize, SEC * 5 / 2);
            if matched {
                assert!(saved.metrics.speech_start > 1.8);
            } else {
                assert!(!saved.good);
            }
        }
    }

    #[test]
    fn late_verdict_keeps_live_and_already_stopped_speech_after_a_pause() {
        for stopped in [false, true] {
            let (_dir, shared) = setup();
            let mut en = shared.lock();
            en.on_audio(&vec![0.1; SEC / 3]);
            let first = en.live.take().unwrap();
            let boundary = en.now16();
            en.close_take(first, boundary, false, boundary);
            let mut p = en.pending.remove(0);
            p.manual_good = true;
            en.on_audio(&vec![0.25; SEC / 2]);
            if stopped { en.stop(); }
            en.on_final(p, Ok(vec![]));
            assert_eq!(en.phrase, 1);
            if !stopped {
                let live = en.live.as_ref().unwrap();
                assert_eq!((live.phrase, live.start16), (1, boundary));
                assert!(live.partial.is_none());
                en.stop();
            }
            assert_eq!(en.pending.len(), 1);
            let second = en.pending.remove(0);
            assert_eq!(second.phrase, 1);
            assert_eq!(second.raw.len(), SEC / 2);
            assert!(second.raw.iter().all(|s| *s == 0.25));
        }
    }

    #[test]
    fn late_rejection_does_not_discard_the_next_attempt_at_the_same_phrase() {
        let (_dir, shared) = setup();
        let mut en = shared.lock();
        en.on_audio(&vec![0.1; SEC / 3]);
        let first = en.live.take().unwrap();
        let boundary = en.now16();
        en.close_take(first, boundary, false, boundary);
        let pending = en.pending.remove(0);
        en.on_audio(&vec![0.25; SEC / 2]);
        en.on_final(pending, Ok(vec![]));
        assert_eq!(en.phrase, 0);
        assert_eq!(en.live.as_ref().unwrap().start16, boundary);
        en.stop();
        assert_eq!(en.pending[0].phrase, 0);
        assert!(en.pending[0].follow);
        assert_eq!(en.pending[0].raw.len(), SEC / 2);
    }

    #[test]
    fn pause_preserves_active_phrase_and_excludes_paused_audio() {
        let (_dir, shared) = setup();
        let mut en = shared.lock();
        en.on_audio(&vec![0.1; SEC / 3]);
        en.toggle_pause();
        en.on_audio(&vec![0.8; SEC / 2]);
        assert_eq!(en.now16(), SEC / 3);
        en.toggle_pause();
        en.on_audio(&vec![0.2; SEC / 3]);
        en.stop();
        assert_eq!(en.pending.len(), 1);
        let p = en.pending.remove(0);
        assert_eq!(p.raw.len(), 2 * (SEC / 3));
        assert!(p.raw.iter().all(|v| *v <= 0.2));
        en.on_final(p, Ok(vec![]));
        let project = en.project.as_ref().unwrap();
        assert_eq!(project.takes.len(), 1);
        assert!(!project.takes[0].good);
        assert!(project.take_path(&project.takes[0]).exists());
    }

    #[test]
    fn manual_good_can_accept_the_live_phrase_before_a_verdict() {
        let (_dir, shared) = setup();
        let mut en = shared.lock();
        en.on_audio(&vec![0.1; SEC / 3]);
        en.mark_good();
        assert_eq!(en.pending_count(), 1);
        let take = en.pending.remove(0);
        assert!(take.manual_good);
        en.on_final(take, Ok(vec![]));
        let project = en.project.as_ref().unwrap();
        assert!(project.best_take(0).unwrap().forced);
        assert_eq!(en.phrase, 1);
    }

    #[test]
    fn interrupted_session_has_readable_backup_and_pending_takes() {
        let (_dir, shared) = setup();
        let mut en = shared.lock();
        en.stop();
        en.settings.keep_raw = true;
        en.start().unwrap();
        en.on_audio(&vec![0.1; SEC]);
        let raw_dir = en.project.as_ref().unwrap().dir.join("raw");
        let path = std::fs::read_dir(&raw_dir).unwrap().next().unwrap().unwrap().path();
        let (samples, sr) = crate::project::read_wav(&path).unwrap();
        assert_eq!(samples.len(), SEC);
        assert_eq!(sr, SR16);
        en.toggle_pause();
        assert!(en.begin_shutdown());
        assert!(!en.begin_shutdown());
        assert_eq!(en.pending_count(), 1);
        en.recover_pending();
        assert_eq!(en.pending_count(), 0);
        assert!(en.start().is_err());
        let p = en.project.as_ref().unwrap();
        assert_eq!(p.takes.len(), 1);
        assert!(p.take_path(&p.takes[0]).is_file());
    }

    #[test]
    fn release_is_deferred_to_stop_and_can_be_cancelled_on_return() {
        let (_dir, shared) = setup();
        let mut en = shared.lock();
        en.release_capture();
        assert!(en.release_when_idle);
        en.request_capture().unwrap();
        assert!(!en.release_when_idle);
        assert!(!en.is_idle());
        en.stop();
        assert!(en.is_idle());
    }

    #[test]
    fn late_preview_settings_cannot_reopen_capture_in_tray() {
        let (_dir, shared) = setup();
        let mut en = shared.lock();
        en.set_preview_hidden(true);
        en.settings.preview_mic = true;
        en.sync_preview().unwrap();
        assert!(en.request_capture().is_err());
        assert!(en.release_when_idle);
        assert_eq!(en.mode, Mode::Recording);
        en.stop();
        en.start().unwrap(); // a global record command still works
        assert!(en.release_when_idle);
        en.set_preview_hidden(false);
        assert!(!en.release_when_idle);
        en.stop();
        en.settings.preview_mic = false;
        en.set_preview_hidden(true);
        en.set_preview_hidden(false);
        assert!(en.release_when_idle);
    }

    #[test]
    fn failed_backup_creation_never_leaves_a_record_only_mic_open() {
        let (dir, shared) = setup();
        let mut en = shared.lock();
        en.stop();
        en.settings.keep_raw = true;
        en.project.as_mut().unwrap().dir = dir.path().join("unavailable");
        en.request_capture().unwrap();
        assert!(en.start().unwrap_err().to_string().contains("резервний запис"));
        assert!(en.is_idle() && en.session_wav.is_none() && en.release_when_idle);
    }

    #[test]
    fn preview_requires_opt_in_and_disabling_it_keeps_recording() {
        let (_dir, shared) = setup();
        let mut en = shared.lock();
        assert!(!en.settings.preview_mic);
        en.sync_preview().unwrap();
        assert!(en.release_when_idle);
        en.settings.preview_mic = true;
        en.sync_preview().unwrap();
        assert!(!en.release_when_idle);
        en.settings.preview_mic = false;
        en.sync_preview().unwrap();
        assert!(en.release_when_idle);
        assert_eq!(en.mode, Mode::Recording);
        en.stop();
        assert!(en.is_idle());
    }

    #[test]
    fn stop_flushes_short_take_and_protects_it_from_switches() {
        let (_dir, shared) = setup();
        let mut en = shared.lock();
        short_take(&mut en);
        assert!(en.close_project().is_err());
        assert!(en.start().is_err());
        assert_eq!(en.pending_count(), 1);
        let mut take = en.pending.remove(0);
        take.manual_good = true;
        en.on_final(take, Ok(vec![HeardWord::new("Раз", 0.0, 0.32)]));
        let p = en.project.as_ref().unwrap();
        assert_eq!(p.covered(), 1);
        assert!(p.take_path(&p.takes[0]).exists());
        assert!(en.close_project().is_ok());
    }

    #[test]
    fn disconnected_recognizer_releases_hold_and_preserves_audio() {
        let (_dir, shared) = setup();
        let mut en = shared.lock();
        short_take(&mut en);
        en.hold = true;
        let (tx, rx) = unbounded();
        drop(tx);
        en.pending[0].rx = rx;
        en.pending[0].hold = true;
        en.sr_raw = 48_000;
        en.poll();
        assert!(!en.hold);
        assert!(en.require_idle().is_ok());
        let pr = en.project.as_ref().unwrap();
        let take = &pr.takes[0];
        assert!(!take.good);
        let (samples, sr) = crate::project::read_wav(&pr.take_path(take)).unwrap();
        assert_eq!(sr, SR16);
        assert_eq!(samples.len(), SEC / 3);
    }

    #[test]
    fn manual_seek_survives_late_verdict() {
        let (_dir, shared) = setup();
        let mut en = shared.lock();
        short_take(&mut en);
        en.mode = Mode::Recording;
        en.goto(1);
        let take = en.pending.remove(0);
        en.on_final(take, Err(anyhow!("offline")));
        assert_eq!(en.phrase, 1);
        assert!(en.last_takes.is_empty());
        assert_eq!(en.project.as_ref().unwrap().takes.len(), 1);
    }

    #[test]
    fn exporting_prevents_recording_and_project_close() {
        let (_dir, shared) = setup();
        let mut en = shared.lock();
        en.stop();
        en.exporting = true;
        assert!(en.start().is_err());
        assert!(en.close_project().is_err());
        en.exporting = false;
        assert!(en.close_project().is_ok());
    }
}
