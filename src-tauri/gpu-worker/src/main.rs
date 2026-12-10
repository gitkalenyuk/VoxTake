//! voxtake-gpu: Whisper on the GPU as a child process of VoxTake.
//! Protocol: one JSON request per stdin line, one JSON reply per stdout line.
//!   {"cmd":"load","model":"C:/…/ggml-small.bin"}            -> {"ok":true,"gpu":true,"backend":"CUDA","log":"…"}
//!   {"cmd":"run","audio":"<base64 f32le 16 kHz>","language":"ru","prompt":"","fast":false}
//!                                                            -> {"ok":true,"words":[{"text":"…","start":0.1,"end":0.4}],"ms":123}
//! Errors: {"ok":false,"error":"…"}. Diagnostics go to stderr.

use base64::Engine as _;
use serde::Deserialize;
use serde_json::json;
use std::io::{BufRead, Write};
use std::sync::{Arc, Mutex};
use whisper_rs::WhisperContext;

#[path = "../../src/whisper_run.rs"]
mod whisper_run;

// C enums are i32 with MSVC, u32 elsewhere
#[cfg(windows)]
type LogLevel = i32;
#[cfg(not(windows))]
type LogLevel = u32;

#[derive(Deserialize)]
struct Req {
    cmd: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    audio: String,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    prompt: String,
    #[serde(default)]
    fast: bool,
}

fn backend() -> &'static str {
    if cfg!(feature = "cuda") {
        "CUDA"
    } else if cfg!(feature = "vulkan") {
        "Vulkan"
    } else if cfg!(target_os = "macos") {
        "Metal"
    } else {
        "CPU"
    }
}

fn main() {
    // collect ggml/whisper log lines to report which device was used
    let log: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));
    {
        let log = log.clone();
        unsafe extern "C" fn cb(_level: LogLevel, text: *const std::os::raw::c_char, data: *mut std::os::raw::c_void) {
            if text.is_null() || data.is_null() {
                return;
            }
            let s = unsafe { std::ffi::CStr::from_ptr(text) }.to_string_lossy();
            let log = unsafe { &*(data as *const Mutex<String>) };
            if let Ok(mut l) = log.lock() {
                if l.len() < 64_000 {
                    l.push_str(&s);
                }
            }
            eprint!("{s}");
        }
        let ptr = Arc::into_raw(log) as *mut std::os::raw::c_void;
        unsafe {
            whisper_rs::set_log_callback(Some(cb), ptr);
        }
    }

    if std::env::args().any(|a| a == "--version") {
        println!("{}", json!({ "ok": true, "backend": backend(), "version": env!("CARGO_PKG_VERSION") }));
        return;
    }

    let mut ctx: Option<WhisperContext> = None;
    let mut state = None;
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let Ok(line) = line else { break };
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Req>(&line) {
            Err(e) => json!({ "ok": false, "error": format!("bad request: {e}") }),
            Ok(r) => match r.cmd.as_str() {
                "load" => {
                    log.lock().unwrap().clear();
                    let p = whisper_run::context_params(&r.model, true);
                    match WhisperContext::new_with_params(&r.model, p) {
                        Err(e) => json!({ "ok": false, "error": format!("model: {e:?}") }),
                        Ok(c) => match c.create_state() {
                            Err(e) => json!({ "ok": false, "error": format!("state: {e:?}") }),
                            Ok(s) => {
                                state = Some(s);
                                ctx = Some(c);
                                let l = log.lock().unwrap().clone();
                                let lower = l.to_lowercase();
                                let gpu = lower.contains("cuda0") || lower.contains("vulkan0") || lower.contains("metal") && !lower.contains("no metal")
                                    || lower.contains("using cuda") || lower.contains("using vulkan");
                                json!({ "ok": true, "gpu": gpu, "backend": backend(), "log": l.lines().filter(|x| x.contains("CUDA") || x.contains("Vulkan") || x.contains("Metal") || x.contains("backend")).collect::<Vec<_>>().join("\n") })
                            }
                        },
                    }
                }
                "run" => match state.as_mut() {
                    None => json!({ "ok": false, "error": "model not loaded" }),
                    Some(st) => run(st, &r),
                },
                "quit" => break,
                other => json!({ "ok": false, "error": format!("unknown cmd {other}") }),
            },
        };
        let _ = writeln!(out, "{reply}");
        let _ = out.flush();
    }
    drop(ctx);
}

fn run(st: &mut whisper_rs::WhisperState, r: &Req) -> serde_json::Value {
    let t = std::time::Instant::now();
    let bytes = match base64::engine::general_purpose::STANDARD.decode(&r.audio) {
        Ok(b) => b,
        Err(e) => return json!({ "ok": false, "error": format!("audio: {e}") }),
    };
    let audio: Vec<f32> = bytes.chunks_exact(4).map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
    let threads = std::thread::available_parallelism().map(|n| n.get() as i32).unwrap_or(4).clamp(2, 8);
    match whisper_run::run(st, &audio, r.language.as_deref(), &r.prompt, r.fast, threads) {
        Err(e) => json!({ "ok": false, "error": format!("whisper: {e}") }),
        Ok(words) => {
            let words: Vec<serde_json::Value> = words.iter().map(|w| json!({ "text": w.text, "start": w.start, "end": w.end })).collect();
            json!({ "ok": true, "words": words, "ms": t.elapsed().as_millis() as u64 })
        }
    }
}
