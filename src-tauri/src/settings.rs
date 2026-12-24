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

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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
    /// Keep a live level meter while an open project is idle. Off until requested.
    pub preview_mic: bool,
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
            stt_model: initial_model(&models_dir()).into(),
            input_device: None,
            preview_mic: false,
            projects_dir: match home() {
                Some(h) => h.join("projects"),
                None => dirs::document_dir().unwrap_or_else(|| PathBuf::from(".")).join("VoxTake"),
            },
            rules: Rules::default(),
            hotkeys: Hotkeys::default(),
            karaoke_view: "teleprompter".into(),
            trash_days: 7,
            tick_sound: true,
            style_id: crate::style::DEFAULT_STYLE.into(),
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
    if let Some(h) = std::env::var_os("VOXTAKE_HOME").filter(|v| !v.is_empty()) {
        return std::path::absolute(h).ok();
    }
    let exe = std::env::current_exe().ok()?;
    let root = exe.parent()?;
    root.join("VoxTake.portable").is_file().then(|| root.to_owned())
}

pub fn portable() -> bool {
    home().is_some()
}

fn initial_model(dir: &Path) -> &'static str {
    let installed = |id| crate::stt::model_identity(id).is_some_and(|(len, _)| {
        crate::stt::model_path(dir, id).metadata().is_ok_and(|m| m.is_file() && m.len() == len)
    });
    if !installed("small") && installed("small-q5_1") {
        "small-q5_1"
    } else {
        "small"
    }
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

fn read_settings(path: &Path) -> anyhow::Result<Settings> {
    match std::fs::read_to_string(path) {
        Ok(raw) => Ok(serde_json::from_str(raw.trim_start_matches('\u{feff}'))?),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
        Err(e) => Err(e.into()),
    }
}

pub fn load() -> anyhow::Result<Settings> {
    let mut value = read_settings(&file())?;
    if let Some(root) = home() {
        map_paths(&mut value, |p| root.join(p));
    }
    Ok(value)
}

fn map_paths(value: &mut Settings, convert: impl Fn(&Path) -> PathBuf) {
    value.projects_dir = convert(&value.projects_dir);
    if let Some(track) = &mut value.monitor.music {
        *track = convert(track);
    }
}

fn for_storage(s: &Settings, root: Option<&Path>) -> Settings {
    let mut stored = s.clone();
    if let Some(root) = root {
        map_paths(&mut stored, |p| p.strip_prefix(root).unwrap_or(p).to_owned());
    }
    stored
}

pub fn save(s: &Settings) -> anyhow::Result<()> {
    std::fs::create_dir_all(config_dir())?;
    save_at(&file(), &for_storage(s, home().as_deref()))
}

fn save_at(path: &Path, settings: &Settings) -> anyhow::Result<()> {
    // Keep an unreadable user profile as-is until a new settings change is
    // explicitly saved, then preserve its exact bytes before replacing it.
    if read_settings(path).is_err() {
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S-%9f");
        let backup = path.with_file_name(format!("settings-{stamp}.bak"));
        anyhow::ensure!(!backup.exists(), "Резервна копія налаштувань уже існує");
        write_atomic(&backup, &std::fs::read(path)?)?;
    }
    write_atomic(path, &serde_json::to_vec_pretty(settings)?)
}

pub fn read_draft(dir: &Path) -> anyhow::Result<Option<String>> {
    match std::fs::read_to_string(dir.join("draft.json")) {
        Ok(raw) => Ok(Some(raw)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn store_draft(dir: &Path, value: Option<&str>) -> anyhow::Result<()> {
    let path = dir.join("draft.json");
    if let Some(raw) = value {
        let draft: serde_json::Value = serde_json::from_str(raw)?;
        anyhow::ensure!(draft["text"].is_string(), "У чернетці немає тексту");
        std::fs::create_dir_all(dir)?;
        write_atomic(&path, raw.as_bytes())?;
    } else if let Err(e) = std::fs::remove_file(path)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        return Err(e.into());
    }
    Ok(())
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    use std::io::Write;
    let mut tmp = tempfile::NamedTempFile::new_in(path.parent().unwrap_or_else(|| Path::new(".")))?;
    tmp.write_all(bytes)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_settings_are_preserved_before_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        assert!(read_settings(&file).is_ok());
        let broken = b"{\xFF";
        std::fs::write(&file, broken).unwrap();
        assert!(read_settings(&file).is_err());
        assert_eq!(std::fs::read(&file).unwrap(), broken);
        let value = Settings { trash_days: 0, ..Settings::default() };
        save_at(&file, &value).unwrap();
        save_at(&file, &value).unwrap();
        let backups: Vec<_> = std::fs::read_dir(dir.path()).unwrap().flatten()
            .filter(|f| f.path().extension().is_some_and(|ext| ext == "bak")).collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(std::fs::read(backups[0].path()).unwrap(), broken);
        assert_eq!(read_settings(&file).unwrap().trash_days, 0);
    }

    #[test]
    fn portable_paths_follow_the_folder_but_external_files_stay_put() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("old");
        let moved = tmp.path().join("new");
        let mut s = Settings { projects_dir: root.join("projects"), ..Settings::default() };
        s.monitor.music = Some(tmp.path().join("external.wav"));
        let mut saved = for_storage(&s, Some(&root));
        assert_eq!(saved.projects_dir, Path::new("projects"));
        map_paths(&mut saved, |p| moved.join(p));
        assert_eq!(saved.projects_dir, moved.join("projects"));
        assert_eq!(saved.monitor.music, s.monitor.music);
        assert_eq!(for_storage(&s, None).projects_dir, s.projects_dir);
    }

    #[test]
    fn portable_profile_keeps_draft_and_detects_bundled_model() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().join("config");
        assert_eq!(initial_model(&dir), "small");
        assert!(read_draft(&dir).unwrap().is_none());
        let text = r#"{"text":"Місто \n над Дніпром.","language":"uk"}"#;
        store_draft(&dir, Some(text)).unwrap();
        assert!(store_draft(&dir, Some("{}")).is_err());
        assert_eq!(read_draft(&dir).unwrap().as_deref(), Some(text));
        store_draft(&dir, None).unwrap();
        store_draft(&dir, None).unwrap();
        assert!(read_draft(&dir).unwrap().is_none());
        std::fs::write(dir.join("ggml-small-q5_1.bin"), []).unwrap();
        assert_eq!(initial_model(&dir), "small");
    }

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
