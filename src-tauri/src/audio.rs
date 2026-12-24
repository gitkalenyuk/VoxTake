//! Microphone capture, headphone monitoring with a music bed, and the rollback tick (cpal).

use crate::dsp::Resampler;
use anyhow::{Result, anyhow};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use crossbeam_channel::{Receiver, Sender, bounded};
use parking_lot::{Mutex, RwLock};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Weak};

pub fn input_devices() -> Vec<String> {
    let host = cpal::default_host();
    host.input_devices()
        .map(|ds| ds.filter_map(|d| d.name().ok()).collect())
        .unwrap_or_default()
}

/// Where the capture callback copies the microphone for monitoring.
pub type Tap = Arc<RwLock<Option<Arc<MonShared>>>>;

pub fn new_tap() -> Tap {
    Arc::new(RwLock::new(None))
}

/// A running capture; dropping it stops the stream.
pub struct Capture {
    stop: Sender<()>,
    pub sample_rate: u32,
    pub device: String,
    errors: Receiver<String>,
    dropped: Arc<AtomicUsize>,
}

impl Capture {
    /// A disconnected callback is a stream failure even if CPAL sent no error.
    pub fn fault(&self) -> Option<String> {
        match self.errors.try_recv() {
            Ok(msg) => Some(msg),
            Err(crossbeam_channel::TryRecvError::Disconnected) => Some("Потік мікрофона закрився".into()),
            Err(crossbeam_channel::TryRecvError::Empty) => None,
        }
    }

    pub fn dropped_samples(&self) -> usize {
        self.dropped.swap(0, Ordering::Relaxed)
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        let _ = self.stop.send(());
    }
}

/// Start capturing mono f32 chunks from the named (or default) input.
pub fn start_capture(device_name: Option<String>, tx: Sender<Vec<f32>>, tap: Tap) -> Result<Capture> {
    let (stop_tx, stop_rx) = bounded::<()>(1);
    let (error_tx, errors) = bounded::<String>(1);
    let dropped = Arc::new(AtomicUsize::new(0));
    let skipped = Arc::clone(&dropped);
    let (ready_tx, ready_rx) = bounded::<Result<(u32, String)>>(1);
    std::thread::Builder::new().name("capture".into()).spawn(move || {
        let setup = (|| -> Result<(cpal::Stream, u32, String)> {
            let host = cpal::default_host();
            let device = match &device_name {
                Some(n) => host
                    .input_devices()?
                    .find(|d| d.name().map(|x| &x == n).unwrap_or(false)),
                None => host.default_input_device(),
            }
            .ok_or_else(|| match &device_name {
                Some(name) => anyhow!("Мікрофон «{name}» не підключено. Вибери інший у налаштуваннях"),
                None => anyhow!("Мікрофон не знайдено"),
            })?;
            let name = device.name().unwrap_or_else(|_| "мікрофон".into());
            let cfg = device.default_input_config()?;
            let sr = cfg.sample_rate().0;
            let ch = cfg.channels() as usize;
            anyhow::ensure!(ch > 0 && sr > 0, "Некоректний формат мікрофона");
            let sc: cpal::StreamConfig = cfg.clone().into();
            let stream = match cfg.sample_format() {
                cpal::SampleFormat::F32 => build::<f32>(&device, &sc, ch, tx, tap, error_tx, skipped)?,
                cpal::SampleFormat::I16 => build::<i16>(&device, &sc, ch, tx, tap, error_tx, skipped)?,
                cpal::SampleFormat::U16 => build::<u16>(&device, &sc, ch, tx, tap, error_tx, skipped)?,
                cpal::SampleFormat::I32 => build::<i32>(&device, &sc, ch, tx, tap, error_tx, skipped)?,
                f => return Err(anyhow!("формат {f:?} не підтримується")),
            };
            stream.play()?;
            Ok((stream, sr, name))
        })();
        match setup {
            Ok((stream, sr, name)) => {
                let _ = ready_tx.send(Ok((sr, name)));
                let _ = stop_rx.recv();
                drop(stream);
            }
            Err(e) => {
                let _ = ready_tx.send(Err(e));
            }
        }
    })?;
    let (sample_rate, device) = ready_rx.recv_timeout(std::time::Duration::from_secs(8))
        .map_err(|_| anyhow!("Мікрофон не відповідає. Перевір пристрій і системні дозволи"))??;
    Ok(Capture { stop: stop_tx, sample_rate, device, errors, dropped })
}

fn build<T>(
    device: &cpal::Device, cfg: &cpal::StreamConfig, ch: usize, tx: Sender<Vec<f32>>, tap: Tap,
    errors: Sender<String>, dropped: Arc<AtomicUsize>,
) -> Result<cpal::Stream>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let stream = device.build_input_stream(
        cfg,
        move |data: &[T], _| {
            let mono: Vec<f32> = data
                .chunks(ch)
                .map(|fr| fr.iter().map(|s| s.to_sample::<f32>()).sum::<f32>() / ch as f32)
                .collect();
            if let Some(guard) = tap.try_read()
                && let Some(m) = guard.as_ref()
            {
                m.push_voice(&mono);
            }
            if let Err(crossbeam_channel::TrySendError::Full(samples)) = tx.try_send(mono) {
                dropped.fetch_add(samples.len(), Ordering::Relaxed);
            }
        },
        move |e| { let _ = errors.try_send(e.to_string()); },
        None,
    )?;
    Ok(stream)
}

// ---------------- monitoring ----------------

#[derive(Clone, Debug)]
pub struct MonitorCfg {
    /// "off" | "dry" | "style"
    pub mode: String,
    pub voice_volume: f32,
    pub music: Option<PathBuf>,
    pub music_volume: f32,
    /// the style's dynamic range, for the "style" monitor compressor
    pub dynamic_range_db: f32,
    pub in_rate: u32,
}

static ACTIVE_MON: Mutex<Option<Weak<MonShared>>> = Mutex::new(None);

/// Shared between the capture callback (push) and the output callback (pull).
pub struct MonShared {
    voice_tx: Sender<f32>,
    playing: AtomicBool,
    out_rate: AtomicU32,
    tick_pos: AtomicUsize,
    cfg: MonitorCfg,
}

impl MonShared {
    fn push_voice(&self, mono: &[f32]) {
        if self.cfg.mode == "off" || self.out_rate.load(Ordering::Acquire) == 0 {
            return;
        }
        for &s in mono {
            if self.voice_tx.try_send(s).is_err() {
                break;
            }
        }
    }

    fn trigger_tick(&self) {
        self.tick_pos.store(0, Ordering::Release);
    }
}

#[inline]
fn tick_sample(pos: usize, sr: f32) -> f32 {
    let t = pos as f32 / sr;
    (2.0 * std::f32::consts::PI * 1760.0 * t).sin() * (-t * 90.0).exp() * 0.12
}

/// Headphone monitor: the reader's own voice and a looping music bed. Never recorded.
pub struct Monitor {
    stop: Sender<()>,
    shared: Arc<MonShared>,
    tap: Tap,
}

impl Monitor {
    pub fn start(cfg: MonitorCfg, tap: Tap) -> Result<Monitor> {
        let (voice_tx, voice_rx) = bounded::<f32>(32_768);
        let shared = Arc::new(MonShared {
            voice_tx,
            playing: AtomicBool::new(true),
            out_rate: AtomicU32::new(0),
            tick_pos: AtomicUsize::new(usize::MAX),
            cfg: cfg.clone(),
        });
        let (stop_tx, stop_rx) = bounded::<()>(1);
        let (ready_tx, ready_rx) = bounded::<Result<()>>(1);
        let sh = shared.clone();
        std::thread::Builder::new().name("monitor".into()).spawn(move || {
            let setup = (|| -> Result<cpal::Stream> {
                let host = cpal::default_host();
                let dev = host.default_output_device().ok_or_else(|| anyhow!("немає пристрою відтворення"))?;
                let ocfg = dev.default_output_config()?;
                let out_rate = ocfg.sample_rate().0;
                let ch = ocfg.channels() as usize;
                sh.out_rate.store(out_rate, Ordering::Release);
                // the music bed, decoded once and resampled to the output rate
                let music = match &sh.cfg.music {
                    Some(p) if sh.cfg.music_volume > 0.0 => {
                        let (x, sr) = crate::decode::decode(p)?;
                        crate::dsp::resample(&x, sr, out_rate)
                    }
                    _ => vec![],
                };
                let fmt = ocfg.sample_format();
                let sc: cpal::StreamConfig = ocfg.into();
                let stream = match fmt {
                    cpal::SampleFormat::F32 => build_out::<f32>(&dev, &sc, out_rate, ch, sh.clone(), voice_rx, music)?,
                    cpal::SampleFormat::I16 => build_out::<i16>(&dev, &sc, out_rate, ch, sh.clone(), voice_rx, music)?,
                    cpal::SampleFormat::U16 => build_out::<u16>(&dev, &sc, out_rate, ch, sh.clone(), voice_rx, music)?,
                    cpal::SampleFormat::I32 => build_out::<i32>(&dev, &sc, out_rate, ch, sh.clone(), voice_rx, music)?,
                    f => return Err(anyhow!("формат виводу {f:?} не підтримується")),
                };
                stream.play()?;
                Ok(stream)
            })();
            match setup {
                Ok(stream) => {
                    let _ = ready_tx.send(Ok(()));
                    let _ = stop_rx.recv();
                    drop(stream);
                }
                Err(e) => {
                    let _ = ready_tx.send(Err(e));
                }
            }
        })?;
        ready_rx.recv().map_err(|_| anyhow!("монітор не запустився"))??;
        *ACTIVE_MON.lock() = Some(Arc::downgrade(&shared));
        *tap.write() = Some(shared.clone());
        Ok(Monitor { stop: stop_tx, shared, tap })
    }

    /// Music plays only while recording.
    pub fn set_playing(&self, on: bool) {
        self.shared.playing.store(on, Ordering::Relaxed);
    }
}

#[allow(clippy::too_many_arguments)]
fn build_out<T>(
    dev: &cpal::Device,
    cfg: &cpal::StreamConfig,
    out_rate: u32,
    ch: usize,
    sh: Arc<MonShared>,
    voice_rx: Receiver<f32>,
    music: Vec<f32>,
) -> Result<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let in_rate = sh.cfg.in_rate.max(1);
    let mut res = (in_rate != out_rate).then(|| Resampler::new(in_rate, out_rate));
    let max_in = (in_rate as usize * 8 / 100).max(256);
    let max_out = (out_rate as usize * 8 / 100).max(256);
    let in_cap = (max_in + 1024).max(4096);
    let res_cap = in_cap * out_rate as usize / in_rate as usize + 64;
    let out_q_cap = res_cap.max(max_out) + 64;

    // Pre-allocated scratch buffers so the real-time output callback never allocates.
    let mut in_buf = Vec::<f32>::with_capacity(in_cap);
    let mut res_buf = Vec::<f32>::with_capacity(res_cap);
    let mut out_q = VecDeque::<f32>::with_capacity(out_q_cap);

    let mut env = 0.0f32;
    let mut music_pos = 0usize;
    let ratio = if sh.cfg.dynamic_range_db <= 6.0 {
        4.0
    } else if sh.cfg.dynamic_range_db <= 10.0 {
        2.5
    } else {
        1.6
    };
    let att = (-1.0 / (0.004 * out_rate as f32)).exp();
    let rel = (-1.0 / (0.120 * out_rate as f32)).exp();
    let tick_len = (out_rate as f32 * 0.045) as usize;

    let stream = dev.build_output_stream(
        cfg,
        move |out: &mut [T], _| {
            let playing = sh.playing.load(Ordering::Relaxed);

            if sh.cfg.mode != "off" {
                let cur_len = voice_rx.len();
                if cur_len > max_in {
                    let drop_n = cur_len - max_in / 2;
                    for _ in 0..drop_n {
                        if voice_rx.try_recv().is_err() {
                            break;
                        }
                    }
                }
                in_buf.clear();
                while in_buf.len() < in_buf.capacity() {
                    match voice_rx.try_recv() {
                        Ok(s) => in_buf.push(s),
                        Err(_) => break,
                    }
                }
                if !in_buf.is_empty() {
                    let samples: &[f32] = if let Some(r) = res.as_mut() {
                        res_buf.clear();
                        r.process(&in_buf, &mut res_buf);
                        &res_buf
                    } else {
                        &in_buf
                    };
                    for &s in samples {
                        if out_q.len() == out_q.capacity() {
                            out_q.pop_front();
                        }
                        out_q.push_back(s);
                    }
                }
                if out_q.len() > max_out {
                    let drop_n = out_q.len() - max_out / 2;
                    out_q.drain(..drop_n);
                }
            }

            let start_tick = sh.tick_pos.load(Ordering::Acquire);
            let mut tick_pos = start_tick;

            for fr in out.chunks_mut(ch) {
                let mut v = out_q.pop_front().unwrap_or(0.0);
                if sh.cfg.mode == "style" {
                    let lvl = v.abs();
                    env = if lvl > env { att * env + (1.0 - att) * lvl } else { rel * env + (1.0 - rel) * lvl };
                    let e_db = 20.0 * env.max(1e-6).log10();
                    let thr = -30.0;
                    let gain_db = if e_db > thr { (thr - e_db) * (1.0 - 1.0 / ratio) + 9.0 } else { 9.0 };
                    v *= 10f32.powf(gain_db / 20.0);
                }
                v *= sh.cfg.voice_volume;
                if playing && !music.is_empty() {
                    v += music[music_pos % music.len()] * sh.cfg.music_volume;
                    music_pos += 1;
                }
                if tick_pos < tick_len {
                    v += tick_sample(tick_pos, out_rate as f32);
                    tick_pos += 1;
                }
                let sample = T::from_sample(v.clamp(-1.0, 1.0));
                fr.iter_mut().for_each(|s| *s = sample);
            }

            if start_tick < tick_len {
                let next = if tick_pos >= tick_len { usize::MAX } else { tick_pos };
                let _ = sh.tick_pos.compare_exchange(start_tick, next, Ordering::AcqRel, Ordering::Relaxed);
            }
        },
        |e| eprintln!("audio output error: {e}"),
        None,
    )?;
    Ok(stream)
}

impl Drop for Monitor {
    fn drop(&mut self) {
        {
            let mut active = ACTIVE_MON.lock();
            if active.as_ref().and_then(|w| w.upgrade()).is_some_and(|cur| Arc::ptr_eq(&cur, &self.shared)) {
                *active = None;
            }
        }
        {
            let mut tap = self.tap.write();
            if tap.as_ref().is_some_and(|cur| Arc::ptr_eq(cur, &self.shared)) {
                *tap = None;
            }
        }
        let _ = self.stop.send(());
    }
}

fn build_tick<T>(dev: &cpal::Device, cfg: &cpal::StreamConfig, sr: f32, ch: usize) -> Result<cpal::Stream>
where
    T: SizedSample + FromSample<f32>,
{
    let mut n = 0usize;
    let len = (sr * 0.045) as usize;
    let stream = dev.build_output_stream(
        cfg,
        move |out: &mut [T], _| {
            for fr in out.chunks_mut(ch) {
                let v = if n < len { tick_sample(n, sr) } else { 0.0 };
                n += 1;
                let sample = T::from_sample(v);
                fr.iter_mut().for_each(|s| *s = sample);
            }
        },
        |_| {},
        None,
    )?;
    Ok(stream)
}

/// A short quiet tick in the headphones (never part of the recording).
pub fn play_tick() {
    if let Some(mon) = ACTIVE_MON.lock().as_ref().and_then(|w| w.upgrade()) {
        mon.trigger_tick();
        return;
    }
    std::thread::spawn(|| {
        let _ = (|| -> Result<()> {
            let host = cpal::default_host();
            let dev = host.default_output_device().ok_or_else(|| anyhow!("no output"))?;
            let cfg = dev.default_output_config()?;
            let sr = cfg.sample_rate().0 as f32;
            let ch = cfg.channels() as usize;
            let fmt = cfg.sample_format();
            let sc: cpal::StreamConfig = cfg.into();
            let stream = match fmt {
                cpal::SampleFormat::F32 => build_tick::<f32>(&dev, &sc, sr, ch)?,
                cpal::SampleFormat::I16 => build_tick::<i16>(&dev, &sc, sr, ch)?,
                cpal::SampleFormat::U16 => build_tick::<u16>(&dev, &sc, sr, ch)?,
                cpal::SampleFormat::I32 => build_tick::<i32>(&dev, &sc, sr, ch)?,
                _ => return Ok(()),
            };
            stream.play()?;
            std::thread::sleep(std::time::Duration::from_millis(200));
            Ok(())
        })();
    });
}
