//! Cloud speech recognition with word timestamps.
//! Keys live in the OS credential store (Windows Credential Manager, macOS Keychain).

use crate::align::HeardWord;
use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Serialize)]
pub struct ProviderInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub models: &'static [&'static str],
    pub needs_region: bool,
    pub note: &'static str,
    pub has_key: bool,
}

pub const PROVIDERS: &[(&str, &str, &[&str], bool, &str)] = &[
    ("deepgram", "Deepgram", &["nova-3", "nova-2"], false, "Nova з часовими позначками слів"),
    ("groq", "Groq (Whisper)", &["whisper-large-v3-turbo", "whisper-large-v3"], false, "Whisper Large і Turbo"),
    ("openai", "OpenAI", &["whisper-1"], false, "Whisper від OpenAI, слова з часом"),
    ("elevenlabs", "ElevenLabs Scribe", &["scribe_v2", "scribe_v1"], false, "Транскрипція без позначок звукових подій"),
    ("assemblyai", "AssemblyAI", &["universal-2", "assemblyai-stt-3-7"], false, "Асинхронна перевірка дубля"),
    ("azure", "Azure Speech", &["fast-transcription"], true, "Потрібен регіон ресурсу, напр. westeurope"),
    ("google", "Google Speech-to-Text", &["latest_long", "default"], false, "API-ключ Google Cloud"),
];

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(default)]
pub struct CloudCfg {
    pub model: String,
    pub region: String,
}

const SERVICE: &str = "VoxTake";

pub fn valid_region(region: &str) -> bool {
    let s = region.trim();
    !s.is_empty() && s.len() <= 63 && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
}

pub fn get_key(provider: &str) -> Option<String> {
    if !is_provider(provider) {
        return None;
    }
    read_credential(provider)
}

fn read_credential(provider: &str) -> Option<String> {
    keyring::Entry::new(SERVICE, provider).ok()?.get_password().ok().filter(|k| !k.is_empty())
}

pub fn set_key(provider: &str, key: &str) -> Result<()> {
    let e = keyring::Entry::new(SERVICE, provider)?;
    if key.is_empty() {
        match e.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => {}
            Err(error) => return Err(error.into()),
        }
    } else {
        e.set_password(key)?;
    }
    Ok(())
}

pub fn list() -> Vec<ProviderInfo> {
    PROVIDERS
        .iter()
        .map(|(id, name, models, region, note)| ProviderInfo { id, name, models, needs_region: *region, note, has_key: get_key(id).is_some() })
        .collect()
}

pub fn is_provider(id: &str) -> bool {
    PROVIDERS.iter().any(|p| p.0 == id)
}

fn wav16(audio: &[f32]) -> Result<Vec<u8>> {
    let mut cur = std::io::Cursor::new(Vec::new());
    {
        let spec = hound::WavSpec { channels: 1, sample_rate: 16_000, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::new(&mut cur, spec)?;
        for s in audio {
            w.write_sample((s.clamp(-1.0, 1.0) * 32767.0) as i16)?;
        }
        w.finalize()?;
    }
    Ok(cur.into_inner())
}

fn locale(lang: Option<&str>) -> String {
    match lang.unwrap_or("en") {
        "uk" => "uk-UA", "en" => "en-US", "ru" => "ru-RU", "it" => "it-IT", "es" => "es-ES", "de" => "de-DE",
        "fr" => "fr-FR", "pl" => "pl-PL", "pt" => "pt-BR", "tr" => "tr-TR", "ja" => "ja-JP", "zh" => "zh-CN",
        "ko" => "ko-KR", "ar" => "ar-SA", "hi" => "hi-IN", other => return other.to_string(),
    }
    .to_string()
}

fn client() -> Result<reqwest::blocking::Client> {
    Ok(reqwest::blocking::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(120))
        .user_agent(concat!("VoxTake/", env!("CARGO_PKG_VERSION")))
        .build()?)
}

/// Error bodies may echo a credential, the transcript or an upload URL.
fn check_status(status: reqwest::StatusCode) -> Result<()> {
    if status.is_success() {
        return Ok(());
    }
    let message = match status.as_u16() {
        401 | 403 => "Перевір API-ключ і права доступу",
        402 => "Перевір стан оплати у провайдера",
        408 | 504 => "Сервіс не встиг обробити запит",
        413 => "Аудіо завелике для цього сервісу",
        429 => "Вичерпано ліміт запитів або кредитів",
        500..=599 => "Сервіс тимчасово недоступний",
        _ => "Запит відхилено. Перевір модель, мову й налаштування сервісу",
    };
    Err(anyhow!("{message} (HTTP {})", status.as_u16()))
}

fn check(resp: reqwest::blocking::Response) -> Result<Value> {
    check_status(resp.status())?;
    serde_json::from_slice(&resp.bytes()?).context("відповідь не JSON")
}

fn assembly_request(url: &str, model: &str, lang: Option<&str>) -> Value {
    // Older projects used the retired singular speech_model parameter.
    let models: &[&str] = match model {
        "assemblyai-stt-3-7" => &["assemblyai-stt-3-7", "universal-2"],
        _ => &["universal-2"],
    };
    let mut body = serde_json::json!({ "audio_url": url, "speech_models": models, "punctuate": true });
    match lang {
        Some(l) => body["language_code"] = l.into(),
        None => body["language_detection"] = true.into(),
    }
    body
}

fn remaining(deadline: Instant) -> Result<Duration> {
    deadline.checked_duration_since(Instant::now())
        .filter(|t| !t.is_zero())
        .context("AssemblyAI не встигла обробити запис за 120 с")
}

fn f(v: &Value) -> f32 {
    v.as_f64().unwrap_or(0.0) as f32
}

/// Recognise 16 kHz mono audio; word times in seconds.
pub fn transcribe(provider: &str, cfg: &CloudCfg, key: &str, audio: &[f32], lang: Option<&str>) -> Result<Vec<HeardWord>> {
    let model = if cfg.model.is_empty() {
        PROVIDERS.iter().find(|p| p.0 == provider).map(|p| p.2[0]).unwrap_or("")
    } else {
        cfg.model.as_str()
    };
    let c = client()?;
    let words = match provider {
        "deepgram" => {
            let mut url = reqwest::Url::parse("https://api.deepgram.com/v1/listen?punctuate=true&smart_format=true")?;
            url.query_pairs_mut().append_pair("model", model).append_pair(
                if lang.is_some() { "language" } else { "detect_language" }, lang.unwrap_or("true")
            );
            let v = check(c.post(url).header("Authorization", format!("Token {key}")).header("Content-Type", "audio/wav").body(wav16(audio)?).send()?)?;
            v["results"]["channels"][0]["alternatives"][0]["words"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|w| HeardWord::new(w["punctuated_word"].as_str().or(w["word"].as_str()).unwrap_or(""), f(&w["start"]), f(&w["end"])))
                .collect()
        }
        "openai" | "groq" => {
            let url = if provider == "openai" {
                "https://api.openai.com/v1/audio/transcriptions"
            } else {
                "https://api.groq.com/openai/v1/audio/transcriptions"
            };
            let part = reqwest::blocking::multipart::Part::bytes(wav16(audio)?).file_name("take.wav").mime_str("audio/wav")?;
            let mut form = reqwest::blocking::multipart::Form::new()
                .part("file", part)
                .text("model", model.to_string())
                .text("response_format", "verbose_json")
                .text("timestamp_granularities[]", "word")
                .text("temperature", "0");
            if let Some(l) = lang {
                form = form.text("language", l.to_string());
            }
            let v = check(c.post(url).bearer_auth(key).multipart(form).send()?)?;
            v["words"].as_array().cloned().unwrap_or_default().iter().map(|w| HeardWord::new(w["word"].as_str().unwrap_or(""), f(&w["start"]), f(&w["end"]))).collect()
        }
        "elevenlabs" => {
            let part = reqwest::blocking::multipart::Part::bytes(wav16(audio)?).file_name("take.wav").mime_str("audio/wav")?;
            let mut form = reqwest::blocking::multipart::Form::new().part("file", part).text("model_id", model.to_string()).text("tag_audio_events", "false");
            if let Some(l) = lang {
                form = form.text("language_code", l.to_string());
            }
            let v = check(c.post("https://api.elevenlabs.io/v1/speech-to-text").header("xi-api-key", key).multipart(form).send()?)?;
            v["words"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .filter(|w| w["type"].as_str().unwrap_or("word") == "word")
                .map(|w| HeardWord::new(w["text"].as_str().unwrap_or(""), f(&w["start"]), f(&w["end"])))
                .collect()
        }
        "assemblyai" => {
            let deadline = Instant::now() + Duration::from_secs(120);
            let up = check(c.post("https://api.assemblyai.com/v2/upload").header("Authorization", key)
                .header("Content-Type", "application/octet-stream").body(wav16(audio)?).timeout(remaining(deadline)?).send()?)?;
            let url = up["upload_url"].as_str().ok_or_else(|| anyhow!("AssemblyAI: немає upload_url"))?;
            let body = assembly_request(url, model, lang);
            let job = check(c.post("https://api.assemblyai.com/v2/transcript").header("Authorization", key)
                .json(&body).timeout(remaining(deadline)?).send()?)?;
            let id = job["id"].as_str().filter(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-'))
                .context("AssemblyAI не повернула коректний номер запиту")?;
            let done = loop {
                std::thread::sleep(remaining(deadline)?.min(Duration::from_millis(500)));
                let v = check(c.get(format!("https://api.assemblyai.com/v2/transcript/{id}")).header("Authorization", key)
                    .timeout(remaining(deadline)?).send()?)?;
                match v["status"].as_str() {
                    Some("completed") => break v,
                    Some("queued" | "processing") => {}
                    Some("error") => return Err(anyhow!("AssemblyAI не вдалося розпізнати запис")),
                    _ => return Err(anyhow!("AssemblyAI повернула невідомий стан запиту")),
                }
            };
            done["words"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|w| HeardWord::new(w["text"].as_str().unwrap_or(""), f(&w["start"]) / 1000.0, f(&w["end"]) / 1000.0))
                .collect()
        }
        "azure" => {
            if !valid_region(&cfg.region) {
                return Err(anyhow!("Azure: вкажи код регіону ресурсу, наприклад westeurope"));
            }
            let url = format!("https://{}.api.cognitive.microsoft.com/speechtotext/transcriptions:transcribe?api-version=2025-10-15", cfg.region.trim());
            let locales: Vec<String> = match lang {
                Some(l) => vec![locale(Some(l))],
                None => ["en-US", "uk-UA", "ru-RU", "it-IT"].iter().map(|s| s.to_string()).collect(),
            };
            let def = serde_json::json!({ "locales": locales, "profanityFilterMode": "None" });
            let form = reqwest::blocking::multipart::Form::new()
                .part("audio", reqwest::blocking::multipart::Part::bytes(wav16(audio)?).file_name("take.wav").mime_str("audio/wav")?)
                .text("definition", def.to_string());
            let v = check(c.post(url).header("Ocp-Apim-Subscription-Key", key).multipart(form).send()?)?;
            let mut out = Vec::new();
            for ph in v["phrases"].as_array().cloned().unwrap_or_default() {
                for w in ph["words"].as_array().cloned().unwrap_or_default() {
                    let s = f(&w["offsetMilliseconds"]) / 1000.0;
                    out.push(HeardWord::new(w["text"].as_str().unwrap_or(""), s, s + f(&w["durationMilliseconds"]) / 1000.0));
                }
            }
            out
        }
        "google" => {
            use base64::Engine as _;
            // sync recognition takes up to 60 s: send long audio in pieces
            let mut out = Vec::new();
            for (i, chunk) in audio.chunks(16_000 * 55).enumerate() {
                let off = i as f32 * 55.0;
                let mut config = serde_json::json!({
                    "encoding": "LINEAR16", "sampleRateHertz": 16000, "languageCode": locale(lang),
                    "enableWordTimeOffsets": true, "enableAutomaticPunctuation": true, "model": model,
                });
                if lang.is_none() {
                    config["alternativeLanguageCodes"] = serde_json::json!(["uk-UA", "ru-RU", "it-IT"]);
                }
                let pcm: Vec<u8> = chunk.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()).collect();
                let body = serde_json::json!({ "config": config, "audio": { "content": base64::engine::general_purpose::STANDARD.encode(pcm) } });
                let v = check(c.post("https://speech.googleapis.com/v1/speech:recognize").header("x-goog-api-key", key).json(&body).send()?)?;
                let secs = |s: &Value| s.as_str().unwrap_or("0s").trim_end_matches('s').parse::<f32>().unwrap_or(0.0);
                for r in v["results"].as_array().cloned().unwrap_or_default() {
                    for w in r["alternatives"][0]["words"].as_array().cloned().unwrap_or_default() {
                        out.push(HeardWord::new(w["word"].as_str().unwrap_or(""), off + secs(&w["startTime"]), off + secs(&w["endTime"])));
                    }
                }
            }
            out
        }
        other => return Err(anyhow!("невідомий провайдер {other}")),
    };
    Ok(words.into_iter().filter(|w: &HeardWord| !w.norm.is_empty()).collect())
}

/// A spoken sample of `text` in the manner of the style, as MP3 bytes.
pub fn tts(engine: &str, key: &str, voice: &str, text: &str, manner: &str, speed: f32) -> Result<Vec<u8>> {
    let c = client()?;
    let resp = match engine {
        "openai" => c
            .post("https://api.openai.com/v1/audio/speech")
            .bearer_auth(key)
            .json(&serde_json::json!({ "model": "gpt-4o-mini-tts", "voice": voice, "input": text, "instructions": manner, "response_format": "mp3" }))
            .send()?,
        "elevenlabs" => c
            .post(format!("https://api.elevenlabs.io/v1/text-to-speech/{voice}?output_format=mp3_44100_128"))
            .header("xi-api-key", key)
            .json(&serde_json::json!({
                "text": text,
                "model_id": "eleven_multilingual_v2",
                "voice_settings": { "stability": 0.45, "similarity_boost": 0.75, "speed": speed.clamp(0.7, 1.2) },
            }))
            .send()?,
        other => return Err(anyhow!("невідомий синтезатор {other}")),
    };
    check_status(resp.status())?;
    Ok(resp.bytes()?.to_vec())
}

#[cfg(test)]
mod tests {
    #[test]
    fn assembly_uses_supported_models_and_language_options() {
        for id in ["", "best", "nano", "universal", "universal-2"] {
            let body = super::assembly_request("sample", id, Some("uk"));
            assert_eq!(body["speech_models"], serde_json::json!(["universal-2"]));
            assert_eq!(body["language_code"], "uk");
            assert!(body.get("speech_model").is_none() && body.get("language_detection").is_none());
        }
        let body = super::assembly_request("sample", "assemblyai-stt-3-7", None);
        assert_eq!(body["speech_models"], serde_json::json!(["assemblyai-stt-3-7", "universal-2"]));
        assert_eq!(body["language_detection"], true);
        assert!(body.get("language_code").is_none());
    }

    #[test]
    fn timeouts_and_http_failures_are_not_empty_transcripts() {
        use super::{Duration, Instant, check_status, remaining};
        assert!(remaining(Instant::now()).is_err());
        assert!(remaining(Instant::now() + Duration::from_secs(10)).is_ok());
        assert!(check_status(reqwest::StatusCode::OK).is_ok());
        for code in [301, 400, 401, 403, 413, 429, 504] {
            let error = check_status(reqwest::StatusCode::from_u16(code).unwrap()).unwrap_err();
            assert!(error.to_string().contains(&format!("HTTP {code}")));
        }
    }

    #[test]
    fn region_accepts_only_resource_codes() {
        assert!(super::valid_region("westeurope"));
        assert!(super::valid_region("eastus2"));
        for bad in ["", " ", "north europe", "region.example", "region/", "region?"] {
            assert!(!super::valid_region(bad));
        }
    }
    /// touches the real credential store: cargo test --lib keyring_roundtrip -- --ignored
    #[test]
    #[ignore]
    fn keyring_roundtrip() {
        let id = format!("selftest-{}-{}", std::process::id(), chrono::Utc::now().timestamp_micros());
        assert!(super::read_credential(&id).is_none());
        super::set_key(&id, "voxtake-test").unwrap();
        let result = super::read_credential(&id);
        super::set_key(&id, "").unwrap();
        assert_eq!(result.as_deref(), Some("voxtake-test"));
        assert_eq!(super::read_credential(&id), None);
    }

    #[test]
    fn wav_header() {
        let w = super::wav16(&[0.0; 1600]).unwrap();
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(w.len(), 44 + 3200);
    }
}
