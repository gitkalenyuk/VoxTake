//! User settings (settings.json in the app config folder).

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    pub words: bool,
    pub tempo: bool,
    pub intonation: bool,
    pub fluency: bool,
    /// share of script words that must be heard
    pub min_word_accuracy: f32,
    /// a pause longer than this inside a phrase counts as a stumble
    pub max_inside_pause_sec: f32,
    /// overrides the style's tempo tolerance when set
    pub tempo_tolerance_pct: Option<f32>,
    pub min_score: u32,
    /// extra filler words the user adds
    pub extra_fillers: Vec<String>,
}

impl Default for Rules {
    fn default() -> Self {
        Self {
            words: true,
            tempo: true,
            intonation: true,
            fluency: true,
            min_word_accuracy: 0.85,
            max_inside_pause_sec: 0.7,
            tempo_tolerance_pct: None,
            min_score: 60,
            extra_fillers: vec![],
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Hotkeys {
    pub start_stop: String,
    pub pause: String,
    pub rollback: String,
    pub next: String,
    pub prev: String,
    pub good: String,
}

impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            start_stop: "Ctrl+Alt+R".into(),
            pause: "Ctrl+Alt+P".into(),
            rollback: "Ctrl+Alt+Backspace".into(),
            next: "Ctrl+Alt+ArrowRight".into(),
            prev: "Ctrl+Alt+ArrowLeft".into(),
            good: "Ctrl+Alt+Enter".into(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ExportOpts {
    pub cut_pauses: bool,
    pub debreath: bool,
    pub denoise: bool,
    pub compress: bool,
    pub normalize: bool,
    pub eq: bool,
    pub highpass: bool,
    pub write_srt: bool,
    pub target_lufs_override: Option<f32>,
}

impl Default for ExportOpts {
    fn default() -> Self {
        Self {
            cut_pauses: true,
            debreath: true,
            denoise: true,
            compress: true,
            normalize: true,
            eq: true,
            highpass: true,
            write_srt: true,
            target_lufs_override: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PrompterOpts {
    pub font_scale: f32,
    pub opacity: f32,
    pub mirror: bool,
}

impl Default for PrompterOpts {
    fn default() -> Self {
        Self { font_scale: 1.0, opacity: 0.88, mirror: false }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct MonitorOpts {
    /// "off" | "dry" | "style"
    pub mode: String,
    pub voice_volume: f32,
    pub music: Option<PathBuf>,
    pub music_volume: f32,
}

impl Default for MonitorOpts {
    fn default() -> Self {
        Self { mode: "off".into(), voice_volume: 1.0, music: None, music_volume: 0.25 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TtsOpts {
    /// "system" | "openai" | "elevenlabs"
    pub engine: String,
    pub system_voice: String,
    pub openai_voice: String,
    pub elevenlabs_voice: String,
}

impl Default for TtsOpts {
    fn default() -> Self {
        Self { engine: "system".into(), system_voice: String::new(), openai_voice: "onyx".into(), elevenlabs_voice: "JBFqnCBsd6RMkjVDRZzb".into() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AssistantOpts {
    pub enabled: bool,
    pub minimized: bool,
    pub onboarding_done: bool,
    pub voice: bool,
    /// "" = auto-follow app/project language, or "uk" | "en" | "ru" | "it"
    pub lang: String,
}

impl Default for AssistantOpts {
    fn default() -> Self {
        Self { enabled: true, minimized: false, onboarding_done: false, voice: false, lang: String::new() }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// "auto" or a language code (uk, en, ru, it, …)
    pub language: String,
    pub stt_model: String,
    pub input_device: Option<String>,
    pub projects_dir: PathBuf,
    pub rules: Rules,
    pub hotkeys: Hotkeys,
    /// "teleprompter" | "line" | "full"
    pub karaoke_view: String,
    pub trash_days: u32,
    pub tick_sound: bool,
    pub style_id: String,
    /// "local" or a cloud provider id
    pub stt_engine: String,
    pub cloud: std::collections::HashMap<String, crate::cloud::CloudCfg>,
    /// run Whisper on the GPU when the build has a GPU backend
    pub use_gpu: bool,
    pub export: ExportOpts,
    pub monitor: MonitorOpts,
    pub tts: TtsOpts,
    /// keep the whole session recording in raw/ as a safety copy
    pub keep_raw: bool,
    pub prompter: PrompterOpts,
    pub countdown_sec: u8,
    pub assistant: AssistantOpts,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: "auto".into(),
            stt_model: "small".into(),
            input_device: None,
            projects_dir: match home() {
                Some(h) => h.join("projects"),
                None => dirs::document_dir().unwrap_or_else(|| PathBuf::from(".")).join("VoxTake"),
            },
            rules: Rules::default(),
            hotkeys: Hotkeys::default(),
            karaoke_view: "teleprompter".into(),
            trash_days: 7,
            tick_sound: true,
            style_id: "dammer-true-crime".into(),
            stt_engine: "local".into(),
            cloud: Default::default(),
            use_gpu: true,
            export: ExportOpts::default(),
            monitor: MonitorOpts::default(),
            tts: TtsOpts::default(),
            keep_raw: true,
            prompter: PrompterOpts::default(),
            countdown_sec: 0,
            assistant: AssistantOpts::default(),
        }
    }
}

/// VOXTAKE_HOME moves settings, data and the default projects folder into one place
/// (a second copy of the app for testing, a portable install).
fn home() -> Option<PathBuf> {
    std::env::var_os("VOXTAKE_HOME").filter(|v| !v.is_empty()).map(PathBuf::from)
}

pub fn config_dir() -> PathBuf {
    match home() {
        Some(h) => h.join("config"),
        None => dirs::config_dir().unwrap_or_else(|| PathBuf::from(".")).join("VoxTake"),
    }
}

pub fn data_dir() -> PathBuf {
    match home() {
        Some(h) => h.join("data"),
        None => dirs::data_local_dir().unwrap_or_else(|| PathBuf::from(".")).join("VoxTake"),
    }
}

/// VOXTAKE_MODELS points at models that are already downloaded somewhere else.
pub fn models_dir() -> PathBuf {
    match std::env::var_os("VOXTAKE_MODELS").filter(|v| !v.is_empty()) {
        Some(m) => PathBuf::from(m),
        None => data_dir().join("models"),
    }
}

pub fn styles_dir() -> PathBuf {
    config_dir().join("styles")
}

fn file() -> PathBuf {
    config_dir().join("settings.json")
}

pub fn load() -> Settings {
    std::fs::read_to_string(file())
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

pub fn save(s: &Settings) -> anyhow::Result<()> {
    std::fs::create_dir_all(config_dir())?;
    write_atomic(&file(), &serde_json::to_vec_pretty(s)?)
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let fname = path.file_name().and_then(|x| x.to_str()).unwrap_or("file");
    let tmp = path.with_file_name(format!("{fname}.tmp-{}-{n}", std::process::id()));
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_settings_json_deserializes_with_defaults() {
        let old = r#"{"language":"uk","stt_model":"small","trash_days":14}"#;
        let s: Settings = serde_json::from_str(old).unwrap();
        assert_eq!(s.language, "uk");
        assert_eq!(s.trash_days, 14);
        assert!(s.assistant.enabled);
        assert!(!s.assistant.onboarding_done);
        assert_eq!(s.prompter.font_scale, 1.0);
        assert_eq!(s.prompter.opacity, 0.88);
    }
}
