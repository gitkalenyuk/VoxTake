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
mod recordings;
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
use std::sync::atomic::{AtomicBool, Ordering};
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
    hotkeys_suspended: AtomicBool,
    downloads: stt::Downloads,
    // The main webview drains these once it has registered its listeners.
    startup_errors: Mutex<Option<Vec<String>>>,
    export_status: std::sync::Arc<Mutex<ExportStatus>>,
}

fn report_error(handle: &AppHandle, message: String) {
    let app = handle.state::<App>();
    let mut pending = app.startup_errors.lock();
    if let Some(errors) = pending.as_mut() {
        errors.push(message);
    } else {
        drop(pending);
        let _ = handle.emit("error", message);
    }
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
fn load_draft() -> Res<Option<String>> {
    settings::read_draft(&settings::config_dir()).map_err(e)
}

#[tauri::command]
fn save_draft(value: Option<String>) -> Res<()> {
    settings::store_draft(&settings::config_dir(), value.as_deref()).map_err(e)
}

#[tauri::command]
fn save_settings(handle: AppHandle, app: State<App>, mut value: settings::Settings, write_prompter: Option<bool>) -> Res<()> {
    value.countdown_sec = value.countdown_sec.min(10);
    value.prompter.font_scale = value.prompter.font_scale.clamp(0.6, 1.8);
    value.prompter.opacity = value.prompter.opacity.clamp(0.35, 1.0);
    let (keys_changed, capture) = {
        let mut en = app.engine.lock();
        if write_prompter == Some(false) {
            value.prompter = en.settings.prompter.clone();
        }
        let changed = en.settings.input_device != value.input_device;
        let preview_changed = en.settings.preview_mic != value.preview_mic;
        if changed || en.settings.stt_engine != value.stt_engine {
            en.require_idle().map_err(e)?;
        }
        let keys_changed = value.hotkeys != en.settings.hotkeys;
        // The model comes from the model loader, never from an older UI snapshot.
        value.stt_model = en.settings.stt_model.clone();
        value.use_gpu = en.settings.use_gpu;
        settings::save(&value).map_err(e)?;
        if value.stt_engine != en.settings.stt_engine {
            en.cloud_key = cloud::get_key(&value.stt_engine);
        }
        en.settings = value.clone();
        let capture = if preview_changed && !value.preview_mic {
            en.sync_preview().map_err(e)
        } else if changed && (en.has_capture() || (en.project.is_some() && value.preview_mic)) {
            en.restart_capture().map_err(e)
        } else if preview_changed {
            let result = en.sync_preview().map_err(e);
            en.emit_state();
            result
        } else {
            en.emit_state();
            Ok(())
        };
        (keys_changed, capture)
    };
    let _ = handle.emit("settings-changed", &value);
    if keys_changed && !app.hotkeys_suspended.load(Ordering::Acquire) {
        register_hotkeys(&handle, &app, &value.hotkeys)?;
    }
    capture
}

// The floating window never needs to send a possibly outdated copy of all settings.
#[tauri::command]
fn save_prompter(handle: AppHandle, app: State<App>, mut value: settings::PrompterOpts) -> Res<()> {
    value.font_scale = value.font_scale.clamp(0.6, 1.8);
    value.opacity = value.opacity.clamp(0.35, 1.0);
    let updated = {
        let mut en = app.engine.lock();
        let mut updated = en.settings.clone();
        updated.prompter = value;
        settings::save(&updated).map_err(e)?;
        en.settings = updated.clone();
        updated
    };
    let _ = handle.emit("settings-changed", updated);
    Ok(())
}

#[tauri::command]
fn list_styles() -> Vec<style::Style> {
    style::load_all(&settings::styles_dir())
}

#[tauri::command]
fn save_style(handle: AppHandle, app: State<App>, value: style::Style) -> Res<style::Style> {
    let mut en = app.engine.lock();
    let active = en.style.as_ref().is_some_and(|s| s.id == value.id);
    if active {
        en.require_idle().map_err(e)?;
    }
    let mut value = value;
    value.builtin = false;
    style::save(&settings::styles_dir(), &value).map_err(e)?;
    if active {
        if let Some(pr) = en.project.as_mut() {
            let mut next = pr.clone();
            next.recalc_timing(value.tempo.syllables_per_sec);
            next.final_file = None;
            pr.commit(next).map_err(e)?;
            let _ = handle.emit("project-updated", &*pr);
        }
        en.style = Some(value.clone());
    }
    let _ = handle.emit("style-changed", &value);
    Ok(value)
}

#[tauri::command]
fn delete_style(app: State<App>, id: String) -> Res<()> {
    let en = app.engine.lock();
    if en.project.as_ref().is_some_and(|p| p.style_id == id) {
        return Err("Для відкритого проєкту спершу вибери інший стиль".into());
    }
    style::delete(&settings::styles_dir(), &id).map_err(e)
}

/// Decode a reference recording and recognise its words (when an engine is ready).
async fn analyse_reference(app: &State<'_, App>, path: &Path, language: &str, engine: &str) -> Res<(Vec<f32>, u32, Vec<align::HeardWord>)> {
    app.engine.lock().require_idle().map_err(e)?;
    let (x, sr) = tauri::async_runtime::spawn_blocking({
        let path = path.to_path_buf();
        move || decode::decode(&path)
    })
    .await
    .map_err(e)?
    .map_err(e)?;
    if x.len() < sr as usize || dsp::peak(&x) < 0.001 {
        return Err("Обери запис із чітким голосом тривалістю від однієї секунди".into());
    }
    // Resampling a long reference must not block meter updates or the transport.
    let (x, x16) = tauri::async_runtime::spawn_blocking(move || {
        let x16 = dsp::resample(&x, sr, dsp::SR16);
        (x, x16)
    }).await.map_err(e)?;
    let rx = {
        let en = app.engine.lock();
        en.require_idle().map_err(e)?;
        // Decoding may take a while. Never upload to a service the user did not select for this file.
        if en.settings.stt_engine != engine {
            return Err("Під час імпорту змінився сервіс розпізнавання. Перевір вибір і повтори імпорт".into());
        }
        if en.can_recognize() && !en.loading_model {
            let lang = if language.is_empty() || language == "auto" { None } else { Some(language.to_string()) };
            Some(en.recognize_in(x16, String::new(), false, lang))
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
async fn extract_style(app: State<'_, App>, path: PathBuf, name: String, language: String, engine: String) -> Res<style::Style> {
    let (x, sr, words) = analyse_reference(&app, &path, &language, &engine).await?;
    let file = path.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
    let name = if name.trim().is_empty() { file.clone() } else { name };
    let st = tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<style::Style> {
        let src = format!("референс: {file}{}", if words.is_empty() { " (без розпізнавання)" } else { "" });
        let mut st = stylegen::build(&x, sr, &words, &name, &language, &src);
        let dir = settings::styles_dir();
        st.id = style::unique_id(&dir, &st.id);
        style::validate(&st)?;
        style::save_reference(&dir, &st.id, &x, sr, &stylegen::bounds(&x, sr, &words))?;
        if let Err(error) = style::save(&dir, &st) {
            let _ = style::delete(&dir, &st.id);
            return Err(error);
        }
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
async fn attach_reference(app: State<'_, App>, style_id: String, path: PathBuf, language: String, engine: String) -> Res<usize> {
    let (x, sr, words) = analyse_reference(&app, &path, &language, &engine).await?;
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
    if !cloud::is_provider(&provider) {
        return Err("Невідомий сервіс розпізнавання".into());
    }
    app.engine.lock().require_idle().map_err(e)?;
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
    let audio = vec![0.0; 16_000];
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
    let rd = resource_dir(h);
    // The usual first launch has no local CUDA libraries or Vulkan helper.
    // Start the CPU model immediately instead of blocking on GPU inventory.
    if !s.use_gpu || (!gpu::cuda_installed() && gpu::worker_path(rd.as_deref(), "vulkan").is_none()) {
        return None;
    }
    let hw = gpu::detect();
    let plan = gpu::plan(&hw, rd.as_deref());
    match plan.backend.as_str() {
        "cuda" if plan.installed => gpu::worker_path(rd.as_deref(), "cuda").map(|exe| stt::Worker { exe, lib_dir: Some(gpu::cuda_dir()) }),
        "vulkan" if plan.installed => gpu::worker_path(rd.as_deref(), "vulkan").map(|exe| stt::Worker { exe, lib_dir: None }),
        _ => None,
    }
}

/// Load a model on the best device; falls back to the CPU if the GPU worker fails.
fn load_model(h: &AppHandle, stt: &stt::Stt, s: &settings::Settings, path: PathBuf) -> anyhow::Result<stt::LoadInfo> {
    if let Some(w) = pick_worker(h, s) {
        match stt.load(path.clone(), true, Some(w)) {
            Ok(info) => return Ok(info),
            Err(err) => {
                report_error(h, format!("GPU не запустився, працюю на процесорі: {err}"));
            }
        }
    }
    stt.load(path, s.use_gpu, None)
}

/// Keep recording and another loader out until the worker has answered. No lock
/// is held across an await. Errors and cancelled commands always clear the flag.
struct ModelChange(Shared);

impl ModelChange {
    fn begin(engine: &Shared) -> Res<Self> {
        let mut en = engine.lock();
        en.require_idle().map_err(e)?;
        if en.loading_model {
            return Err("Модель уже завантажується".into());
        }
        en.loading_model = true;
        en.emit_state();
        Ok(Self(engine.clone()))
    }

    async fn reload(&self, handle: &AppHandle, stt: &stt::Stt, id: Option<String>, gpu: Option<bool>) -> Res<Option<stt::LoadInfo>> {
        let mut opts = self.0.lock().settings.clone();
        let explicit = id.is_some();
        if let Some(id) = id {
            opts.stt_model = id;
        }
        if let Some(enabled) = gpu {
            opts.use_gpu = enabled;
        }
        let (size, _) = stt::model_identity(&opts.stt_model).ok_or("Невідома модель")?;
        let path = stt::model_path(&settings::models_dir(), &opts.stt_model);
        let info = if path.is_file() {
            if path.metadata().map_err(e)?.len() != size {
                return Err("Файл моделі має неочікуваний розмір. Видали його та завантаж модель знову".into());
            }
            // The worker unloads the old model before opening the new one.
            {
                let mut en = self.0.lock();
                en.model_ready = false;
                en.device.clear();
                en.emit_state();
            }
            let h = handle.clone();
            let worker = stt.clone();
            let settings = opts.clone();
            Some(tauri::async_runtime::spawn_blocking(move || load_model(&h, &worker, &settings, path)).await.map_err(e)?.map_err(e)?)
        } else if explicit {
            return Err("Модель не встановлена".into());
        } else {
            None
        };
        let mut en = self.0.lock();
        en.model_ready = info.is_some();
        en.device = info.as_ref().map(|x| x.device.clone()).unwrap_or_default();
        if en.settings.stt_model != opts.stt_model || en.settings.use_gpu != opts.use_gpu {
            en.settings.stt_model = opts.stt_model;
            en.settings.use_gpu = opts.use_gpu;
            let _ = handle.emit("settings-changed", &en.settings);
            settings::save(&en.settings).map_err(e)?;
        }
        Ok(info)
    }
}

impl Drop for ModelChange {
    fn drop(&mut self) {
        let mut en = self.0.lock();
        en.loading_model = false;
        en.emit_state();
    }
}

#[tauri::command]
async fn hardware_report(handle: AppHandle, app: State<'_, App>) -> Res<HardwareReport> {
    let rd = resource_dir(&handle);
    let (hardware, plan) = tauri::async_runtime::spawn_blocking(move || {
        let hw = gpu::detect();
        let plan = gpu::plan(&hw, rd.as_deref());
        (hw, plan)
    })
    .await
    .map_err(e)?;
    let device = app.engine.lock().device.clone();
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
    let change = ModelChange::begin(&app.engine)?;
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
    let Some(info) = change.reload(&handle, &app.stt, None, Some(true)).await? else {
        return Ok(format!("{} готово. Встанови модель для розпізнавання.", plan.title));
    };
    let (tx, rx) = crossbeam_channel::bounded(1);
    let t = std::time::Instant::now();
    app.stt.submit(stt::Job { audio: vec![0.0; 16_000], language: Some("en".into()), prompt: String::new(), fast: false, reply: tx });
    tauri::async_runtime::spawn_blocking(move || rx.recv_timeout(std::time::Duration::from_secs(60))).await.map_err(e)?.map_err(e)?.map_err(e)?;
    Ok(format!("Працює на {}. Тестова секунда за {} мс", info.device, t.elapsed().as_millis()))
}

#[tauri::command]
async fn remove_gpu(handle: AppHandle, app: State<'_, App>, uninstall: bool) -> Res<()> {
    let change = ModelChange::begin(&app.engine)?;
    if app.engine.lock().settings.use_gpu {
        change.reload(&handle, &app.stt, None, Some(false)).await?;
    }
    if uninstall {
        gpu::remove_cuda().map_err(e)?;
    }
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
async fn install_model(handle: AppHandle, app: State<'_, App>, id: String) -> Res<bool> {
    let dir = settings::models_dir();
    let task = stt::download_model(&dir, &id, |done, total| {
        let _ = handle.emit("model-progress", ModelProgress { id: id.clone(), done, total });
    });
    stt::with_download(&app.downloads, &id, task).await.map(|p| p.is_some()).map_err(e)
}

#[tauri::command]
fn cancel_model_install(app: State<App>, id: String) -> bool {
    let active = app.downloads.lock();
    if let Some(task) = active.get(&id) {
        task.abort();
        return true;
    }
    false
}

#[tauri::command]
fn delete_model(app: State<App>, id: String) -> Res<()> {
    let downloads = app.downloads.lock();
    let en = app.engine.lock();
    if en.loading_model || downloads.contains_key(&id) {
        return Err("Зачекай, доки завершиться завантаження".into());
    }
    if en.settings.stt_model == id && en.model_ready {
        return Err("Ця модель зараз працює. Спершу обери іншу".into());
    }
    stt::delete_model_files(&settings::models_dir(), &id).map_err(e)
}

#[tauri::command]
async fn use_model(handle: AppHandle, app: State<'_, App>, id: String) -> Res<()> {
    let change = ModelChange::begin(&app.engine)?;
    change.reload(&handle, &app.stt, Some(id), None).await?;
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
    let mut en = app.engine.lock();
    en.require_idle().map_err(e)?;
    let root = en.settings.projects_dir.clone();
    let p = project::Project::create(&root, &name, text, style_id, language, ph).map_err(e)?;
    activate(&mut en, p.clone(), st)?;
    Ok(p)
}

fn activate(en: &mut Engine, p: project::Project, st: style::Style) -> Res<()> {
    en.set_project(p, st).map_err(e)?;
    let mic = en.sync_preview();
    en.emit_state();
    if let Err(err) = mic {
        en.emit_error(format!("Мікрофон: {err}"));
    }
    Ok(())
}

#[tauri::command]
fn open_project(handle: AppHandle, app: State<App>, dir: PathBuf) -> Res<project::Project> {
    let mut en = app.engine.lock();
    en.require_idle().map_err(e)?;
    let mut p = project::Project::open(&dir).map_err(e)?;
    let (st, fell_back) = style::resolve_or_fallback(&settings::styles_dir(), &p.style_id);
    if fell_back {
        let _ = handle.emit("info", format!("Стиль «{}» не знайдено. Тимчасово використано «{}».", p.style_id, st.name));
    }
    p.recalc_timing(st.tempo.syllables_per_sec);
    activate(&mut en, p.clone(), st)?;
    Ok(p)
}

#[tauri::command]
fn current_project(app: State<App>) -> Option<project::Project> {
    app.engine.lock().project.clone()
}

#[tauri::command]
async fn list_projects(app: State<'_, App>, archived: Option<bool>) -> Res<Vec<project::ProjectSummary>> {
    let root = app.engine.lock().settings.projects_dir.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if archived == Some(true) { project::archived(&root).map_err(e) } else { Ok(project::list(&root)) }
    }).await.map_err(e)?
}

#[tauri::command]
fn set_take_good(handle: AppHandle, app: State<App>, dir: PathBuf, id: String, good: bool, forced: bool) -> Res<project::Project> {
    let mut en = app.engine.lock();
    en.require_idle().map_err(e)?;
    let pr = en.project.as_mut().filter(|p| p.dir == dir).ok_or("Активний проєкт змінився")?;
    pr.set_good(&id, good, forced).map_err(e)?;
    let out = pr.clone();
    en.emit_state();
    let _ = handle.emit("project-updated", &out);
    Ok(out)
}

#[derive(Clone, Copy, PartialEq)]
enum ExportStatus { Idle, Rendering, Cancelled, Publishing }

#[derive(Serialize, Clone)]
struct ExportProgress<'a> {
    percent: u8,
    stage: &'a str,
}

#[tauri::command]
fn cancel_export(app: State<App>, dir: PathBuf) -> bool {
    let en = app.engine.lock();
    if !en.exporting || en.project.as_ref().is_none_or(|p| p.dir != dir) { return false; }
    let mut status = app.export_status.lock();
    if *status != ExportStatus::Rendering { return false; }
    *status = ExportStatus::Cancelled;
    true
}

#[tauri::command]
async fn export_project(handle: AppHandle, app: State<'_, App>, dir: PathBuf, options: Option<settings::ExportOpts>) -> Res<export::ExportResult> {
    let (pr, st, opts) = {
        let mut en = app.engine.lock();
        en.require_idle().map_err(e)?;
        let project = en.project.as_ref().filter(|p| p.dir == dir).ok_or("Активний проєкт змінився")?;
        let inputs = (project.clone(), en.style.clone().ok_or("немає стилю")?, options.unwrap_or_else(|| en.settings.export.clone()));
        *app.export_status.lock() = ExportStatus::Rendering;
        en.exporting = true;
        en.emit_state();
        inputs
    };
    let status = app.export_status.clone();
    let h = handle.clone();
    let job = tauri::async_runtime::spawn_blocking(move || {
        let mut last = None;
        export::export_with_progress(&pr, &st, &opts, |percent, stage| {
            {
                let mut status = status.lock();
                anyhow::ensure!(*status != ExportStatus::Cancelled, "Експорт скасовано. Попередні файли збережено.");
                if percent == export::PUBLISH { *status = ExportStatus::Publishing; }
            }
            if last != Some(percent) {
                last = Some(percent);
                let _ = h.emit("export-progress", ExportProgress { percent, stage });
            }
            Ok(())
        })
    }).await;
    let mut en = app.engine.lock();
    *app.export_status.lock() = ExportStatus::Idle;
    en.exporting = false;
    en.emit_state();
    let res = job.map_err(e)?.map_err(e)?;
    let p = en.project.as_mut().filter(|p| p.dir == dir).ok_or("Проєкт змінився під час експорту")?;
    let mut next = p.clone();
    next.final_file = Some("final.wav".into());
    next.final_srt = Some(res.srt_path.is_some());
    p.commit(next).map_err(e)?;
    let _ = handle.emit("project-updated", &*p);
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
    automatic: project::ClipEdit,
}

fn active_project<'a>(project: Option<&'a project::Project>, dir: &Path) -> Res<&'a project::Project> {
    project.filter(|p| p.dir == dir).ok_or_else(|| "Активний проєкт змінився".into())
}

fn find_take(app: &State<App>, id: &str, dir: &Path) -> Res<(PathBuf, project::TakeMeta)> {
    let en = app.engine.lock();
    let pr = active_project(en.project.as_ref(), dir)?;
    let t = pr.takes.iter().find(|t| t.id == id).cloned().ok_or("дубль не знайдено")?;
    Ok((pr.take_path(&t), t))
}

fn check_recording_project(app: &App, dir: &Path) -> Res<()> {
    let en = app.engine.lock();
    en.require_idle().map_err(e)?;
    if en.project.as_ref().is_none_or(|pr| pr.dir != dir) {
        return Err("Активний проєкт змінився".into());
    }
    Ok(())
}

#[tauri::command]
async fn list_recordings(app: State<'_, App>, dir: PathBuf) -> Res<Vec<recordings::Recording>> {
    check_recording_project(&app, &dir)?;
    tauri::async_runtime::spawn_blocking(move || recordings::list(&dir)).await.map_err(e)?.map_err(e)
}

#[tauri::command]
async fn recording_peaks(app: State<'_, App>, dir: PathBuf, segment: recordings::Segment) -> Res<TakePeaks> {
    check_recording_project(&app, &dir)?;
    tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<TakePeaks> {
        let (clip, rate) = segment.read(&dir)?;
        let seconds = clip.len() as f32 / rate as f32;
        Ok(TakePeaks {
            peaks: dsp::peaks(&clip, 1200), seconds, start: 0., end: seconds, cuts: vec![],
            automatic: project::ClipEdit { start: 0., end: seconds, cut_repeats: false },
        })
    }).await.map_err(e)?.map_err(e)
}

#[tauri::command]
async fn recording_audio(app: State<'_, App>, dir: PathBuf, segment: recordings::Segment) -> Res<tauri::ipc::Response> {
    check_recording_project(&app, &dir)?;
    let bytes = tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<_> {
        let (clip, rate) = segment.read(&dir)?;
        project::wav_bytes(&clip, rate)
    }).await.map_err(e)?.map_err(e)?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
async fn recover_recording(
    handle: AppHandle, app: State<'_, App>, dir: PathBuf, segment: recordings::Segment,
    phrase: usize, expected: String,
) -> Res<project::Project> {
    check_recording_project(&app, &dir)?;
    let engine = app.engine.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let (clip, rate) = segment.read(&dir).map_err(e)?;
        let mut en = engine.lock();
        en.require_idle().map_err(e)?;
        let pr = en.project.as_mut().filter(|pr| pr.dir == dir).ok_or("Активний проєкт змінився")?;
        recordings::add_take(pr, phrase, &expected, segment, &clip, rate).map_err(e)?;
        let updated = pr.clone();
        en.emit_state();
        let _ = handle.emit("project-updated", &updated);
        Ok(updated)
    }).await.map_err(e)?
}

/// The take as it will sound in the final (trimmed, repeats cut), or the whole recording.
#[tauri::command]
async fn take_audio(app: State<'_, App>, id: String, whole: bool, edit: Option<project::ClipEdit>, dir: PathBuf) -> Res<tauri::ipc::Response> {
    let (path, mut t) = find_take(&app, &id, &dir)?;
    if edit.is_some() {
        t.edit = edit;
    }
    let bytes = tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<Vec<u8>> {
        let (x, sr) = if whole { project::read_wav(&path)? } else { export::render_file(&path, &t)? };
        project::wav_bytes(&x, sr)
    })
    .await
    .map_err(e)?
    .map_err(e)?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
async fn take_peaks(app: State<'_, App>, id: String, n: usize, dir: PathBuf) -> Res<TakePeaks> {
    let (path, t) = find_take(&app, &id, &dir)?;
    tauri::async_runtime::spawn_blocking(move || -> anyhow::Result<TakePeaks> {
        let (x, sr) = project::read_wav(&path)?;
        let seconds = x.len() as f32 / sr as f32;
        let edit = t.active_edit(seconds);
        Ok(TakePeaks {
            peaks: dsp::peaks(&x, n.clamp(16, 4000)), seconds, start: edit.start, end: edit.end,
            automatic: t.automatic_edit(seconds), cuts: if edit.cut_repeats { t.cuts } else { vec![] },
        })
    })
    .await
    .map_err(e)?
    .map_err(e)
}

#[tauri::command]
fn edit_take(handle: AppHandle, app: State<App>, dir: PathBuf, id: String, edit: Option<project::ClipEdit>) -> Res<project::Project> {
    let mut en = app.engine.lock();
    en.require_idle().map_err(e)?;
    let pr = en.project.as_mut().filter(|p| p.dir == dir).ok_or("Активний проєкт змінився")?;
    pr.edit_take(&id, edit).map_err(e)?;
    let out = pr.clone();
    let _ = handle.emit("project-updated", &out);
    Ok(out)
}

#[tauri::command]
fn delete_take(handle: AppHandle, app: State<App>, dir: PathBuf, id: String) -> Res<project::Project> {
    let mut en = app.engine.lock();
    en.require_idle().map_err(e)?;
    let pr = en.project.as_mut().filter(|p| p.dir == dir).ok_or("Активний проєкт змінився")?;
    if pr.takes.iter().any(|t| t.id == id && t.good) {
        return Err("Спершу перемісти дубль у кошик".into());
    }
    pr.delete_take(&id).map_err(e)?;
    let out = pr.clone();
    en.emit_state();
    let _ = handle.emit("project-updated", &out);
    Ok(out)
}

fn output_path(pr: Option<&project::Project>, dir: &Path, subtitles: bool) -> Res<PathBuf> {
    let p = active_project(pr, dir)?;
    if p.final_file.is_none() { return Err("Спершу експортуй запис".into()); }
    if subtitles && p.final_srt != Some(true) { return Err("Експортуй запис із субтитрами".into()); }
    Ok(p.dir.join(if subtitles { "final.srt" } else { "final.wav" }))
}

#[tauri::command]
async fn final_audio(app: State<'_, App>, dir: PathBuf) -> Res<tauri::ipc::Response> {
    let path = output_path(app.engine.lock().project.as_ref(), &dir, false)?;
    let bytes = tauri::async_runtime::spawn_blocking(move || std::fs::read(path)).await.map_err(e)?.map_err(|_| "final.wav ще не зібрано".to_string())?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[tauri::command]
fn move_project(app: State<App>, dir: PathBuf, restore: bool) -> Res<()> {
    let mut en = app.engine.lock();
    en.require_idle().map_err(e)?;
    let current = en.project.as_ref().is_some_and(|p| p.dir == dir);
    let root = en.settings.projects_dir.clone();
    project::move_project(&root, &dir, restore).map_err(e)?;
    if current {
        en.close_project().map_err(e)?;
    }
    en.emit_state();
    Ok(())
}

#[tauri::command]
fn delete_project(app: State<App>, dir: PathBuf) -> Res<()> {
    let en = app.engine.lock();
    en.require_idle().map_err(e)?;
    project::delete_project(&en.settings.projects_dir, &dir).map_err(e)
}

/// The language the recogniser listens for in this project ("auto" detects it).
#[tauri::command]
fn set_project_language(handle: AppHandle, app: State<App>, dir: PathBuf, language: String) -> Res<project::Project> {
    let mut en = app.engine.lock();
    en.require_idle().map_err(e)?;
    let pr = en.project.as_mut().filter(|p| p.dir == dir).ok_or("Активний проєкт змінився")?;
    let mut next = pr.clone();
    next.language = language;
    pr.commit(next).map_err(e)?;
    let out = pr.clone();
    let _ = handle.emit("project-updated", &out);
    Ok(out)
}

#[tauri::command]
fn update_phrase(handle: AppHandle, app: State<App>, dir: PathBuf, idx: usize, text: String) -> Res<project::Project> {
    let mut en = app.engine.lock();
    en.require_idle().map_err(e)?;
    let rate = en.style.as_ref().map(|s| s.tempo.syllables_per_sec).unwrap_or(6.0);
    let pr = en.project.as_mut().filter(|p| p.dir == dir).ok_or("Активний проєкт змінився")?;
    pr.update_phrase(idx, &text, rate).map_err(e)?;
    let out = pr.clone();
    en.emit_state();
    let _ = handle.emit("project-updated", &out);
    Ok(out)
}

#[tauri::command]
fn insert_phrase(handle: AppHandle, app: State<App>, dir: PathBuf, after_idx: usize, text: String) -> Res<project::Project> {
    let mut en = app.engine.lock();
    en.require_idle().map_err(e)?;
    let rate = en.style.as_ref().map(|s| s.tempo.syllables_per_sec).unwrap_or(6.0);
    let pr = en.project.as_mut().filter(|p| p.dir == dir).ok_or("Активний проєкт змінився")?;
    let pos = pr.insert_phrase(after_idx, &text, rate).map_err(e)?;
    let out = pr.clone();
    en.goto(pos);
    let _ = handle.emit("project-updated", &out);
    Ok(out)
}

#[tauri::command]
fn archive_phrase(handle: AppHandle, app: State<App>, dir: PathBuf, idx: usize) -> Res<project::Project> {
    let mut en = app.engine.lock();
    en.require_idle().map_err(e)?;
    let pr = en.project.as_mut().filter(|p| p.dir == dir).ok_or("Активний проєкт змінився")?;
    pr.archive_phrase(idx).map_err(e)?;
    let out = pr.clone();
    let pos = if idx < en.phrase { en.phrase - 1 } else { en.phrase };
    en.goto(pos);
    let _ = handle.emit("project-updated", &out);
    Ok(out)
}

#[tauri::command]
fn restore_phrase(handle: AppHandle, app: State<App>, dir: PathBuf, id: String) -> Res<project::Project> {
    let mut en = app.engine.lock();
    en.require_idle().map_err(e)?;
    let rate = en.style.as_ref().map(|s| s.tempo.syllables_per_sec).unwrap_or(6.0);
    let pr = en.project.as_mut().filter(|p| p.dir == dir).ok_or("Активний проєкт змінився")?;
    let pos = pr.restore_phrase(&id, rate).map_err(e)?;
    let out = pr.clone();
    en.goto(pos);
    let _ = handle.emit("project-updated", &out);
    Ok(out)
}

#[tauri::command]
fn purge_phrase(handle: AppHandle, app: State<App>, dir: PathBuf, id: String) -> Res<project::Project> {
    let mut en = app.engine.lock();
    en.require_idle().map_err(e)?;
    let pr = en.project.as_mut().filter(|p| p.dir == dir).ok_or("Активний проєкт змінився")?;
    pr.purge_phrase(&id).map_err(e)?;
    let out = pr.clone();
    let _ = handle.emit("project-updated", &out);
    Ok(out)
}

#[tauri::command]
fn set_project_style(handle: AppHandle, app: State<App>, dir: PathBuf, style_id: String) -> Res<project::Project> {
    let st = find_style(&style_id)?;
    let mut en = app.engine.lock();
    en.require_idle().map_err(e)?;
    let rate = st.tempo.syllables_per_sec;
    let pr = en.project.as_mut().filter(|p| p.dir == dir).ok_or("Активний проєкт змінився")?;
    let mut next = pr.clone();
    next.style_id = style_id;
    next.recalc_timing(rate);
    next.final_file = None;
    pr.commit(next).map_err(e)?;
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
fn empty_trash(handle: AppHandle, app: State<App>, dir: PathBuf) -> Res<(project::Project, usize)> {
    let mut en = app.engine.lock();
    en.require_idle().map_err(e)?;
    let pr = en.project.as_mut().filter(|p| p.dir == dir).ok_or("Активний проєкт змінився")?;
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
fn focus_stage_phrase(handle: AppHandle, app: State<App>, dir: PathBuf, phrase: usize) -> Res<()> {
    {
        let mut en = app.engine.lock();
        let p = active_project(en.project.as_ref(), &dir)?;
        if phrase >= p.phrases.len() { return Err("Фразу змінено".into()); }
        en.goto(phrase);
    }
    let _ = handle.emit("focus-stage", ());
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
    text::decode_script(&bytes).map_err(e)
}

#[tauri::command]
async fn save_output_copy(app: State<'_, App>, dir: PathBuf, dest: PathBuf, subtitles: bool) -> Res<()> {
    let src = output_path(app.engine.lock().project.as_ref(), &dir, subtitles)?;
    tauri::async_runtime::spawn_blocking(move || copy_output(&src, &dest)).await.map_err(e)?
}

fn copy_output(src: &Path, dest: &Path) -> Res<()> {
    if dest.exists() && src.canonicalize().map_err(e)? == dest.canonicalize().map_err(e)? {
        return Ok(());
    }
    let mut input = std::fs::File::open(src).map_err(e)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dest.parent().ok_or("Некоректна папка")?).map_err(e)?;
    std::io::copy(&mut input, &mut tmp).map_err(e)?;
    tmp.as_file().sync_all().map_err(e)?;
    tmp.persist(dest).map_err(e)?;
    Ok(())
}

#[test]
fn delayed_output_requests_cannot_read_the_next_project() {
    let tmp = tempfile::tempdir().unwrap();
    let text = "Перший дубль.";
    let mut p = project::Project::create(tmp.path(), "A", text.into(), style::DEFAULT_STYLE.into(),
        "uk".into(), text::split(text, 5., 1., 8.)).unwrap();
    assert!(output_path(Some(&p), &p.dir, false).is_err());
    p.final_file = Some("final.wav".into());
    assert_eq!(output_path(Some(&p), &p.dir, false).unwrap(), p.dir.join("final.wav"));
    assert!(output_path(Some(&p), &p.dir, true).is_err());
    p.final_srt = Some(true);
    assert_eq!(output_path(Some(&p), &p.dir, true).unwrap(), p.dir.join("final.srt"));
    for subtitles in [true, false] {
        assert!(output_path(Some(&p), &tmp.path().join("B"), subtitles).is_err());
        assert!(output_path(None, &p.dir, subtitles).is_err());
    }
}

#[test]
fn saving_to_the_original_path_keeps_the_file_intact() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("final.wav");
    std::fs::write(&path, b"recording").unwrap();
    copy_output(&path, &path).unwrap();
    assert_eq!(std::fs::read(path).unwrap(), b"recording");
}

#[tauri::command]
fn export_style_file(id: String, dest: PathBuf) -> Res<()> {
    let st = find_style(&id)?;
    let json = serde_json::to_vec_pretty(&st).map_err(e)?;
    settings::write_atomic(&dest, &json).map_err(e)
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
fn close_project(app: State<App>) -> Res<()> {
    let mut en = app.engine.lock();
    en.close_project().map_err(e)?;
    en.emit_state();
    Ok(())
}

/// Open the microphone so the level meter is live (settings, first run).
#[tauri::command]
fn mic_off(app: State<App>) {
    app.engine.lock().release_capture();
}

#[tauri::command]
fn mic_on(app: State<App>) -> Res<String> {
    let mut en = app.engine.lock();
    en.request_capture().map_err(e)?;
    en.emit_state();
    Ok(en.state().device.unwrap_or_default())
}

/// While the user types a new shortcut, the global ones must not fire.
#[tauri::command]
fn suspend_hotkeys(handle: AppHandle, app: State<App>, on: bool) -> Res<()> {
    app.hotkeys_suspended.store(on, Ordering::Release);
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
    portable: bool,
    startup_errors: Vec<String>,
}

#[tauri::command]
fn app_info(handle: AppHandle, app: State<App>) -> AppInfo {
    AppInfo {
        version: handle.package_info().version.to_string(),
        os: std::env::consts::OS.into(),
        projects_dir: app.engine.lock().settings.projects_dir.clone(),
        data_dir: settings::data_dir(),
        portable: settings::portable(),
        startup_errors: app.startup_errors.lock().take().unwrap_or_default(),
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
                if !engine.lock().begin_shutdown() { return; }
                for task in h.state::<App>().downloads.lock().values() {
                    task.abort();
                }
                let handle = h.clone();
                // Do not block the UI thread, which also delivers engine events.
                std::thread::spawn(move || {
                    let started = std::time::Instant::now();
                    loop {
                        let transfers_done = handle.state::<App>().downloads.lock().is_empty()
                            || started.elapsed() > std::time::Duration::from_secs(2);
                        {
                            let mut en = engine.lock();
                            if started.elapsed() > std::time::Duration::from_secs(12) && en.pending_count() > 0 {
                                en.recover_pending();
                            }
                            if transfers_done && en.pending_count() == 0 && !en.exporting {
                                break;
                            }
                        }
                        std::thread::sleep(std::time::Duration::from_millis(100));
                    }
                    handle.exit(0);
                });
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
            let mut notices = Vec::new();
            let cfg = settings::load().unwrap_or_else(|err| {
                notices.push(format!("Не вдалося прочитати settings.json. Застосовано типові налаштування, автоочищення вимкнено. {err}"));
                settings::Settings { trash_days: 0, ..Default::default() }
            });
            project::clean_trash(&cfg.projects_dir, cfg.trash_days);
            let stt = stt::Stt::spawn();
            let h = app.handle().clone();
            let emit: session::Emit = std::sync::Arc::new(move |ev, payload| {
                let _ = h.emit(ev, payload);
            });
            let (engine, rx) = Engine::new(emit, stt.clone(), cfg.clone());
            Engine::run(engine.clone(), rx);
            app.manage(App {
                engine: engine.clone(),
                stt: stt.clone(),
                shortcuts: Mutex::new(vec![]),
                hotkeys_suspended: AtomicBool::new(false),
                downloads: Mutex::default(),
                startup_errors: Mutex::new(Some(notices)),
                export_status: std::sync::Arc::new(Mutex::new(ExportStatus::Idle)),
            });

            // The initial load shares the same guard as manual model and GPU changes.
            if stt::model_identity(&cfg.stt_model).is_some() && stt::model_path(&settings::models_dir(), &cfg.stt_model).is_file() {
                let change = ModelChange::begin(&engine).map_err(std::io::Error::other)?;
                let h = app.handle().clone();
                tauri::async_runtime::spawn(async move {
                    if let Err(err) = change.reload(&h, &stt, None, None).await {
                        report_error(&h, err);
                    }
                });
            }
            if let Err(err) = register_hotkeys(app.handle(), &app.state::<App>(), &cfg.hotkeys) {
                report_error(app.handle(), err);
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
                let _ = w.emit_to(w.label(), "window-hidden", ());
                if w.label() == "main" {
                    w.app_handle().state::<App>().engine.lock().set_preview_hidden(true);
                }
            } else if w.label() == "main" && matches!(ev, tauri::WindowEvent::Focused(true))
                && let Some(app) = w.app_handle().try_state::<App>()
            {
                app.engine.lock().set_preview_hidden(false);
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_settings,
            load_draft,
            save_draft,
            save_settings,
            save_prompter,
            list_styles,
            list_devices,
            list_models,
            install_model,
            cancel_model_install,
            delete_model,
            use_model,
            split_text,
            mark_phrases,
            create_project,
            open_project,
            current_project,
            list_projects,
            move_project,
            set_take_good,
            export_project,
            cancel_export,
            session_state,
            session_action,
            toggle_prompter,
            reveal,
            attach_reference,
            style_sample,
            tts_sample,
            take_audio,
            take_peaks,
            list_recordings,
            recording_peaks,
            recording_audio,
            recover_recording,
            edit_take,
            delete_take,
            final_audio,
            delete_project,
            close_project,
            set_project_language,
            update_phrase,
            insert_phrase,
            archive_phrase,
            restore_phrase,
            purge_phrase,
            set_project_style,
            rename_project,
            empty_trash,
            jump_uncovered,
            focus_stage_phrase,
            read_script_file,
            save_output_copy,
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
