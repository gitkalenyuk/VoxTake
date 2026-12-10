//! Cloud speech recognition with word timestamps.
//! Keys live in the OS credential store (Windows Credential Manager, macOS Keychain).

use crate::align::HeardWord;
use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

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
    ("deepgram", "Deepgram", &["nova-3", "nova-2"], false, "Найшвидший, добре для живої підсвітки"),
    ("groq", "Groq (Whisper)", &["whisper-large-v3-turbo", "whisper-large-v3"], false, "Whisper Large за частки секунди"),
    ("openai", "OpenAI", &["whisper-1"], false, "Whisper від OpenAI, слова з часом"),
    ("elevenlabs", "ElevenLabs Scribe", &["scribe_v1"], false, "Висока точність, 99 мов"),
    ("assemblyai", "AssemblyAI", &["universal", "best", "nano"], false, "Повільніше, краще для підсумкової перевірки"),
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

pub fn get_key(provider: &str) -> Option<String> {
    keyring::Entry::new(SERVICE, provider).ok()?.get_password().ok().filter(|k| !k.is_empty())
}

pub fn set_key(provider: &str, key: &str) -> Result<()> {
    let e = keyring::Entry::new(SERVICE, provider)?;
    if key.is_empty() {
        let _ = e.delete_credential();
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
    Ok(reqwest::blocking::Client::builder().timeout(Duration::from_secs(120)).user_agent("VoxTake/0.1").build()?)
}

fn check(resp: reqwest::blocking::Response) -> Result<Value> {
    let status = resp.status();
    let body = resp.text().unwrap_or_default();
    if !status.is_success() {
        let short: String = body.chars().take(240).collect();
        return Err(anyhow!("{status}: {short}"));
    }
    serde_json::from_str(&body).context("відповідь не JSON")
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
            let mut url = format!("https://api.deepgram.com/v1/listen?model={model}&punctuate=true&smart_format=true");
            match lang {
                Some(l) => url.push_str(&format!("&language={l}")),
                None => url.push_str("&detect_language=true"),
            }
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
            let up = check(c.post("https://api.assemblyai.com/v2/upload").header("Authorization", key).body(wav16(audio)?).send()?)?;
            let url = up["upload_url"].as_str().ok_or_else(|| anyhow!("AssemblyAI: немає upload_url"))?;
            let mut body = serde_json::json!({ "audio_url": url, "speech_model": model, "punctuate": true });
            match lang {
                Some(l) => body["language_code"] = l.into(),
                None => body["language_detection"] = true.into(),
            }
            let job = check(c.post("https://api.assemblyai.com/v2/transcript").header("Authorization", key).json(&body).send()?)?;
            let id = job["id"].as_str().ok_or_else(|| anyhow!("AssemblyAI: немає id"))?.to_string();
            let mut done = Value::Null;
            for _ in 0..240 {
                std::thread::sleep(Duration::from_millis(500));
                let v = check(c.get(format!("https://api.assemblyai.com/v2/transcript/{id}")).header("Authorization", key).send()?)?;
                match v["status"].as_str() {
                    Some("completed") => {
                        done = v;
                        break;
                    }
                    Some("error") => return Err(anyhow!("AssemblyAI: {}", v["error"])),
                    _ => {}
                }
            }
            done["words"]
                .as_array()
                .cloned()
                .unwrap_or_default()
                .iter()
                .map(|w| HeardWord::new(w["text"].as_str().unwrap_or(""), f(&w["start"]) / 1000.0, f(&w["end"]) / 1000.0))
                .collect()
        }
        "azure" => {
            if cfg.region.is_empty() {
                return Err(anyhow!("Azure: вкажи регіон ресурсу"));
            }
            let url = format!("https://{}.api.cognitive.microsoft.com/speechtotext/transcriptions:transcribe?api-version=2024-11-15", cfg.region.trim());
            let locales: Vec<String> = match lang {
                Some(l) => vec![locale(Some(l))],
                None => ["en-US", "uk-UA", "ru-RU", "it-IT"].iter().map(|s| s.to_string()).collect(),
            };
            let def = serde_json::json!({ "locales": locales, "profanityFilterMode": "None", "wordLevelTimestampsEnabled": true });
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
                let v = check(c.post(format!("https://speech.googleapis.com/v1/speech:recognize?key={key}")).json(&body).send()?)?;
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
    let status = resp.status();
    if !status.is_success() {
        let body: String = resp.text().unwrap_or_default().chars().take(240).collect();
        return Err(anyhow!("{status}: {body}"));
    }
    Ok(resp.bytes()?.to_vec())
}

#[cfg(test)]
mod tests {
    /// touches the real credential store: cargo test --lib keyring_roundtrip -- --ignored
    #[test]
    #[ignore]
    fn keyring_roundtrip() {
        super::set_key("voxtake-selftest", "abc123").unwrap();
        assert_eq!(super::get_key("voxtake-selftest").as_deref(), Some("abc123"));
        super::set_key("voxtake-selftest", "").unwrap();
        assert_eq!(super::get_key("voxtake-selftest"), None);
    }

    #[test]
    fn wav_header() {
        let w = super::wav16(&[0.0; 1600]).unwrap();
        assert_eq!(&w[..4], b"RIFF");
        assert_eq!(w.len(), 44 + 3200);
    }
}
