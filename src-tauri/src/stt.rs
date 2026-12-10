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
        .map(|(id, name, size, note)| ModelInfo {
            id,
            name,
            size_mb: *size,
            note,
            installed: model_path(dir, id).exists(),
        })
        .collect()
}

pub fn model_url(id: &str) -> String {
    format!("https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-{id}.bin")
}

/// Download a model to `<dir>/ggml-<id>.bin`, reporting (done, total) bytes.
pub async fn download_model(dir: &Path, id: &str, mut progress: impl FnMut(u64, u64)) -> Result<PathBuf> {
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;
    if !CATALOG.iter().any(|(m, ..)| *m == id) {
        return Err(anyhow!("невідома модель {id}"));
    }
    tokio::fs::create_dir_all(dir).await?;
    let dst = model_path(dir, id);
    let part = dst.with_extension("part");
    let resp = reqwest::Client::builder()
        .user_agent("VoxTake/0.1")
        .build()?
        .get(model_url(id))
        .send()
        .await?
        .error_for_status()?;
    let total = resp.content_length().unwrap_or(0);
    let mut f = tokio::fs::File::create(&part).await?;
    let mut done = 0u64;
    let mut stream = resp.bytes_stream();
    let mut last_report = 0u64;
    while let Some(chunk) = stream.next().await {
        let chunk = chunk?;
        f.write_all(&chunk).await?;
        done += chunk.len() as u64;
        if done - last_report > 512 * 1024 || done == total {
            progress(done, total);
            last_report = done;
        }
    }
    f.flush().await?;
    drop(f);
    tokio::fs::rename(&part, &dst).await?;
    progress(done, total.max(done));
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
}

enum LiveMsg {
    /// a second state on the same model, or None when the model went to a GPU worker
    State(Option<whisper_rs::WhisperState>),
    Run(Job),
}

/// Handle to the recogniser threads. On the CPU there are two states on one model:
/// one for the verdicts, one for the live passes, so a verdict never stalls the prompter.
#[derive(Clone)]
pub struct Stt {
    tx: Sender<Msg>,
    live: Sender<LiveMsg>,
}

impl Stt {
    pub fn spawn() -> Self {
        let (tx, rx) = unbounded::<Msg>();
        let (live_tx, live_rx) = unbounded::<LiveMsg>();
        let to_live = live_tx.clone();
        std::thread::Builder::new()
            .name("stt".into())
            .spawn(move || worker(rx, to_live))
            .expect("stt thread");
        let fallback = tx.clone();
        std::thread::Builder::new()
            .name("stt-live".into())
            .spawn(move || {
                let mut state: Option<whisper_rs::WhisperState> = None;
                for msg in live_rx {
                    match msg {
                        LiveMsg::State(s) => state = s,
                        LiveMsg::Run(job) => match state.as_mut() {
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
        Self { tx, live: live_tx }
    }

    /// Load a model in-process, or in the GPU worker when one is given.
    pub fn load(&self, path: PathBuf, use_gpu: bool, worker: Option<Worker>) -> Result<LoadInfo> {
        let (tx, rx) = unbounded();
        self.tx.send(Msg::Load(path, use_gpu, worker, tx)).map_err(|_| anyhow!("stt thread stopped"))?;
        rx.recv().map_err(|_| anyhow!("stt thread stopped"))?
    }

    pub fn submit(&self, job: Job) {
        if job.fast {
            let _ = self.live.send(LiveMsg::Run(job));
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

fn worker(rx: Receiver<Msg>, live: Sender<LiveMsg>) {
    whisper_rs::install_logging_hooks();
    let mut ctx: Option<WhisperContext> = None;
    let mut state = None;
    let mut child: Option<Child> = None;
    for msg in rx {
        match msg {
            Msg::Load(path, use_gpu, w, reply) => {
                // drop whatever ran before
                let _ = live.send(LiveMsg::State(None));
                state = None;
                ctx = None;
                if let Some(mut c) = child.take() {
                    c.stop();
                }
                let r = match w {
                    Some(w) => Child::start(&w).and_then(|mut c| match c.load(&path) {
                        Ok(info) => {
                            child = Some(c);
                            Ok(info)
                        }
                        Err(e) => {
                            c.stop();
                            Err(e)
                        }
                    }),
                    None => (|| -> Result<LoadInfo> {
                        let p = path.to_str().context("шлях до моделі")?;
                        let gpu = use_gpu && gpu_backend().is_some();
                        let params = crate::whisper_run::context_params(p, gpu);
                        let c = WhisperContext::new_with_params(p, params).map_err(|e| anyhow!("модель не завантажилась: {e:?}"))?;
                        state = Some(c.create_state().map_err(|e| anyhow!("{e:?}"))?);
                        if !gpu {
                            // the live passes get a model of their own, loaded without DTW:
                            // they run beside the verdicts and stay quick
                            let live_state = WhisperContext::new_with_params(p, crate::whisper_run::context_params_live()).ok().and_then(|lc| lc.create_state().ok());
                            let _ = live.send(LiveMsg::State(live_state));
                        }
                        ctx = Some(c);
                        Ok(LoadInfo { device: if gpu { gpu_backend().unwrap_or("CPU").into() } else { "CPU".into() }, gpu, log: String::new() })
                    })(),
                };
                let _ = reply.send(r);
            }
            Msg::Run(job) => {
                let r = if let Some(c) = child.as_mut() {
                    c.run(&job)
                } else {
                    match state.as_mut() {
                        None => Err(anyhow!("модель розпізнавання не завантажена")),
                        Some(st) => run(st, &job, threads()),
                    }
                };
                let _ = job.reply.send(r);
            }
        }
    }
    drop(ctx);
    if let Some(mut c) = child {
        c.stop();
    }
}

/// The GPU worker process, spoken to with JSON lines.
struct Child {
    proc: std::process::Child,
    stdin: std::process::ChildStdin,
    stdout: std::io::BufReader<std::process::ChildStdout>,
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
        Ok(Self { proc, stdin, stdout })
    }

    fn ask(&mut self, req: serde_json::Value) -> Result<serde_json::Value> {
        use std::io::{BufRead, Write};
        writeln!(self.stdin, "{req}").map_err(|_| anyhow!("GPU-модуль зупинився"))?;
        self.stdin.flush()?;
        let mut line = String::new();
        if self.stdout.read_line(&mut line)? == 0 {
            return Err(anyhow!("GPU-модуль зупинився (можливо, бракує бібліотек CUDA)"));
        }
        let v: serde_json::Value = serde_json::from_str(&line).context("відповідь GPU-модуля")?;
        if v["ok"].as_bool() != Some(true) {
            return Err(anyhow!("GPU-модуль: {}", v["error"].as_str().unwrap_or("помилка")));
        }
        Ok(v)
    }

    fn load(&mut self, model: &std::path::Path) -> Result<LoadInfo> {
        let v = self.ask(serde_json::json!({ "cmd": "load", "model": model.to_string_lossy() }))?;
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
        let v = self.ask(serde_json::json!({
            "cmd": "run",
            "audio": base64::engine::general_purpose::STANDARD.encode(bytes),
            "language": job.language,
            "prompt": job.prompt,
            "fast": job.fast,
        }))?;
        Ok(v["words"]
            .as_array()
            .cloned()
            .unwrap_or_default()
            .iter()
            .map(|w| HeardWord::new(w["text"].as_str().unwrap_or(""), w["start"].as_f64().unwrap_or(0.0) as f32, w["end"].as_f64().unwrap_or(0.0) as f32))
            .filter(|w| !w.norm.is_empty())
            .collect())
    }

    fn stop(&mut self) {
        use std::io::Write;
        let _ = writeln!(self.stdin, "{}", serde_json::json!({ "cmd": "quit" }));
        let _ = self.stdin.flush();
        std::thread::sleep(std::time::Duration::from_millis(100));
        let _ = self.proc.kill();
        let _ = self.proc.wait();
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
    fn delete_model_files_removes_bin_and_part() {
        let dir = std::env::temp_dir().join(format!("voxtake-stt-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let bin = model_path(&dir, "tiny");
        let part = bin.with_extension("part");
        std::fs::write(&bin, b"bin").unwrap();
        std::fs::write(&part, b"part").unwrap();

        delete_model_files(&dir, "tiny").unwrap();
        assert!(!bin.exists());
        assert!(!part.exists());

        // Idempotent when files are already absent, rejects unknown ids
        delete_model_files(&dir, "tiny").unwrap();
        assert!(delete_model_files(&dir, "../evil").is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
