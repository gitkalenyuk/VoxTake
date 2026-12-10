mod align;
mod cloud;
mod gpu;
mod decode;
mod stylegen;
#[cfg(test)]
mod e2e;
mod audio;
mod dsp;
mod export;
mod project;
mod session;
mod settings;
mod stt;
mod style;
mod take;
mod text;
mod whisper_run;

use parking_lot::Mutex;
use serde::Serialize;
use session::{Engine, Shared};
use std::path::{Path, PathBuf};
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

#[derive(Clone, Copy, Debug)]
enum Action {
    StartStop,
    Pause,
    Rollback,
    Next,
    Prev,
    Good,
}

struct App {
    engine: Shared,
    stt: stt::Stt,
    shortcuts: Mutex<Vec<(Shortcut, Action)>>,
}

type Res<T> = Result<T, String>;
fn e<E: std::fmt::Display>(x: E) -> String {
    x.to_string()
}

// ---------------- settings, styles, devices ----------------

#[tauri::command]
fn get_settings(app: State<App>) -> settings::Settings {
    app.engine.lock().settings.clone()
}

#[tauri::command]
fn save_settings(handle: AppHandle, app: State<App>, mut value: settings::Settings) -> Res<()> {
    value.countdown_sec = value.countdown_sec.min(10);
    value.prompter.font_scale = value.prompter.font_scale.clamp(0.6, 1.8);
    value.prompter.opacity = value.prompter.opacity.clamp(0.35, 1.0);
    settings::save(&value).map_err(e)?;
    let device_changed = {
        let mut en = app.engine.lock();
        let changed = en.settings.input_device != value.input_device;
        en.settings = value.clone();
        en.cloud_key = cloud::get_key(&value.stt_engine);
        en.emit_state();
        changed
    };
    if device_changed {
        let mut en = app.engine.lock();
        if en.project.is_some() || en.has_capture() {
            en.restart_capture().map_err(e)?;
        }
    }
    let _ = handle.emit("settings-changed", &value);
    register_hotkeys(&handle, &app, &value.hotkeys)?;
    Ok(())
}

#[tauri::command]
fn list_styles() -> Vec<style::Style> {
    style::load_all(&settings::styles_dir())
}

#[tauri::command]
fn save_style(handle: AppHandle, app: State<App>, value: style::Style) -> Res<style::Style> {
    style::save(&settings::styles_dir(), &value).map_err(e)?;
    let mut en = app.engine.lock();
    if en.style.as_ref().map(|s| s.id == value.id).unwrap_or(false) {
        en.style = Some(value.clone());
    }
    let _ = handle.emit("style-changed", &value);
    Ok(value)
}

#[tauri::command]
fn delete_style(id: String) -> Res<()> {
    style::delete(&settings::styles_dir(), &id).map_err(e)
}

/// Decode a reference recording and recognise its words (when an engine is ready).
async fn analyse_reference(app: &State<'_, App>, path: &Path, language: &str) -> Res<(Vec<f32>, u32, Vec<align::HeardWord>)> {
    let (x, sr) = tauri::async_runtime::spawn_blocking({
        let path = path.to_path_buf();
        move || decode::decode(&path)
    })
    .await
    .map_err(e)?
    .map_err(e)?;
    // recognised words make the tempo exact; without an engine the envelope is used
    let rx = {
        let en = app.engine.lock();
        if en.can_recognize() {
            let lang = if language.is_empty() || language == "auto" { None } else { Some(language.to_string()) };
            Some(en.recognize_in(dsp::resample(&x, sr, dsp::SR16), String::new(), false, lang))
        } else {
            None
        }
    };
    let words = match rx {
        Some(rx) => tauri::async_runtime::spawn_blocking(move || rx.recv().ok().and_then(|r| r.ok()).unwrap_or_default()).await.map_err(e)?,
        None => vec![],
    };
    Ok((x, sr, words))
}

/// Build a style from a reference recording (any common audio format).
#[tauri::command]
async fn extract_style(app: State<'_, App>, path: PathBuf, name: String, language: String) -> Res<style::Style> {
    let (x, sr, words) = analyse_reference(&app, &path, &language).await?;
    let file = path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
    let name = if name.trim().is_empty() { file.clone() } else { name };
    let st = tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<style::Style> {
        let src = format!("референс: {file}{}", if words.is_empty() { " (без розпізнавання)" } else { "" });
        let mut st = stylegen::build(&x, sr, &words, &name, &language, &src);
        style::save(&settings::styles_dir(), &st)?;
        style::save_reference(&settings::styles_dir(), &st.id, &x, sr, &stylegen::bounds(&x, sr, &words))?;
        st.has_reference = true;
        Ok(st)
    })
    .await
    .map_err(e)?
    .map_err(e)?;
    Ok(st)
}

/// Attach a reference recording to an existing style, for the phrase samples.
#[tauri::command]
async fn attach_reference(app: State<'_, App>, style_id: String, path: PathBuf, language: String) -> Res<usize> {
    let (x, sr, words) = analyse_reference(&app, &path, &language).await?;
    tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<usize> {
        let b = stylegen::bounds(&x, sr, &words);
        style::save_reference(&settings::styles_dir(), &style_id, &x, sr, &b)?;
        Ok(b.len())
    })
    .await
    .map_err(e)?
    .map_err(e)
}

/// A phrase of the reference about as long as the phrase being read.
#[tauri::command]
fn style_sample(style_id: String, seconds: f32, nth: usize) -> Res<tauri::ipc::Response> {
    style::sample(&settings::styles_dir(), &style_id, seconds, nth).map(tauri::ipc::Response::new).map_err(e)
}

/// A synthesised sample of the phrase from a cloud voice (the system voice runs in the UI).
#[tauri::command]
async fn tts_sample(app: State<'_, App>, text: String) -> Res<tauri::ipc::Response> {
    let (tts, st) = {
        let en = app.engine.lock();
        (en.settings.tts.clone(), en.style.clone())
    };
    let key = cloud::get_key(&tts.engine).ok_or_else(|| format!("додай ключ {} у розділі «Розпізнавання» → «Хмара»", tts.engine))?;
    let voice = if tts.engine == "openai" { tts.openai_voice.clone() } else { tts.elevenlabs_voice.clone() };
    let (manner, speed) = match &st {
        Some(s) => (
            format!(
                "Read as a voice-over at about {} words per minute. {} {}",
                s.tempo.words_per_min.max(60.0) as u32,
                if s.pauses.between_phrases_max_sec < 0.3 { "Almost no pauses between sentences." } else { "Leave clear pauses between sentences." },
                if s.pitch.range_semitones >= 11.0 { "Lively, expressive intonation, falling at the end of each sentence." } else { "Calm, even intonation." }
            ),
            s.tempo.syllables_per_sec / 5.5,
        ),
        None => (String::new(), 1.0),
    };
    let engine = tts.engine.clone();
    let bytes = tauri::async_runtime::spawn_blocking(move || cloud::tts(&engine, &key, &voice, &text, &manner, speed)).await.map_err(e)?.map_err(e)?;
    Ok(tauri::ipc::Response::new(bytes))
}

// ---------------- cloud & gpu ----------------

#[tauri::command]
fn list_providers() -> Vec<cloud::ProviderInfo> {
    cloud::list()
}

#[tauri::command]
fn set_cloud_key(app: State<App>, provider: String, key: String) -> Res<()> {
    cloud::set_key(&provider, key.trim()).map_err(e)?;
    let mut en = app.engine.lock();
    if en.settings.stt_engine == provider {
        en.cloud_key = cloud::get_key(&provider);
        en.emit_state();
    }
    Ok(())
}

/// Send one second of quiet audio to check the key and the endpoint.
#[tauri::command]
async fn test_cloud(app: State<'_, App>, provider: String) -> Res<String> {
    let key = cloud::get_key(&provider).ok_or("ключ не збережено")?;
    let cfg = app.engine.lock().settings.cloud.get(&provider).cloned().unwrap_or_default();
    let audio: Vec<f32> = (0..16_000).map(|i| (i as f32 * 0.05).sin() * 0.001).collect();
    let t = std::time::Instant::now();
    tauri::async_runtime::spawn_blocking(move || cloud::transcribe(&provider, &cfg, &key, &audio, Some("en")))
        .await
        .map_err(e)?
        .map_err(e)?;
    Ok(format!("працює, відповідь за {:.1} с", t.elapsed().as_secs_f32()))
}

#[tauri::command]
fn gpu_info() -> Option<&'static str> {
    stt::gpu_backend()
}

#[derive(Serialize)]
struct HardwareReport {
    hardware: gpu::Hardware,
    plan: gpu::Plan,
    /// device the loaded model runs on right now
    device: String,
}

fn resource_dir(h: &AppHandle) -> Option<PathBuf> {
    h.path().resource_dir().ok()
}

/// The GPU worker to use, when the machine has one installed and GPU is on.
fn pick_worker(h: &AppHandle, s: &settings::Settings) -> Option<stt::Worker> {
    if !s.use_gpu {
        return None;
    }
    let hw = gpu::detect();
    let plan = gpu::plan(&hw, resource_dir(h).as_deref());
    match plan.backend.as_str() {
        "cuda" if plan.installed => gpu::worker_path(resource_dir(h).as_deref(), "cuda").map(|exe| stt::Worker { exe, lib_dir: Some(gpu::cuda_dir()) }),
        "vulkan" if plan.installed => gpu::worker_path(resource_dir(h).as_deref(), "vulkan").map(|exe| stt::Worker { exe, lib_dir: None }),
        _ => None,
    }
}

/// Load a model on the best device; falls back to the CPU if the GPU worker fails.
fn load_model(h: &AppHandle, stt: &stt::Stt, s: &settings::Settings, path: PathBuf) -> anyhow::Result<stt::LoadInfo> {
    if let Some(w) = pick_worker(h, s) {
        match stt.load(path.clone(), true, Some(w)) {
            Ok(info) => return Ok(info),
            Err(err) => {
                let _ = h.emit("error", format!("GPU не запустився, працюю на процесорі: {err}"));
            }
        }
    }
    stt.load(path, s.use_gpu, None)
}

#[tauri::command]
async fn hardware_report(handle: AppHandle, app: State<'_, App>) -> Res<HardwareReport> {
    let device = app.engine.lock().device.clone();
    let rd = resource_dir(&handle);
    let (hardware, plan) = tauri::async_runtime::spawn_blocking(move || {
        let hw = gpu::detect();
        let plan = gpu::plan(&hw, rd.as_deref());
        (hw, plan)
    })
    .await
    .map_err(e)?;
    Ok(HardwareReport { hardware, plan, device })
}

#[derive(Serialize, Clone)]
struct GpuProgress {
    stage: String,
    done: u64,
    total: u64,
}

/// The "set up GPU" button: install what the plan needs, then reload the model and test it.
#[tauri::command]
async fn install_gpu(handle: AppHandle, app: State<'_, App>) -> Res<String> {
    let rd = resource_dir(&handle);
    let plan = tauri::async_runtime::spawn_blocking(move || gpu::plan(&gpu::detect(), rd.as_deref())).await.map_err(e)?;
    if plan.backend == "cuda" && !plan.installed {
        if !plan.worker_found {
            return Err("у цій збірці немає GPU-модуля voxtake-gpu-cuda".into());
        }
        let h = handle.clone();
        gpu::install_cuda(move |stage, done, total| {
            let _ = h.emit("gpu-progress", GpuProgress { stage: stage.into(), done, total });
        })
        .await
        .map_err(e)?;
    }
    // turn GPU on and reload the current model on it
    let (s, model) = {
        let mut en = app.engine.lock();
        en.settings.use_gpu = true;
        let _ = settings::save(&en.settings);
        (en.settings.clone(), stt::model_path(&settings::models_dir(), &en.settings.stt_model))
    };
    if !model.exists() {
        return Ok(format!("{} готово. Встанови модель, і вона піде на відеокарту.", plan.title));
    }
    let stt = app.stt.clone();
    let h = handle.clone();
    let info = tauri::async_runtime::spawn_blocking(move || load_model(&h, &stt, &s, model)).await.map_err(e)?.map_err(e)?;
    // a one-second test pass
    let rx = {
        let mut en = app.engine.lock();
        en.model_ready = true;
        en.device = info.device.clone();
        en.emit_state();
        let audio: Vec<f32> = (0..16_000).map(|i| (i as f32 * 0.05).sin() * 0.01).collect();
        let (tx, rx) = crossbeam_channel::unbounded();
        app.stt.submit(stt::Job { audio, language: Some("en".into()), prompt: String::new(), fast: false, reply: tx });
        rx
    };
    let t = std::time::Instant::now();
    tauri::async_runtime::spawn_blocking(move || rx.recv()).await.map_err(e)?.map_err(e)?.map_err(e)?;
    Ok(format!("Працює на {}: тестова секунда за {} мс", info.device, t.elapsed().as_millis()))
}

#[tauri::command]
async fn remove_gpu(handle: AppHandle, app: State<'_, App>) -> Res<()> {
    let (s, model) = {
        let mut en = app.engine.lock();
        en.settings.use_gpu = false;
        let _ = settings::save(&en.settings);
        (en.settings.clone(), stt::model_path(&settings::models_dir(), &en.settings.stt_model))
    };
    if model.exists() {
        let stt = app.stt.clone();
        let h = handle.clone();
        let info = tauri::async_runtime::spawn_blocking(move || load_model(&h, &stt, &s, model)).await.map_err(e)?.map_err(e)?;
        app.engine.lock().device = info.device;
    }
    gpu::remove_cuda().map_err(e)?;
    app.engine.lock().emit_state();
    Ok(())
}

#[tauri::command]
fn list_devices() -> Vec<String> {
    audio::input_devices()
}

// ---------------- models ----------------

#[tauri::command]
fn list_models() -> Vec<stt::ModelInfo> {
    stt::list_models(&settings::models_dir())
}

#[derive(Serialize, Clone)]
struct ModelProgress {
    id: String,
    done: u64,
    total: u64,
}

#[tauri::command]
async fn install_model(handle: AppHandle, id: String) -> Res<()> {
    let h = handle.clone();
    let mid = id.clone();
    stt::download_model(&settings::models_dir(), &id, move |done, total| {
        let _ = h.emit("model-progress", ModelProgress { id: mid.clone(), done, total });
    })
    .await
    .map_err(e)?;
    Ok(())
}

#[tauri::command]
fn delete_model(app: State<App>, id: String) -> Res<()> {
    {
        let en = app.engine.lock();
        if en.settings.stt_model == id && en.model_ready {
            return Err("ця модель зараз працює — спершу обери іншу".into());
        }
    }
    stt::delete_model_files(&settings::models_dir(), &id).map_err(e)
}

#[tauri::command]
async fn use_model(handle: AppHandle, app: State<'_, App>, id: String) -> Res<()> {
    let path = stt::model_path(&settings::models_dir(), &id);
    if !path.exists() {
        return Err("модель не встановлена".into());
    }
    let stt = app.stt.clone();
    let s = app.engine.lock().settings.clone();
    let h = handle.clone();
    let info = tauri::async_runtime::spawn_blocking(move || load_model(&h, &stt, &s, path)).await.map_err(e)?.map_err(e)?;
    let mut en = app.engine.lock();
    en.model_ready = true;
    en.device = info.device;
    en.settings.stt_model = id;
    let _ = settings::save(&en.settings);
    en.emit_state();
    Ok(())
}

// ---------------- projects ----------------

#[tauri::command]
fn split_text(text: String, style_id: String) -> Vec<text::Phrase> {
    let st = style::load_all(&settings::styles_dir()).into_iter().find(|s| s.id == style_id);
    match st {
        Some(s) => text::split(&text, s.tempo.syllables_per_sec, s.phrasing.phrase_len_sec_min, s.phrasing.phrase_len_sec_max),
        None => text::split(&text, 6.0, 1.8, 8.0),
    }
}

#[tauri::command]
fn mark_phrases(phrases: Vec<String>, style_id: String) -> Vec<text::Phrase> {
    let st = style::load_all(&settings::styles_dir()).into_iter().find(|s| s.id == style_id);
    let rate = st.map(|s| s.tempo.syllables_per_sec).unwrap_or(6.0);
    text::phrases_from_texts(&phrases, rate)
}

fn find_style(id: &str) -> Res<style::Style> {
    style::load_all(&settings::styles_dir()).into_iter().find(|s| s.id == id).ok_or_else(|| format!("стиль {id} не знайдено"))
}

#[tauri::command]
fn create_project(app: State<App>, name: String, text: String, style_id: String, language: String, phrases: Option<Vec<String>>) -> Res<project::Project> {
    let st = find_style(&style_id)?;
    let rate = st.tempo.syllables_per_sec;
    let ph = match phrases {
        Some(list) => list.iter().enumerate().map(|(i, t)| text::phrase_from_text(t, i, rate)).collect(),
        None => text::split(&text, rate, st.phrasing.phrase_len_sec_min, st.phrasing.phrase_len_sec_max),
    };
    let root = app.engine.lock().settings.projects_dir.clone();
    std::fs::create_dir_all(&root).map_err(e)?;
    let p = project::Project::create(&root, &name, text, style_id, language, ph).map_err(e)?;
    activate(&app, p.clone(), st)?;
    Ok(p)
}

fn activate(app: &State<App>, p: project::Project, st: style::Style) -> Res<()> {
    let mut en = app.engine.lock();
    en.set_project(p, st);
    // the microphone opens now, so the level meter is live before recording
    let mic = en.ensure_capture();
    en.emit_state();
    if let Err(err) = mic {
        en.emit_error(format!("Мікрофон: {err}"));
    }
    Ok(())
}

#[tauri::command]
fn open_project(handle: AppHandle, app: State<App>, dir: PathBuf) -> Res<project::Project> {
    let mut p = project::Project::open(&dir).map_err(e)?;
    let (st, fell_back) = style::resolve_or_fallback(&settings::styles_dir(), &p.style_id);
    if fell_back {
        let old = p.style_id.clone();
        p.style_id = st.id.clone();
        let _ = p.save();
        let _ = handle.emit("info", format!("Стиль «{old}» не знайдено — використано «{}»", st.name));
    }
    activate(&app, p.clone(), st)?;
    Ok(p)
}

#[tauri::command]
fn current_project(app: State<App>) -> Option<project::Project> {
    app.engine.lock().project.clone()
}

#[tauri::command]
fn list_projects(app: State<App>) -> Vec<project::ProjectSummary> {
    project::list(&app.engine.lock().settings.projects_dir)
}

#[tauri::command]
fn set_take_good(handle: AppHandle, app: State<App>, id: String, good: bool) -> Res<project::Project> {
    let mut en = app.engine.lock();
    let pr = en.project.as_mut().ok_or("немає проєкту")?;
    pr.set_good(&id, good, good).map_err(e)?;
    let out = pr.clone();
    en.emit_state();
    let _ = handle.emit("project-updated", &out);
    Ok(out)
}

#[tauri::command]
async fn export_project(handle: AppHandle, app: State<'_, App>) -> Res<export::ExportResult> {
    let (pr, st, opts) = {
        let en = app.engine.lock();
        (en.project.clone().ok_or("немає проєкту")?, en.style.clone().ok_or("немає стилю")?, en.settings.export.clone())
    };
    let res = tauri::async_runtime::spawn_blocking(move || export::export(&pr, &st, &opts)).await.map_err(e)?.map_err(e)?;
    // takes may have arrived meanwhile: only mark the final on the live project
    let mut en = app.engine.lock();
    if let Some(p) = en.project.as_mut() {
        p.final_file = Some("final.wav".into());
        let _ = p.save();
        let _ = handle.emit("project-updated", p.clone());
    }
    Ok(res)
}

// ---------------- takes ----------------

#[derive(Serialize)]
struct TakePeaks {
    peaks: Vec<f32>,
    seconds: f32,
    /// the part that goes into the final
    start: f32,
    end: f32,
    cuts: Vec<(f32, f32)>,
}

fn find_take(app: &State<App>, id: &str) -> Res<(project::Project, project::TakeMeta)> {
    let en = app.engine.lock();
    let pr = en.project.clone().ok_or("немає проєкту")?;
    let t = pr.takes.iter().find(|t| t.id == id).cloned().ok_or("дубль не знайдено")?;
    Ok((pr, t))
}

/// The take as it will sound in the final (trimmed, repeats cut), or the whole recording.
#[tauri::command]
async fn take_audio(app: State<'_, App>, id: String, whole: bool) -> Res<tauri::ipc::Response> {
    let (pr, t) = find_take(&app, &id)?;
    let bytes = tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<Vec<u8>> {
        let (x, sr) = if whole { project::read_wav(&pr.take_path(&t))? } else { export::render_take(&pr, &t)? };
        project::wav_bytes(&x, sr)
    })
    .await
    .map_err(e)?
    .map_err(e)?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
async fn take_peaks(app: State<'_, App>, id: String, n: usize) -> Res<TakePeaks> {
    let (pr, t) = find_take(&app, &id)?;
    tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<TakePeaks> {
        let (x, sr) = project::read_wav(&pr.take_path(&t))?;
        Ok(TakePeaks { peaks: dsp::peaks(&x, n.clamp(16, 4000)), seconds: x.len() as f32 / sr as f32, start: t.metrics.speech_start, end: t.metrics.speech_end, cuts: t.cuts.clone() })
    })
    .await
    .map_err(e)?
    .map_err(e)
}

#[tauri::command]
fn delete_take(handle: AppHandle, app: State<App>, id: String) -> Res<project::Project> {
    let mut en = app.engine.lock();
    let pr = en.project.as_mut().ok_or("немає проєкту")?;
    pr.delete_take(&id).map_err(e)?;
    let out = pr.clone();
    en.emit_state();
    let _ = handle.emit("project-updated", &out);
    Ok(out)
}

#[tauri::command]
async fn final_audio(app: State<'_, App>) -> Res<tauri::ipc::Response> {
    let path = app.engine.lock().project.as_ref().map(|p| p.dir.join("final.wav")).ok_or("немає проєкту")?;
    let bytes = tauri::async_runtime::spawn_blocking(move || std::fs::read(path)).await.map_err(e)?.map_err(|_| "final.wav ще не зібрано".to_string())?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
fn delete_project(app: State<App>, dir: PathBuf) -> Res<()> {
    let mut en = app.engine.lock();
    if en.project.as_ref().map(|p| p.dir == dir).unwrap_or(false) {
        en.close_project();
    }
    let root = en.settings.projects_dir.clone();
    project::delete_project(&root, &dir).map_err(e)?;
    en.emit_state();
    Ok(())
}

/// The language the recogniser listens for in this project ("auto" detects it).
#[tauri::command]
fn set_project_language(handle: AppHandle, app: State<App>, language: String) -> Res<project::Project> {
    let mut en = app.engine.lock();
    let pr = en.project.as_mut().ok_or("немає проєкту")?;
    pr.language = language;
    pr.save().map_err(e)?;
    let out = pr.clone();
    let _ = handle.emit("project-updated", &out);
    Ok(out)
}

#[tauri::command]
fn update_phrase(handle: AppHandle, app: State<App>, idx: usize, text: String) -> Res<project::Project> {
    let mut en = app.engine.lock();
    if !en.is_idle() {
        return Err("зупини запис перед редагуванням фрази".into());
    }
    let rate = en.style.as_ref().map(|s| s.tempo.syllables_per_sec).unwrap_or(6.0);
    let pr = en.project.as_mut().ok_or("немає проєкту")?;
    pr.update_phrase(idx, &text, rate).map_err(e)?;
    let out = pr.clone();
    en.emit_state();
    let _ = handle.emit("project-updated", &out);
    Ok(out)
}

#[tauri::command]
fn insert_phrase(handle: AppHandle, app: State<App>, after_idx: usize, text: String) -> Res<project::Project> {
    let mut en = app.engine.lock();
    if !en.is_idle() {
        return Err("зупини запис перед додаванням фрази".into());
    }
    let rate = en.style.as_ref().map(|s| s.tempo.syllables_per_sec).unwrap_or(6.0);
    let pr = en.project.as_mut().ok_or("немає проєкту")?;
    let pos = pr.insert_phrase(after_idx, &text, rate).map_err(e)?;
    let out = pr.clone();
    en.phrase = pos;
    en.emit_state();
    let _ = handle.emit("project-updated", &out);
    Ok(out)
}

#[tauri::command]
fn delete_phrase(handle: AppHandle, app: State<App>, idx: usize) -> Res<project::Project> {
    let mut en = app.engine.lock();
    if !en.is_idle() {
        return Err("зупини запис перед видаленням фрази".into());
    }
    let pr = en.project.as_mut().ok_or("немає проєкту")?;
    pr.delete_phrase(idx).map_err(e)?;
    let n = pr.phrases.len();
    let out = pr.clone();
    en.phrase = en.phrase.min(n.saturating_sub(1));
    en.emit_state();
    let _ = handle.emit("project-updated", &out);
    Ok(out)
}

#[tauri::command]
fn set_project_style(handle: AppHandle, app: State<App>, style_id: String) -> Res<project::Project> {
    let st = find_style(&style_id)?;
    let mut en = app.engine.lock();
    if !en.is_idle() {
        return Err("зупини запис перед зміною стилю".into());
    }
    let rate = st.tempo.syllables_per_sec;
    let pr = en.project.as_mut().ok_or("немає проєкту")?;
    pr.style_id = style_id;
    pr.recalc_timing(rate);
    pr.save().map_err(e)?;
    let out = pr.clone();
    en.style = Some(st);
    en.emit_state();
    let _ = handle.emit("project-updated", &out);
    Ok(out)
}

#[tauri::command]
fn rename_project(handle: AppHandle, app: State<App>, dir: PathBuf, name: String) -> Res<()> {
    let mut en = app.engine.lock();
    if let Some(pr) = en.project.as_mut()
        && pr.dir == dir
    {
        pr.rename(&name).map_err(e)?;
        let out = pr.clone();
        en.emit_state();
        let _ = handle.emit("project-updated", &out);
        return Ok(());
    }
    drop(en);
    let mut pr = project::Project::open(&dir).map_err(e)?;
    pr.rename(&name).map_err(e)?;
    Ok(())
}

#[tauri::command]
fn empty_trash(handle: AppHandle, app: State<App>) -> Res<(project::Project, usize)> {
    let mut en = app.engine.lock();
    if !en.is_idle() {
        return Err("зупини запис перед очищенням кошика".into());
    }
    let pr = en.project.as_mut().ok_or("немає проєкту")?;
    let removed = pr.empty_trash().map_err(e)?;
    let out = pr.clone();
    en.emit_state();
    let _ = handle.emit("project-updated", &out);
    Ok((out, removed))
}

#[tauri::command]
fn jump_uncovered(app: State<App>) -> Res<bool> {
    Ok(app.engine.lock().jump_uncovered())
}

#[tauri::command]
fn focus_stage_phrase(handle: AppHandle, app: State<App>, phrase: usize) -> Res<()> {
    app.engine.lock().goto(phrase);
    if let Some(w) = handle.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
    Ok(())
}

#[tauri::command]
fn read_script_file(path: PathBuf) -> Res<String> {
    let meta = std::fs::metadata(&path).map_err(e)?;
    if meta.len() > 2 * 1024 * 1024 {
        return Err("файл більший за 2 МБ".into());
    }
    let bytes = std::fs::read(&path).map_err(e)?;
    let raw = String::from_utf8_lossy(&bytes);
    Ok(text::strip_subtitles(&raw))
}

#[tauri::command]
fn save_final_copy(app: State<App>, dest: PathBuf) -> Res<()> {
    let src = app.engine.lock().project.as_ref().map(|p| p.dir.join("final.wav")).ok_or("немає проєкту")?;
    if !src.exists() {
        return Err("final.wav ще не зібрано".into());
    }
    std::fs::copy(src, dest).map_err(e)?;
    Ok(())
}

#[tauri::command]
fn save_srt_copy(app: State<App>, dest: PathBuf) -> Res<()> {
    let src = app.engine.lock().project.as_ref().map(|p| p.dir.join("final.srt")).ok_or("немає проєкту")?;
    if !src.exists() {
        return Err("final.srt ще не створено (збери final.wav з увімкненими субтитрами)".into());
    }
    std::fs::copy(src, dest).map_err(e)?;
    Ok(())
}

#[tauri::command]
fn export_style_file(id: String, dest: PathBuf) -> Res<()> {
    let st = find_style(&id)?;
    let json = serde_json::to_vec_pretty(&st).map_err(e)?;
    std::fs::write(dest, json).map_err(e)
}

#[tauri::command]
fn import_style_file(path: PathBuf) -> Res<style::Style> {
    let raw = std::fs::read_to_string(&path).map_err(e)?;
    style::import_json(&settings::styles_dir(), &raw).map_err(e)
}

#[tauri::command]
fn play_tick_cue(app: State<App>) {
    if app.engine.lock().settings.tick_sound {
        audio::play_tick();
    }
}

#[tauri::command]
fn close_project(app: State<App>) {
    let mut en = app.engine.lock();
    en.close_project();
    en.emit_state();
}

/// Open the microphone so the level meter is live (settings, first run).
#[tauri::command]
fn mic_off(app: State<App>) {
    app.engine.lock().release_capture();
}

#[tauri::command]
fn mic_on(app: State<App>) -> Res<String> {
    let mut en = app.engine.lock();
    en.ensure_capture().map_err(e)?;
    en.emit_state();
    Ok(en.state().device.unwrap_or_default())
}

/// While the user types a new shortcut, the global ones must not fire.
#[tauri::command]
fn suspend_hotkeys(handle: AppHandle, app: State<App>, on: bool) -> Res<()> {
    if on {
        let _ = handle.global_shortcut().unregister_all();
        app.shortcuts.lock().clear();
        Ok(())
    } else {
        let hk = app.engine.lock().settings.hotkeys.clone();
        register_hotkeys(&handle, &app, &hk)
    }
}

#[tauri::command]
fn open_takes(handle: AppHandle) -> Res<()> {
    let w = handle.get_webview_window("takes").ok_or("немає вікна дублів")?;
    w.show().map_err(e)?;
    let _ = w.unminimize();
    w.set_focus().map_err(e)
}

#[derive(Serialize)]
struct AppInfo {
    version: String,
    os: String,
    projects_dir: PathBuf,
    data_dir: PathBuf,
}

#[tauri::command]
fn app_info(handle: AppHandle, app: State<App>) -> AppInfo {
    AppInfo {
        version: handle.package_info().version.to_string(),
        os: std::env::consts::OS.into(),
        projects_dir: app.engine.lock().settings.projects_dir.clone(),
        data_dir: settings::data_dir(),
    }
}

// ---------------- session ----------------

#[tauri::command]
fn session_state(app: State<App>) -> session::StateEvent {
    app.engine.lock().state()
}

#[tauri::command]
fn session_action(app: State<App>, action: String, phrase: Option<usize>) -> Res<()> {
    let mut en = app.engine.lock();
    match action.as_str() {
        "toggle" => en.toggle_start().map_err(e)?,
        "start" => en.start().map_err(e)?,
        "stop" => en.stop(),
        "pause" => en.toggle_pause(),
        "rollback" => en.rollback(),
        "next" => en.next(),
        "prev" => en.prev(),
        "good" => en.mark_good(),
        "goto" => en.goto(phrase.unwrap_or(0)),
        other => return Err(format!("невідома дія {other}")),
    }
    Ok(())
}

#[tauri::command]
fn toggle_prompter(handle: AppHandle) -> Res<()> {
    let w = handle.get_webview_window("prompter").ok_or("немає суфлера")?;
    if w.is_visible().unwrap_or(false) {
        w.hide().map_err(e)?;
    } else {
        w.show().map_err(e)?;
    }
    Ok(())
}

#[tauri::command]
fn reveal(path: PathBuf) -> Res<()> {
    let target = if path.is_dir() { path } else { path.parent().map(|p| p.to_path_buf()).unwrap_or(path) };
    tauri_plugin_opener::open_path(target, None::<&str>).map_err(e)
}

// ---------------- hotkeys & tray ----------------

fn register_hotkeys(handle: &AppHandle, app: &App, hk: &settings::Hotkeys) -> Res<()> {
    let gs = handle.global_shortcut();
    let _ = gs.unregister_all();
    let mut list = Vec::new();
    let mut failed: Vec<String> = Vec::new();
    let mut bad: Vec<String> = Vec::new();
    for (s, a) in [
        (&hk.start_stop, Action::StartStop),
        (&hk.pause, Action::Pause),
        (&hk.rollback, Action::Rollback),
        (&hk.next, Action::Next),
        (&hk.prev, Action::Prev),
        (&hk.good, Action::Good),
    ] {
        if s.trim().is_empty() {
            continue;
        }
        // one bad or taken key must not disable the others
        match s.parse::<Shortcut>() {
            Err(_) => bad.push(s.clone()),
            Ok(sc) => match gs.register(sc) {
                Ok(()) => list.push((sc, a)),
                Err(_) => failed.push(s.clone()),
            },
        }
    }
    *app.shortcuts.lock() = list;
    let mut msg = Vec::new();
    if !failed.is_empty() {
        msg.push(format!("зайняті іншою програмою: {}", failed.join(", ")));
    }
    if !bad.is_empty() {
        msg.push(format!("не розпізнано: {}", bad.join(", ")));
    }
    if msg.is_empty() { Ok(()) } else { Err(format!("Гарячі клавіші {}. Зміни їх у налаштуваннях.", msg.join("; "))) }
}

fn on_hotkey(handle: &AppHandle, sc: &Shortcut) {
    let app = handle.state::<App>();
    let action = app.shortcuts.lock().iter().find(|(s, _)| s == sc).map(|(_, a)| *a);
    let Some(a) = action else { return };
    let mut en = app.engine.lock();
    let r = match a {
        Action::StartStop => en.toggle_start(),
        Action::Pause => {
            en.toggle_pause();
            Ok(())
        }
        Action::Rollback => {
            en.rollback();
            Ok(())
        }
        Action::Next => {
            en.next();
            Ok(())
        }
        Action::Prev => {
            en.prev();
            Ok(())
        }
        Action::Good => {
            en.mark_good();
            Ok(())
        }
    };
    if let Err(err) = r {
        let _ = handle.emit("error", err.to_string());
    }
}

fn build_tray(app: &tauri::App) -> tauri::Result<()> {
    let show = MenuItem::with_id(app, "show", "Показати VoxTake", true, None::<&str>)?;
    let prompter = MenuItem::with_id(app, "prompter", "Суфлер", true, None::<&str>)?;
    let rec = MenuItem::with_id(app, "rec", "Старт / стоп запису", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Вийти", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&show, &prompter, &rec, &quit])?;
    TrayIconBuilder::with_id("main")
        .icon(app.default_window_icon().unwrap().clone())
        .tooltip("VoxTake")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, ev| {
            if let tauri::tray::TrayIconEvent::Click { button: tauri::tray::MouseButton::Left, button_state: tauri::tray::MouseButtonState::Up, .. } = ev
                && let Some(w) = tray.app_handle().get_webview_window("main")
            {
                let _ = w.show();
                let _ = w.unminimize();
                let _ = w.set_focus();
            }
        })
        .on_menu_event(|h, ev| match ev.id().as_ref() {
            "show" => {
                if let Some(w) = h.get_webview_window("main") {
                    let _ = w.show();
                    let _ = w.unminimize();
                    let _ = w.set_focus();
                }
            }
            "prompter" => {
                let _ = toggle_prompter(h.clone());
            }
            "rec" => {
                let r = h.state::<App>().engine.lock().toggle_start();
                if let Err(err) = r {
                    let _ = h.emit("error", err.to_string());
                }
            }
            "quit" => {
                let engine = h.state::<App>().engine.clone();
                engine.lock().stop();
                // takes that are still being checked are saved before the app goes
                for _ in 0..80 {
                    if engine.lock().pending_count() == 0 {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                h.exit(0);
            }
            _ => {}
        })
        .build(app)?;
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|h, sc, ev| {
                    if ev.state() == ShortcutState::Pressed {
                        on_hotkey(h, sc);
                    }
                })
                .build(),
        )
        .setup(|app| {
            let cfg = settings::load();
            project::clean_trash(&cfg.projects_dir, cfg.trash_days);
            let stt = stt::Stt::spawn();
            let h = app.handle().clone();
            let emit: session::Emit = std::sync::Arc::new(move |ev, payload| {
                let _ = h.emit(ev, payload);
            });
            let (engine, rx) = Engine::new(emit, stt.clone(), cfg.clone());
            Engine::run(engine.clone(), rx);
            app.manage(App { engine: engine.clone(), stt: stt.clone(), shortcuts: Mutex::new(vec![]) });

            // load the chosen model in the background
            let model = stt::model_path(&settings::models_dir(), &cfg.stt_model);
            if model.exists() {
                let eng = engine.clone();
                let h = app.handle().clone();
                let s = cfg.clone();
                std::thread::spawn(move || {
                    if let Ok(info) = load_model(&h, &stt, &s, model) {
                        let mut en = eng.lock();
                        en.model_ready = true;
                        en.device = info.device;
                        en.emit_state();
                    }
                });
            }
            if let Err(err) = register_hotkeys(app.handle(), &app.state::<App>(), &cfg.hotkeys) {
                // the window is not listening yet: say it once it is up
                let h = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(3));
                    let _ = h.emit("error", err);
                });
            }
            build_tray(app)?;

            WebviewWindowBuilder::new(app, "prompter", WebviewUrl::App("prompter.html".into()))
                .title("VoxTake — суфлер")
                .inner_size(960.0, 300.0)
                .min_inner_size(520.0, 180.0)
                .always_on_top(true)
                .decorations(false)
                .transparent(true)
                .skip_taskbar(true)
                .visible(false)
                .build()?;
            let takes = WebviewWindowBuilder::new(app, "takes", WebviewUrl::App("takes.html".into()))
                .title("VoxTake — дублі")
                .inner_size(1120.0, 760.0)
                .min_inner_size(820.0, 520.0)
                .visible(false);
            #[cfg(not(target_os = "macos"))]
            let takes = takes.decorations(false);
            takes.build()?;
            Ok(())
        })
        .on_window_event(|w, ev| {
            // closing the main window keeps the app in the tray
            if let tauri::WindowEvent::CloseRequested { api, .. } = ev {
                api.prevent_close();
                let _ = w.hide();
                if w.label() == "main" {
                    w.app_handle().state::<App>().engine.lock().release_capture();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            save_settings,
            list_styles,
            list_devices,
            list_models,
            install_model,
            delete_model,
            use_model,
            split_text,
            mark_phrases,
            create_project,
            open_project,
            current_project,
            list_projects,
            set_take_good,
            export_project,
            session_state,
            session_action,
            toggle_prompter,
            reveal,
            attach_reference,
            style_sample,
            tts_sample,
            take_audio,
            take_peaks,
            delete_take,
            final_audio,
            delete_project,
            close_project,
            set_project_language,
            update_phrase,
            insert_phrase,
            delete_phrase,
            set_project_style,
            rename_project,
            empty_trash,
            jump_uncovered,
            focus_stage_phrase,
            read_script_file,
            save_final_copy,
            save_srt_copy,
            export_style_file,
            import_style_file,
            play_tick_cue,
            mic_on,
            mic_off,
            suspend_hotkeys,
            open_takes,
            app_info,
            save_style,
            delete_style,
            extract_style,
            list_providers,
            set_cloud_key,
            test_cloud,
            gpu_info,
            hardware_report,
            install_gpu,
            remove_gpu,
        ])
        .run(tauri::generate_context!())
        .expect("error while running VoxTake");
}
