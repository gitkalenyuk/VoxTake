//! Local speech recognition (whisper.cpp) and the model manager.

use crate::align::HeardWord;
use anyhow::{Context, Result, anyhow};
use crossbeam_channel::{Receiver, Sender, unbounded};
use serde::Serialize;
use std::path::{Path, PathBuf};
use whisper_rs::WhisperContext;

#[derive(Debug, Clone, Serialize)]
pub struct ModelInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub size_mb: u32,
    pub note: &'static str,
    pub installed: bool,
    pub incomplete: bool,
}

pub const CATALOG: &[(&str, &str, u32, &str)] = &[
    ("tiny", "Whisper Tiny", 75, "Найшвидша, для слабких ПК, точність низька"),
    ("base-q5_1", "Whisper Base (q5)", 57, "Дуже швидка, стиснута"),
    ("base", "Whisper Base", 142, "Швидка, добра для живої підсвітки"),
    ("small-q5_1", "Whisper Small (q5)", 181, "Баланс швидкості й точності"),
    ("small", "Whisper Small", 466, "Рекомендована для CPU"),
    ("medium-q5_0", "Whisper Medium (q5)", 514, "Точна, стиснута"),
    ("medium", "Whisper Medium", 1460, "Точна, повільніша на CPU"),
    ("large-v3-turbo-q5_0", "Whisper Large v3 Turbo (q5)", 547, "Найкраща якість на розмір"),
    ("large-v3-turbo", "Whisper Large v3 Turbo", 1550, "Висока якість, швидка на GPU"),
    ("large-v3", "Whisper Large v3", 2950, "Максимальна точність, потрібен GPU"),
];

pub fn model_path(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("ggml-{id}.bin"))
}

/// Remove a downloaded model and any leftover `.part` file.
pub fn delete_model_files(dir: &Path, id: &str) -> Result<()> {
    if !CATALOG.iter().any(|(m, ..)| *m == id) {
        return Err(anyhow!("невідома модель {id}"));
    }
    let p = model_path(dir, id);
    let part = p.with_extension("part");
    for f in [p, part] {
        if f.exists() {
            std::fs::remove_file(f)?;
        }
    }
    Ok(())
}

pub fn list_models(dir: &Path) -> Vec<ModelInfo> {
    CATALOG
        .iter()
        .map(|(id, name, size, note)| {
            let file = model_path(dir, id).metadata().ok().filter(|m| m.is_file());
            let installed = file.as_ref().is_some_and(|m| model_identity(id).is_some_and(|(len, _)| m.len() == len));
            ModelInfo { id, name, size_mb: *size, note, installed, incomplete: file.is_some() && !installed }
        })
        .collect()
}

// Pinned to the same repository revision as the download URL. SHA-256 values
// and exact lengths come from the upstream LFS manifest (?blobs=true).
const MODEL_REVISION: &str = "5359861c739e955e79d9a303bcbc70fb988958b1";

pub fn model_identity(id: &str) -> Option<(u64, &'static str)> {
    Some(match id {
        "base-q5_1" => (59_707_625, "422f1ae452ade6f30a004d7e5c6a43195e4433bc370bf23fac9cc591f01a8898"),
        "base" => (147_951_465, "60ed5bc3dd14eea856493d334349b405782ddcaf0028d4b5df4088345fba2efe"),
        "large-v3-turbo-q5_0" => (574_041_195, "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2"),
        "large-v3-turbo" => (1_624_555_275, "1fc70f774d38eb169993ac391eea357ef47c88757ef72ee5943879b7e8e2bc69"),
        "large-v3" => (3_095_033_483, "64d182b440b98d5203c4f9bd541544d84c605196c4f7b845dfa11fb23594d1e2"),
        "medium-q5_0" => (539_212_467, "19fea4b380c3a618ec4723c3eef2eb785ffba0d0538cf43f8f235e7b3b34220f"),
        "medium" => (1_533_763_059, "6c14d5adee5f86394037b4e4e8b59f1673b6cee10e3cf0b11bbdbee79c156208"),
        "small-q5_1" => (190_085_487, "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb"),
        "small" => (487_601_967, "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b"),
        "tiny" => (77_691_713, "be07e048e1e599ad46341c8d2a135645097a538221678b7acdd1b1919c6e1b21"),
        _ => return None,
    })
}

pub fn model_url(id: &str) -> String {
    format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/{MODEL_REVISION}/ggml-{id}.bin")
}

fn verify_model(id: &str, bytes: u64, hash: &str) -> Result<()> {
    let (size, expected) = model_identity(id).ok_or_else(|| anyhow!("Невідома модель {id}"))?;
    anyhow::ensure!(bytes == size, "Модель завантажено не повністю ({bytes} із {size} байтів)");
    anyhow::ensure!(hash == expected, "Контрольна сума моделі не збігається. Завантаж файл повторно");
    Ok(())
}

pub type Downloads = parking_lot::Mutex<std::collections::HashMap<String, futures_util::future::AbortHandle>>;

/// Keep the lock only while changing the registry. A cancelled request drops the
/// response stream and the temporary file before a retry can claim the same id.
pub async fn with_download<T>(active: &Downloads, id: &str, task: impl Future<Output = Result<T>>) -> Result<Option<T>> {
    use std::collections::hash_map::Entry;
    struct Claim<'a>(&'a Downloads, &'a str);
    impl Drop for Claim<'_> {
        fn drop(&mut self) {
            self.0.lock().remove(self.1);
        }
    }

    anyhow::ensure!(model_identity(id).is_some(), "Невідома модель");
    let (transfer, abort) = futures_util::future::abortable(task);
    match active.lock().entry(id.to_owned()) {
        Entry::Occupied(_) => return Err(anyhow!("Ця модель вже завантажується")),
        Entry::Vacant(slot) => { slot.insert(abort); }
    }
    let _claim = Claim(active, id);
    transfer.await.ok().transpose()
}

/// Never expose a partial or corrupt download as an installed model.
pub async fn download_model(dir: &Path, id: &str, mut progress: impl FnMut(u64, u64)) -> Result<PathBuf> {
    use futures_util::StreamExt;
    use sha2::{Digest, Sha256};
    use std::time::Duration;
    use tokio::io::AsyncWriteExt;
    let (total, _) = model_identity(id).ok_or_else(|| anyhow!("Невідома модель {id}"))?;
    tokio::fs::create_dir_all(dir).await?;
    let dst = model_path(dir, id);
    anyhow::ensure!(!dst.exists(), "Модель уже встановлено");
    let resp = reqwest::Client::builder()
        .user_agent(concat!("VoxTake/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(90))
        .build()?
        .get(model_url(id))
        .send()
        .await?
        .error_for_status()?;
    if let Some(len) = resp.content_length() {
        anyhow::ensure!(len == total, "Сервер повернув неочікуваний розмір моделі ({len} замість {total})");
    }
    let (file, tmp) = tempfile::Builder::new().prefix("whisper-").suffix(".part").tempfile_in(dir)?.into_parts();
    let mut f = tokio::io::BufWriter::with_capacity(256 * 1024, tokio::fs::File::from_std(file));
    let mut digest = Sha256::new();
    let mut done = 0u64;
    let mut stream = resp.bytes_stream();
    let mut last_report = std::time::Instant::now();
    progress(0, total);
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        done += chunk.len() as u64;
        anyhow::ensure!(done <= total, "Перевищено розмір файлу моделі");
        digest.update(&chunk);
        f.write_all(&chunk).await?;
        if last_report.elapsed() >= Duration::from_millis(100) {
            progress(done, total);
            last_report = std::time::Instant::now();
        }
    }
    verify_model(id, done, &format!("{:x}", digest.finalize()))?;
    f.flush().await?;
    let file = f.into_inner();
    file.sync_all().await?;
    drop(file.into_std().await);
    tmp.persist_noclobber(&dst)?;
    progress(done, total);
    Ok(dst)
}

// ---------------- recogniser worker ----------------

pub struct Job {
    pub audio: Vec<f32>,
    pub language: Option<String>,
    pub prompt: String,
    /// partial passes use a shorter audio context: faster, slightly less exact
    pub fast: bool,
    pub reply: Sender<Result<Vec<HeardWord>>>,
}

/// The GPU backend built into this binary, if any (Metal on macOS).
pub fn gpu_backend() -> Option<&'static str> {
    if cfg!(feature = "cuda") {
        Some("CUDA")
    } else if cfg!(feature = "vulkan") {
        Some("Vulkan")
    } else if cfg!(target_os = "macos") {
        Some("Metal")
    } else {
        None
    }
}

/// A GPU worker program and the folder with its runtime libraries.
#[derive(Clone, Debug)]
pub struct Worker {
    pub exe: PathBuf,
    pub lib_dir: Option<PathBuf>,
}

#[derive(Clone, Debug, Serialize, Default)]
pub struct LoadInfo {
    /// "CPU", "Metal", "CUDA", "Vulkan"
    pub device: String,
    pub gpu: bool,
    pub log: String,
}

enum Msg {
    Load(PathBuf, bool, Option<Worker>, Sender<Result<LoadInfo>>),
    Run(Job),
    #[cfg(test)]
    DisconnectWorker,
}

enum LiveMsg {
    /// a second state on the same model, or None when the model went to a GPU worker
    State(Option<whisper_rs::WhisperState>),
    Run(Job, Sender<Msg>),
}

pub struct DeviceChange {
    pub recovered: bool,
    pub message: String,
}

/// Handle to the recogniser threads. On the CPU there are two states on one model:
/// one for the verdicts, one for the live passes, so a verdict never stalls the prompter.
#[derive(Clone)]
pub struct Stt {
    tx: Sender<Msg>,
    live: Sender<LiveMsg>,
    pub changes: Receiver<DeviceChange>,
}

impl Stt {
    pub fn spawn() -> Self {
        let (tx, rx) = unbounded::<Msg>();
        let (live_tx, live_rx) = unbounded::<LiveMsg>();
        let (notify, changes) = unbounded();
        let to_live = live_tx.clone();
        std::thread::Builder::new()
            .name("stt".into())
            .spawn(move || worker(rx, to_live, notify))
            .expect("stt thread");
        std::thread::Builder::new()
            .name("stt-live".into())
            .spawn(move || {
                let mut state: Option<whisper_rs::WhisperState> = None;
                for msg in live_rx {
                    match msg {
                        LiveMsg::State(s) => state = s,
                        LiveMsg::Run(job, fallback) => match state.as_mut() {
                            Some(st) => {
                                let r = run(st, &job, live_threads());
                                let _ = job.reply.send(r);
                            }
                            // no second state (GPU): the main recogniser is fast enough for both
                            None => {
                                let _ = fallback.send(Msg::Run(job));
                            }
                        },
                    }
                }
            })
            .expect("stt live thread");
        Self { tx, live: live_tx, changes }
    }

    /// Load a model in-process, or in the GPU worker when one is given.
    pub fn load(&self, path: PathBuf, use_gpu: bool, worker: Option<Worker>) -> Result<LoadInfo> {
        let (tx, rx) = unbounded();
        self.tx.send(Msg::Load(path, use_gpu, worker, tx)).map_err(|_| anyhow!("stt thread stopped"))?;
        let result = rx.recv().map_err(|_| anyhow!("stt thread stopped"))?;
        // A selected model supersedes notices from the previous device.
        while self.changes.try_recv().is_ok() {}
        result
    }

    pub fn submit(&self, job: Job) {
        if job.fast {
            // Hold the fallback route only for this job. A permanent sender
            // on each thread would keep both channels and the model alive.
            let _ = self.live.send(LiveMsg::Run(job, self.tx.clone()));
        } else {
            let _ = self.tx.send(Msg::Run(job));
        }
    }
}

fn cores() -> i32 {
    std::thread::available_parallelism().map(|n| n.get() as i32).unwrap_or(4)
}

fn threads() -> i32 {
    (cores() / 2).clamp(2, 10)
}

fn live_threads() -> i32 {
    (cores() * 2 / 5).clamp(2, 8)
}

fn load_local(path: &Path, use_gpu: bool, live: &Sender<LiveMsg>)
    -> Result<(WhisperContext, whisper_rs::WhisperState, LoadInfo)>
{
    let p = path.to_str().context("шлях до моделі")?;
    let gpu = use_gpu && gpu_backend().is_some();
    let params = crate::whisper_run::context_params(p, gpu);
    let ctx = WhisperContext::new_with_params(p, params).map_err(|e| anyhow!("модель не завантажилась: {e:?}"))?;
    let state = ctx.create_state().map_err(|e| anyhow!("{e:?}"))?;
    if !gpu {
        // Live passes only need word order. Skip DTW and keep them off the
        // final recognition thread. If memory is tight, share the main queue.
        let opts = whisper_rs::WhisperContextParameters { use_gpu: false, ..Default::default() };
        let live_state = WhisperContext::new_with_params(p, opts).ok().and_then(|lc| lc.create_state().ok());
        let _ = live.send(LiveMsg::State(live_state));
    }
    let device = if gpu { gpu_backend().unwrap_or("CPU") } else { "CPU" };
    Ok((ctx, state, LoadInfo { device: device.into(), gpu, log: String::new() }))
}

fn worker(rx: Receiver<Msg>, live: Sender<LiveMsg>, notify: Sender<DeviceChange>) {
    whisper_rs::install_logging_hooks();
    let mut local = None;
    let mut child: Option<(Child, PathBuf)> = None;
    for msg in rx {
        match msg {
            Msg::Load(path, use_gpu, w, reply) => {
                let _ = live.send(LiveMsg::State(None));
                local = None;
                child = None;
                let result = if let Some(w) = w {
                    Child::start(&w).and_then(|mut c| {
                        let info = c.load(&path)?;
                        child = Some((c, path));
                        Ok(info)
                    })
                } else {
                    load_local(&path, use_gpu, &live).map(|(ctx, st, info)| {
                        local = Some((ctx, st));
                        info
                    })
                };
                let _ = reply.send(result);
            }
            #[cfg(test)]
            Msg::DisconnectWorker => {
                if let Some((c, _)) = &mut child {
                    let _ = c.proc.kill();
                    let _ = c.proc.wait();
                }
            }
            Msg::Run(job) => {
                if let Some((c, path)) = &mut child {
                    match c.run(&job) {
                        Ok(words) => {
                            let _ = job.reply.send(Ok(words));
                            continue;
                        }
                        Err(error) => {
                            // Drop the stuck worker before allocating CPU memory.
                            // Process this same audio again, including live jobs.
                            let path = path.clone();
                            child = None;
                            match load_local(&path, false, &live) {
                                Ok((ctx, st, _)) => {
                                    local = Some((ctx, st));
                                    let _ = notify.send(DeviceChange {
                                        recovered: true,
                                        message: format!("{error}. Розпізнавання продовжується на процесорі"),
                                    });
                                }
                                Err(reload) => {
                                    let message = format!("{error}. Не вдалося відкрити модель на процесорі: {reload}");
                                    let _ = notify.send(DeviceChange { recovered: false, message: message.clone() });
                                    let _ = job.reply.send(Err(anyhow!(message)));
                                    continue;
                                }
                            }
                        }
                    }
                }
                let result = match local.as_mut() {
                    None => Err(anyhow!("модель розпізнавання не завантажена")),
                    Some((_, st)) => run(st, &job, threads()),
                };
                let _ = job.reply.send(result);
            }
        }
    }
}

struct PipeRequest {
    request: serde_json::Value,
    reply: Sender<Result<serde_json::Value>>,
}

// stdin can block as well as stdout when a GPU driver hangs. Give the
// recogniser thread ownership of the process and bound the whole exchange.
fn pipe_loop(mut input: impl std::io::Write, mut output: impl std::io::BufRead, requests: Receiver<PipeRequest>) {
    for msg in requests {
        let response = (|| {
            writeln!(input, "{}", msg.request).context("GPU-модуль зупинився")?;
            input.flush()?;
            let mut line = String::new();
            if output.read_line(&mut line)? == 0 {
                return Err(anyhow!("GPU-модуль зупинився. Перевір бібліотеки відеокарти"));
            }
            let v: serde_json::Value = serde_json::from_str(&line).context("відповідь GPU-модуля")?;
            if v["ok"].as_bool() != Some(true) {
                return Err(anyhow!("GPU-модуль: {}", v["error"].as_str().unwrap_or("помилка")));
            }
            Ok(v)
        })();
        if msg.reply.send(response).is_err() { break; }
    }
}

fn request_gpu(pipe: &Sender<PipeRequest>, request: serde_json::Value, timeout: std::time::Duration) -> Result<serde_json::Value> {
    let (reply, result) = crossbeam_channel::bounded(1);
    pipe.send(PipeRequest { request, reply }).map_err(|_| anyhow!("GPU-модуль зупинився"))?;
    result.recv_timeout(timeout).map_err(|error| match error {
        crossbeam_channel::RecvTimeoutError::Disconnected => anyhow!("GPU-модуль зупинився"),
        crossbeam_channel::RecvTimeoutError::Timeout => anyhow!("Відеокарта не відповідає"),
    })?
}

/// The GPU worker process, spoken to with JSON lines.
struct Child {
    proc: std::process::Child,
    pipe: Sender<PipeRequest>,
}

impl Child {
    fn start(w: &Worker) -> Result<Self> {
        use std::process::{Command, Stdio};
        let mut cmd = Command::new(&w.exe);
        if let Some(dir) = &w.lib_dir {
            // the runtime DLLs are found through PATH
            let path = std::env::var_os("PATH").unwrap_or_default();
            let mut parts = vec![dir.clone()];
            parts.extend(std::env::split_paths(&path));
            cmd.env("PATH", std::env::join_paths(parts)?);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000);
        }
        let mut proc = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .with_context(|| format!("не запускається {}", w.exe.display()))?;
        let stdin = proc.stdin.take().context("stdin")?;
        let stdout = std::io::BufReader::new(proc.stdout.take().context("stdout")?);
        let (pipe, requests) = unbounded();
        let mut child = Self { proc, pipe };
        if let Err(err) = std::thread::Builder::new().name("gpu-io".into()).spawn(move || {
            pipe_loop(stdin, stdout, requests)
        }) {
            let _ = child.proc.kill();
            return Err(err.into());
        }
        Ok(child)
    }

    fn load(&mut self, model: &std::path::Path) -> Result<LoadInfo> {
        let v = request_gpu(&self.pipe, serde_json::json!({ "cmd": "load", "model": model.to_string_lossy() }),
            std::time::Duration::from_secs(90))?;
        let gpu = v["gpu"].as_bool().unwrap_or(false);
        Ok(LoadInfo {
            device: if gpu { v["backend"].as_str().unwrap_or("GPU").to_string() } else { "CPU".into() },
            gpu,
            log: v["log"].as_str().unwrap_or("").to_string(),
        })
    }

    fn run(&mut self, job: &Job) -> Result<Vec<HeardWord>> {
        use base64::Engine as _;
        let bytes: Vec<u8> = job.audio.iter().flat_map(|s| s.to_le_bytes()).collect();
        let timeout = std::time::Duration::from_secs(15 + job.audio.len() as u64 / 8_000);
        let v = request_gpu(&self.pipe, serde_json::json!({
            "cmd": "run",
            "audio": base64::engine::general_purpose::STANDARD.encode(bytes),
            "language": job.language,
            "prompt": job.prompt,
            "fast": job.fast,
        }), timeout)?;
        Ok(v["words"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|w| HeardWord::new(w["text"].as_str().unwrap_or(""), w["start"].as_f64().unwrap_or(0.0) as f32, w["end"].as_f64().unwrap_or(0.0) as f32))
            .filter(|w| !w.norm.is_empty())
            .collect())
    }

}

impl Drop for Child {
    fn drop(&mut self) {
        let _ = request_gpu(&self.pipe, serde_json::json!({ "cmd": "quit" }), std::time::Duration::from_millis(100));
        if !matches!(self.proc.try_wait(), Ok(Some(_))) {
            let _ = self.proc.kill();
            let _ = self.proc.wait();
        }
    }
}

fn run(st: &mut whisper_rs::WhisperState, job: &Job, n_threads: i32) -> Result<Vec<HeardWord>> {
    let words = crate::whisper_run::run(st, &job.audio, job.language.as_deref(), &job.prompt, job.fast, n_threads).map_err(|e| anyhow!("розпізнавання: {e}"))?;
    Ok(words.into_iter().map(|w| HeardWord::new(&w.text, w.start, w.end)).filter(|w| !w.norm.is_empty()).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dropping_the_last_recognizer_releases_worker_threads() {
        let stt = Stt::spawn();
        let changes = stt.changes.clone();
        drop(stt);
        assert!(matches!(changes.recv_timeout(std::time::Duration::from_secs(3)), Err(crossbeam_channel::RecvTimeoutError::Disconnected)));
    }

    #[test]
    fn gpu_request_handles_a_stalled_pipe_and_an_unexpected_eof() {
        let (tx, rx) = unbounded();
        let r = request_gpu(&tx, serde_json::json!({}), std::time::Duration::from_millis(5));
        assert!(r.unwrap_err().to_string().contains("не відповідає"));
        drop(rx);
        let (tx, rx) = unbounded();
        let worker = std::thread::spawn(move || pipe_loop(std::io::sink(), std::io::empty(), rx));
        let r = request_gpu(&tx, serde_json::json!({}), std::time::Duration::from_secs(2));
        assert!(r.unwrap_err().to_string().contains("зупинився"));
        drop(tx);
        worker.join().unwrap();
    }

    #[test]
    #[ignore = "requires a local CUDA helper, compatible hardware, speech fixture and model"]
    fn gpu_disconnect_retries_the_same_utterance_on_cpu() {
        let dir = PathBuf::from(std::env::var_os("VOXTAKE_QA_DIR").unwrap());
        let worker = Worker {
            exe: std::env::var_os("VOXTAKE_QA_WORKER").unwrap().into(),
            lib_dir: std::env::var_os("VOXTAKE_QA_GPU_LIBS").map(Into::into),
        };
        let stt = Stt::spawn();
        let info = stt.load(model_path(&dir, "small-q5_1"), true, Some(worker)).unwrap();
        assert!(info.gpu);
        // Only terminate the disposable test worker that this Stt owns.
        stt.tx.send(Msg::DisconnectWorker).unwrap();
        let (x, sr) = crate::project::read_wav(&dir.join("uk-1.wav")).unwrap();
        let audio = crate::dsp::resample(&x, sr, 16_000);
        let (reply, result) = crossbeam_channel::bounded(1);
        stt.submit(Job { audio, language: Some("uk".into()), prompt: String::new(), fast: false, reply });
        let words = result.recv_timeout(std::time::Duration::from_secs(90)).unwrap().unwrap();
        let change = stt.changes.recv_timeout(std::time::Duration::from_secs(2)).unwrap();
        assert!(change.recovered && words.len() >= 8);
        println!("{} recovered on CPU with {} words", info.device, words.len());
    }

    #[test]
    fn catalog_has_pinned_identities_and_rejects_bad_downloads() {
        for (id, _, mb, _) in CATALOG {
            let (len, sha) = model_identity(id).expect("missing model identity");
            assert!(len.abs_diff(*mb as u64 * 1024 * 1024) < 10 * 1024 * 1024);
            assert_eq!(sha.len(), 64);
            assert!(sha.chars().all(|c| c.is_ascii_hexdigit()));
            assert!(verify_model(id, len, sha).is_ok());
            assert!(verify_model(id, len - 1, sha).is_err());
            assert!(verify_model(id, len, &"0".repeat(64)).is_err());
        }
        assert!(model_identity("../tiny").is_none());
    }

    #[test]
    fn model_list_distinguishes_incomplete_files_from_models() {
        let dir = tempfile::tempdir().unwrap();
        let bin = model_path(dir.path(), "tiny");
        let tiny = || list_models(dir.path()).into_iter().find(|m| m.id == "tiny").unwrap();
        assert!(!tiny().installed && !tiny().incomplete);
        std::fs::write(&bin, b"partial").unwrap();
        assert!(!tiny().installed && tiny().incomplete);
        delete_model_files(dir.path(), "tiny").unwrap();
        std::fs::create_dir(bin).unwrap();
        assert!(!tiny().installed && !tiny().incomplete);
    }

    #[tokio::test]
    async fn cancelling_a_model_drops_partial_file_and_allows_retry() {
        let dir = tempfile::tempdir().unwrap();
        let downloads = Downloads::default();
        let partial = tempfile::Builder::new().suffix(".part").tempfile_in(dir.path()).unwrap();
        let path = partial.path().to_owned();
        let wait = async move {
            let _file = partial;
            std::future::pending::<Result<()>>().await
        };
        let mut job = std::pin::pin!(with_download(&downloads, "tiny", wait));
        assert!(futures_util::poll!(&mut job).is_pending());
        assert!(path.exists());
        assert!(with_download(&downloads, "tiny", async { Ok(()) }).await.is_err());
        assert_eq!(with_download(&downloads, "small", async { Ok(7) }).await.unwrap(), Some(7));
        downloads.lock().get("tiny").unwrap().abort();
        assert_eq!(job.await.unwrap(), None);
        assert!(!path.exists() && downloads.lock().is_empty());
        assert!(with_download(&downloads, "tiny", async { Err::<(), _>(anyhow!("offline")) }).await.is_err());
        assert_eq!(with_download(&downloads, "tiny", async { Ok(3) }).await.unwrap(), Some(3));
        assert!(downloads.lock().is_empty());
    }

    #[test]
    fn delete_model_files_removes_bin_and_part() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();

        let bin = model_path(dir, "tiny");
        let part = bin.with_extension("part");
        std::fs::write(&bin, b"bin").unwrap();
        std::fs::write(&part, b"part").unwrap();

        delete_model_files(dir, "tiny").unwrap();
        assert!(!bin.exists());
        assert!(!part.exists());

        // Idempotent when files are already absent, rejects unknown ids
        delete_model_files(dir, "tiny").unwrap();
        assert!(delete_model_files(dir, "../evil").is_err());
    }
}
