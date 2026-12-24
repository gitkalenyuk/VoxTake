//! Pipeline check on a real reading: recognise, align, measure, score.
//! Run: VOXTAKE_MODEL=... VOXTAKE_REF=ref16k.wav VOXTAKE_TEXT=script.txt cargo test --lib e2e -- --ignored --nocapture

use crate::{align, project, stt, style, take, text};

/// Original reference fixtures are Russian. Other recordings set VOXTAKE_LANGUAGE.
fn test_language() -> String {
    std::env::var("VOXTAKE_LANGUAGE").unwrap_or_else(|_| "ru".into())
}

fn qa_worker() -> Option<stt::Worker> {
    std::env::var_os("VOXTAKE_QA_WORKER").map(|exe| stt::Worker {
        exe: exe.into(),
        lib_dir: std::env::var_os("VOXTAKE_QA_GPU_LIBS").map(Into::into),
    })
}

/// Run twice on a freshly unpacked, disposable build via verify-windows.ps1.
/// Place the test harness beside the marker so this exercises current_exe,
/// without running the GUI or overriding the normal portable path detection.
#[test]
#[ignore = "requires an isolated portable build and recorded Ukrainian speech"]
fn portable_profile() {
    use crate::{export, recordings, settings, stylegen};
    use std::path::PathBuf;
    let exe = std::env::current_exe().unwrap();
    let root = exe.parent().unwrap();
    let fixtures = PathBuf::from(std::env::var_os("VOXTAKE_QA_DIR").expect("VOXTAKE_QA_DIR"));
    assert!(root.join("VoxTake.portable").is_file() && root.join("voxtake-qa-only").is_file());
    assert!(root.join("VoxTake.exe").is_file());
    assert!(std::env::var_os("VOXTAKE_HOME").is_none());
    assert!(settings::portable());
    assert_eq!(settings::config_dir(), root.join("config"));
    assert_eq!(settings::models_dir(), root.join("data/models"));
    let mut cfg = settings::load().unwrap();
    assert_eq!(cfg.stt_model, "small-q5_1");
    assert_eq!(cfg.projects_dir, root.join("projects"));
    let model = stt::model_path(&settings::models_dir(), &cfg.stt_model);
    assert!(model.starts_with(root));
    let stt = stt::Stt::spawn();
    let device = stt.load(model, false, None).unwrap();
    assert_eq!(device.device, "CPU");
    let dir = settings::styles_dir();
    let draft = r#"{"name":"Чернетка","text":"Сонце над містом."}"#;
    if std::env::var_os("VOXTAKE_QA_MOVED").is_some() {
        let projects = project::list(&cfg.projects_dir);
        assert_eq!(projects.len(), 1);
        let p = project::Project::open(&projects[0].dir).unwrap();
        assert_eq!(p.name, "Українська зачитка");
        assert!(p.dir.starts_with(root));
        assert_eq!(cfg.style_id, p.style_id);
        assert_eq!(settings::read_draft(&settings::config_dir()).unwrap().as_deref(), Some(draft));
        let (style, fallback) = style::resolve_or_fallback(&dir, &p.style_id);
        assert!(style.has_reference && !fallback);
        let sample = style::sample(&dir, &p.style_id, 3.0, 0).unwrap();
        assert!(sample.starts_with(b"RIFF") && sample.len() > 44_100);
        let t = p.best_take(0).expect("a recovered take must survive relocation");
        let raw = t.recovered.as_ref().unwrap();
        let (source, rate) = raw.read(&p.dir).unwrap();
        let (rendered, output_rate) = export::render_take(&p, t).unwrap();
        assert_eq!(rate, output_rate);
        assert_eq!(t.edit.unwrap().start, 0.02);
        assert!(rendered.len() < source.len() && rendered.len() > source.len() * 9 / 10);
        assert_eq!(p.final_file.as_deref(), Some("final.wav"));
        assert_eq!(p.final_srt, Some(true));
        let wav = p.dir.join("final.wav");
        let srt = p.dir.join("final.srt");
        let before = (std::fs::read(&wav).unwrap(), std::fs::read(&srt).unwrap());
        let repeated = export::export(&p, &style, &cfg.export).unwrap();
        assert!(repeated.missing.is_empty() && repeated.seconds > 1.);
        assert!(before.0 == std::fs::read(wav).unwrap(), "WAV changed after moving");
        assert!(before.1 == std::fs::read(srt).unwrap(), "SRT changed after moving");
        println!("Relocated marker, draft, model, project, style, reference, backup, edit and export verified.");
        return;
    }

    assert!(!settings::config_dir().exists() && !cfg.projects_dir.exists());
    let (x, sr) = crate::decode::decode(&fixtures.join("uk-1.wav")).unwrap();
    let audio = crate::dsp::resample(&x, sr, 16_000);
    let (reply, result) = crossbeam_channel::bounded(1);
    stt.submit(stt::Job { audio, language: Some("uk".into()), prompt: String::new(), fast: false, reply });
    let words = result.recv_timeout(std::time::Duration::from_secs(90)).unwrap().unwrap();
    assert!(words.len() >= 8);
    let st = stylegen::build(&x, sr, &words, "Тестова подача", "uk", "FLEURS");
    style::validate(&st).unwrap();
    let bounds = stylegen::bounds(&x, sr, &words);
    style::save_reference(&dir, &st.id, &x, sr, &bounds).unwrap();
    style::save(&dir, &st).unwrap();
    let script = std::fs::read_to_string(fixtures.join("uk-1.txt")).unwrap();
    let phrases = text::phrases_from_texts(std::slice::from_ref(&script), st.tempo.syllables_per_sec);
    let mut p = project::Project::create(&cfg.projects_dir, "Українська зачитка", script, st.id.clone(), "uk".into(), phrases).unwrap();
    let file = "session-20261224-071200-123456789.wav".to_owned();
    std::fs::write(p.dir.join("raw").join(&file), project::wav_bytes(&x, sr).unwrap()).unwrap();
    let part = recordings::Segment { file, start: 0.02, end: x.len() as f64 / f64::from(sr) - 0.02 };
    let (clip, rate) = part.read(&p.dir).unwrap();
    let expected = p.phrases[0].text.clone();
    recordings::add_take(&mut p, 0, &expected, part, &clip, rate).unwrap();
    let id = p.best_take(0).unwrap().id.clone();
    let edit = project::ClipEdit { start: 0.02, end: clip.len() as f32 / rate as f32 - 0.02, cut_repeats: false };
    p.edit_take(&id, Some(edit)).unwrap();
    cfg.export.write_srt = true;
    let written = export::export(&p, &st, &cfg.export).unwrap();
    assert!(written.missing.is_empty() && written.srt_path.is_some());
    p.final_file = Some("final.wav".into());
    p.final_srt = Some(true);
    p.save().unwrap();
    cfg.style_id = st.id;
    settings::save(&cfg).unwrap();
    settings::store_draft(&settings::config_dir(), Some(draft)).unwrap();
    println!("Created profile with an extracted style, {} words and {} clips.", words.len(), bounds.len());
}

/// Each uk-N.wav is paired with an independent UTF-8 script, uk-N.txt.
#[tokio::test]
#[ignore = "requires three Ukrainian speech fixtures"]
async fn ukrainian_readings() {
    let dir = std::path::PathBuf::from(std::env::var_os("VOXTAKE_QA_DIR").expect("VOXTAKE_QA_DIR"));
    let id = std::env::var("VOXTAKE_QA_MODEL").unwrap_or_else(|_| "base-q5_1".into());
    let model = stt::model_path(&dir, &id);
    if !model.exists() && std::env::var("VOXTAKE_DOWNLOAD").as_deref() == Ok("1") {
        stt::download_model(&dir, &id, |_, _| {}).await.unwrap();
    }
    let worker = qa_worker();
    let recognizer = stt::Stt::spawn();
    let gpu = worker.is_some();
    let info = recognizer.load(model, gpu, worker).unwrap();
    assert_eq!(info.gpu, gpu, "{}", info.log);
    let mut matched = 0;
    let mut total = 0;
    for i in 1..=3 {
        let script = std::fs::read_to_string(dir.join(format!("uk-{i}.txt"))).unwrap();
        let (x, sr) = project::read_wav(&dir.join(format!("uk-{i}.wav"))).unwrap();
        let audio = crate::dsp::resample(&x, sr, 16_000);
        let (reply, result) = crossbeam_channel::bounded(1);
        recognizer.submit(stt::Job { audio, language: Some("uk".into()), prompt: String::new(), fast: false, reply });
        let heard = result.recv_timeout(std::time::Duration::from_secs(90)).unwrap().unwrap();
        assert!(!heard.is_empty());
        let phrase = text::phrase_from_text(&script, 0, 5.5);
        let result = align::align(&phrase.words, &heard, 5.5);
        matched += result.hard_matched;
        total += result.hard_total;
        println!("{} {id} uk-{i}: {}/{} words, {:.3} alignment", info.device, result.hard_matched, result.hard_total, result.accuracy());
    }
    println!("Overall alignment: {matched}/{total}");
    assert!(total >= 15 && matched * 10 >= total * 6);
}

/// Same FLEURS utterances, with the two sets of take edges observed on a
/// fast partial pass and on a delayed one. Reproduce both without wall-clock races.
#[test]
#[ignore = "requires three Ukrainian FLEURS fixtures and Whisper Small Q5"]
fn ukrainian_take_edges() {
    let dir = std::path::PathBuf::from(std::env::var_os("VOXTAKE_QA_DIR").unwrap());
    let recognizer = stt::Stt::spawn();
    let worker = qa_worker();
    let info = recognizer.load(stt::model_path(&dir, "small-q5_1"), worker.is_some(), worker).unwrap();
    let st = style::builtin().into_iter().find(|s| s.id == style::DEFAULT_STYLE).unwrap();
    let mut audio = vec![];
    let mut lines = vec![];
    for i in 1..=3 {
        let (x, sr) = crate::decode::decode(&dir.join(format!("uk-{i}.wav"))).unwrap();
        audio.extend(crate::dsp::resample(&x, sr, 16_000));
        let script = std::fs::read_to_string(dir.join(format!("uk-{i}.txt"))).unwrap();
        lines.push(text::phrase_from_text(&script, i - 1, 5.5));
    }
    let cases = [
        (0, 0, 700, 0, 6.36), (0, 0, 651, 0, 6.36),
        (1, 490, 1302, 0, 12.87), (1, 651, 1302, 0, 12.87),
        // A variable partial-pass delay brought the previous sentence
        // into the first 2.1 s. Exercise the local retry window directly.
        (2, 1123, 2350, 210, 22.81),
    ];
    for (line, start, end, overlap, expected_end) in cases {
        let x = &audio[start * 160..end * 160];
        let skip = if overlap == 0 { 0 } else { crate::session::after_overlap(x, overlap * 160).unwrap() };
        let (reply, result) = crossbeam_channel::bounded(1);
        recognizer.submit(stt::Job { audio: x[skip..].to_vec(), language: Some("uk".into()), prompt: String::new(), fast: false, reply });
        let mut words = result.recv_timeout(std::time::Duration::from_secs(60)).unwrap().unwrap();
        crate::session::restore_word_times(&mut words, skip);
        let mut al = align::align(&lines[line].words, &words, st.tempo.syllables_per_sec);
        let (metrics, verdict) = take::analyze(x, &words, &mut al, &lines[line], &st, &Default::default());
        let measured = start as f32 * 0.01 + metrics.speech_end;
        println!("{} [{start}..{end}] last token {:.3} s, voice ends {measured:.3} s, expected {expected_end:.3} s",
            info.device, words.last().unwrap().end + start as f32 * 0.01);
        assert!(verdict.good, "{:?}", verdict.reasons);
        if line == 2 {
            assert!(al.hard_matched >= 16);
            assert!((start as f32 * 0.01 + metrics.speech_start - 15.12).abs() < 0.15);
        }
        assert!((measured - expected_end).abs() < 0.10, "voice edge drifted: {measured}");
    }
}

/// Vary the overlap and trailing room noise independently of machine speed.
#[test]
#[ignore = "requires speech.wav, script.txt and the selected local model"]
fn english_take_edges() {
    let dir = std::path::PathBuf::from(std::env::var_os("VOXTAKE_QA_DIR").unwrap());
    let s = stt::Stt::spawn();
    let model = std::env::var_os("VOXTAKE_MODEL").unwrap();
    let worker = qa_worker();
    let info = s.load(model.into(), worker.is_some(), worker).unwrap();
    let st = style::builtin().into_iter().find(|s| s.id == style::DEFAULT_STYLE).unwrap();
    let (mut audio, sr) = crate::decode::decode(&dir.join("speech.wav")).unwrap();
    assert_eq!(sr, 16_000);
    audio.resize(audio.len() + 2 * sr as usize, 0.);
    let script = std::fs::read_to_string(dir.join("script.txt")).unwrap();
    let lines = text::split(&script, st.tempo.syllables_per_sec, st.phrasing.phrase_len_sec_min, st.phrasing.phrase_len_sec_max);
    let cases = [
        (0, 0, 280, 0.30, 2.13),
        (1, 70, 763, 3.25, 7.55), (1, 70, 793, 3.25, 7.55), (1, 70, 833, 3.25, 7.55),
        (2, 553, 1105, 8.19, 10.45), (2, 553, 1138, 8.19, 10.45),
        (2, 583, 1062, 8.19, 10.45), (2, 623, 1104, 8.19, 10.45),
    ];
    let mut failures = vec![];
    for (line, start, end, a, b) in cases {
        let x = &audio[start * 160..end * 160];
        let (reply, result) = crossbeam_channel::bounded(1);
        s.submit(stt::Job { audio: x.to_vec(), language: Some("en".into()), prompt: String::new(), fast: false, reply });
        let words = result.recv_timeout(std::time::Duration::from_secs(60)).unwrap().unwrap();
        let mut al = align::align(&lines[line].words, &words, st.tempo.syllables_per_sec);
        let (metrics, _) = take::analyze(x, &words, &mut al, &lines[line], &st, &Default::default());
        let t = start as f32 * 0.01;
        let left = t + metrics.speech_start;
        let right = t + metrics.speech_end;
        let last = al.matched.iter().flatten().max().map(|&i| t + words[i].end).unwrap_or_default();
        println!("{} [{start}..{end}] token {last:.3} s, voice {left:.3}..{right:.3} s, expected {a:.2}..{b:.2} s", info.device);
        if (left - a).abs() >= 0.12 || (right - b).abs() >= 0.15 {
            println!("heard: {} / matched {:?}", words.iter().map(|w| format!("{}({:.2}..{:.2})", w.text, t+w.start, t+w.end)).collect::<Vec<_>>().join(" "), al.matched);
            failures.push((start, end));
        }
    }
    assert!(failures.is_empty(), "edge drift in {failures:?}");
}

fn copy_takes(original: &project::Project, work: &tempfile::TempDir) -> project::Project {
    let mut copy = original.clone();
    copy.dir = work.path().to_owned();
    std::fs::create_dir(copy.dir.join("takes")).unwrap();
    for t in original.takes.iter().filter(|t| t.good) {
        std::fs::copy(original.take_path(t), copy.take_path(t)).unwrap();
    }
    copy
}

/// Check the actual attacks and endings against the original, independently
/// of how a language model chooses to spell them after mastering.
#[test]
#[ignore = "requires the original speech fixtures and VOXTAKE_QA_PROJECT"]
fn saved_speech_edges() {
    let path = std::path::PathBuf::from(std::env::var_os("VOXTAKE_QA_PROJECT").unwrap());
    let fixtures = std::path::PathBuf::from(std::env::var_os("VOXTAKE_QA_DIR").unwrap());
    let original = project::Project::read(&path).unwrap();
    let st = style::builtin().into_iter().find(|s| s.id == original.style_id).unwrap();
    let work = tempfile::tempdir().unwrap();
    let copy = copy_takes(&original, &work);
    crate::export::export(&copy, &st, &Default::default()).unwrap();
    let ukrainian = std::env::var("VOXTAKE_QA_SERIES").as_deref() == Ok("uk");
    let (mut x, sr) = if ukrainian {
        let mut audio = vec![];
        for i in 1..=3 {
            let (samples, rate) = crate::decode::decode(&fixtures.join(format!("uk-{i}.wav"))).unwrap();
            audio.extend(crate::dsp::resample(&samples, rate, 16_000));
        }
        (audio, 16_000)
    } else {
        project::read_wav(&fixtures.join("speech.wav")).unwrap()
    };
    let (y, rate) = project::read_wav(&copy.dir.join("final.wav")).unwrap();
    assert_eq!((sr, rate), (16_000, 16_000));
    // Apply the export's 80 Hz filter to the independent source as well:
    // its phase shift otherwise dominates the comparison on low voices.
    // No trims, local time warps, noise removal or gain matching on x.
    crate::dsp::highpass(&mut x, sr, 80.);
    let mut after = 0;
    let regions: &[(usize, usize)] = if ukrainian {
        &[(680,880), (2700,2920), (6130,6360), (8220,8470), (9780,10010), (12620,12850),
          (15180,15460), (17220,17440), (18550,18820), (19130,19410), (22550,22760)]
    } else {
        &[(330,510), (1750,2000), (2015,2128), (3320,3570), (4050,4240), (7240,7440), (8220,8480), (10010,10180)]
    };
    for &(a, b) in regions {
        let part = &x[a * 16..b * 16];
        let mut best = 0.;
        let mut pos = 0;
        // The sampling stride keeps the comparison inexpensive. Sweep all
        // possible offsets, since trims and pause lengths differ by device.
        let norm: f32 = part.iter().step_by(12).map(|v| v * v).sum();
        for i in after..=y.len().saturating_sub(part.len()) {
            let (mut dot, mut power) = (0., 0.);
            for j in (0..part.len()).step_by(12) {
                dot += part[j] * y[i+j];
                power += y[i+j] * y[i+j];
            }
            let similarity = dot / (norm * power).sqrt();
            if similarity > best { best = similarity; pos = i; }
        }
        println!("{a} ms -> {} ms, similarity {best:.3}", pos / 16);
        assert!(best > 0.90, "missing speech at {a}..{b} ms");
        after = pos + part.len() / 2;
    }
}

/// Verify that changing the export implementation left a known reference
/// WAV and SRT byte-identical. All writes stay in a temporary project.
#[test]
#[ignore = "requires a previously exported e2e session, VOXTAKE_QA_PROJECT"]
fn export_saved_session() {
    let path = std::path::PathBuf::from(std::env::var_os("VOXTAKE_QA_PROJECT").unwrap());
    let original = project::Project::read(&path).unwrap();
    let st = style::builtin().into_iter().find(|s| s.id == original.style_id).unwrap();
    let work = tempfile::tempdir().unwrap();
    let mut copy = copy_takes(&original, &work);
    let options = crate::settings::ExportOpts::default();
    let stats = crate::export::export(&copy, &st, &options).unwrap();
    for file in ["final.wav", "final.srt"] {
        let produced = std::fs::read(copy.dir.join(file)).unwrap();
        let known = std::fs::read(path.join(file)).unwrap();
        assert!(produced == known, "different output for {file}");
        println!("{file}: {} bytes identical", known.len());
    }
    let count = std::env::var("VOXTAKE_QA_REPEAT").ok().and_then(|n| n.parse::<usize>().ok()).unwrap_or(1);
    if count <= 1 { return; }
    assert!(count <= 100 && stats.seconds * count as f32 <= 1800.);
    for repeat in 1..count {
        let offset = copy.phrases.len();
        for ph in &original.phrases {
            copy.phrases.push(text::Phrase { idx: ph.idx + offset, ..ph.clone() });
        }
        for t in original.takes.iter().filter(|t| t.eligible()) {
            let mut clone = t.clone();
            clone.phrase += offset;
            clone.file = format!("copy-{repeat}-{}", t.file);
            clone.id = format!("copy-{repeat}-{}", t.id);
            std::fs::copy(copy.take_path(t), copy.take_path(&clone)).unwrap();
            copy.takes.push(clone);
        }
    }
    copy.text = original.text.repeat(count);
    copy.save().unwrap();
    let copy = project::Project::open(work.path()).unwrap();
    let clock = std::time::Instant::now();
    let mut last = 0;
    let res = crate::export::export_with_progress(&copy, &st, &options, |percent, _| {
        assert!(percent >= last);
        last = percent;
        Ok(())
    }).unwrap();
    assert_eq!(last, crate::export::PUBLISH);
    assert!(res.missing.is_empty() && res.seconds >= stats.seconds * count as f32);
    let srt = std::fs::read_to_string(copy.dir.join("final.srt")).unwrap();
    assert_eq!(srt.matches(" --> ").count(), copy.phrases.len());
    println!("{} phrases, {:.2} s exported in {:.2} s, peak {:.2} dBFS, {:.2} LUFS",
        copy.phrases.len(), res.seconds, clock.elapsed().as_secs_f32(), res.peak_db, res.lufs.unwrap());
}

/// Place the upstream whisper.cpp samples/jfk.wav in VOXTAKE_QA_DIR/speech.wav.
/// Downloads the pinned, multilingual Base Q5 model only if explicitly enabled.
#[tokio::test]
#[ignore = "requires a local speech fixture and a model"]
async fn local_whisper_smoke() {
    let dir = std::path::PathBuf::from(std::env::var_os("VOXTAKE_QA_DIR").expect("VOXTAKE_QA_DIR"));
    let (audio, rate) = project::read_wav(&dir.join("speech.wav")).unwrap();
    assert_eq!(rate, 16_000);
    let id = "base-q5_1";
    let model = stt::model_path(&dir, id);
    if !model.exists() && std::env::var("VOXTAKE_DOWNLOAD").as_deref() == Ok("1") {
        let mut last = 0;
        stt::download_model(&dir, id, |n, total| {
            assert!(n >= last && n <= total);
            last = n;
        }).await.unwrap();
        assert_eq!(last, stt::model_identity(id).unwrap().0);
    }
    let recognizer = stt::Stt::spawn();
    let worker = qa_worker();
    let gpu = worker.is_some();
    let info = recognizer.load(model, gpu, worker).unwrap();
    assert_eq!(info.gpu, gpu, "{}", info.log);
    let (reply, result) = crossbeam_channel::bounded(1);
    recognizer.submit(stt::Job { audio, language: Some("en".into()), prompt: String::new(), fast: false, reply });
    let words = result.recv_timeout(std::time::Duration::from_secs(90)).unwrap().unwrap();
    println!("{} words via {}", words.len(), info.device);
    assert!(words.len() >= 16);
    assert!(words.iter().any(|w| w.norm == "country"));
    assert!(words.iter().all(|w| w.start >= 0.0 && w.end >= w.start));
    assert!(words.last().unwrap().end > 7.0);
}

#[test]
#[ignore]
fn reference_reading_scores_well() {
    let model = std::env::var("VOXTAKE_MODEL").expect("VOXTAKE_MODEL");
    let wav = std::env::var("VOXTAKE_REF").expect("VOXTAKE_REF");
    let script = std::fs::read_to_string(std::env::var("VOXTAKE_TEXT").expect("VOXTAKE_TEXT")).unwrap();
    let st = style::load_all(std::path::Path::new("nonexistent")).into_iter().next().unwrap();
    let rules = crate::settings::Rules::default();

    let (x, sr) = project::read_wav(std::path::Path::new(&wav)).unwrap();
    assert_eq!(sr, 16_000);
    let s = stt::Stt::spawn();
    s.load(model.into(), true, None).unwrap();
    let t0 = std::time::Instant::now();
    let (tx, rx) = crossbeam_channel::unbounded();
    s.submit(stt::Job { audio: x.clone(), language: Some(test_language()), prompt: String::new(), fast: false, reply: tx });
    let heard = rx.recv().unwrap().unwrap();
    println!("recognised {} words in {:.1}s", heard.len(), t0.elapsed().as_secs_f32());

    let phrases = text::split(&script, st.tempo.syllables_per_sec, st.phrasing.phrase_len_sec_min, st.phrasing.phrase_len_sec_max);
    let all: Vec<text::WordMark> = phrases.iter().flat_map(|p| p.words.clone()).collect();
    let g = align::align(&all, &heard, st.tempo.syllables_per_sec);
    println!("global accuracy {:.2}, phrases {}", g.accuracy(), phrases.len());

    let mut k = 0;
    let mut good = 0;
    for p in &phrases {
        let idx: Vec<usize> = g.matched[k..k + p.words.len()].iter().flatten().copied().collect();
        k += p.words.len();
        if idx.is_empty() {
            println!("{:>2}: not heard", p.idx + 1);
            continue;
        }
        let a = (heard[*idx.iter().min().unwrap()].start - 0.05).max(0.0);
        let b = heard[*idx.iter().max().unwrap()].end + 0.1;
        let seg = &x[(a * 16_000.0) as usize..((b * 16_000.0) as usize).min(x.len())];
        let local: Vec<align::HeardWord> = heard
            .iter()
            .filter(|w| w.start >= a - 0.01 && w.end <= b + 0.01)
            .map(|w| align::HeardWord { start: w.start - a, end: w.end - a, ..w.clone() })
            .collect();
        let mut al = align::align(&p.words, &local, st.tempo.syllables_per_sec);
        let (m, v) = take::analyze(seg, &local, &mut al, p, &st, &rules);
        if v.good {
            good += 1;
        }
        println!(
            "{:>2}: {:>3} {} rate {:.2} range {:>4.1}st fall {:>5.1}st acc {:.2} pause {:.2} | {}",
            p.idx + 1, v.score, if v.good { "OK " } else { "BAD" }, m.rate, m.range_st, m.end_fall_st, m.accuracy, m.max_pause,
            v.reasons.join("; ")
        );
    }
    println!("good {good}/{}", phrases.len());
    assert!(good * 10 >= phrases.len() * 6, "the reference itself should mostly pass");
}

/// Run: VOXTAKE_MODEL=... VOXTAKE_MP3="sample.mp3" cargo test --lib e2e_style -- --ignored --nocapture
#[test]
#[ignore]
fn e2e_style_from_reference() {
    let mp3 = std::env::var("VOXTAKE_MP3").expect("VOXTAKE_MP3");
    let (x, sr) = crate::decode::decode(std::path::Path::new(&mp3)).unwrap();
    println!("decoded {:.1}s at {sr} Hz", x.len() as f32 / sr as f32);
    let blind = crate::stylegen::build(&x, sr, &[], "Без розпізнавання", "ru", "test");
    println!("no words: {}", serde_json::to_string(&blind).unwrap());
    let s = stt::Stt::spawn();
    s.load(std::env::var("VOXTAKE_MODEL").unwrap().into(), true, None).unwrap();
    let (tx, rx) = crossbeam_channel::unbounded();
    let x16 = crate::dsp::resample(&x, sr, 16_000);
    s.submit(stt::Job { audio: x16, language: Some(test_language()), prompt: String::new(), fast: false, reply: tx });
    let words = rx.recv().unwrap().unwrap();
    let st = crate::stylegen::build(&x, sr, &words, "Стиль з аудіо", "ru", "test");
    println!("with words: {}", serde_json::to_string(&st).unwrap());
    assert!((st.tempo.syllables_per_sec - 6.77).abs() < 0.6, "{}", st.tempo.syllables_per_sec);
    assert!((st.pitch.range_semitones - 13.7).abs() < 2.5);
}

/// The whole session on a real reading, in real time: follow, takes, verdicts, export, re-check.
/// Run: VOXTAKE_MODEL=... VOXTAKE_MP3=... VOXTAKE_TEXT=... cargo test --lib e2e_session -- --ignored --nocapture
/// VOXTAKE_STRICT=1 keeps the default rules (rollbacks can fire); otherwise every take passes.
#[test]
#[ignore]
fn e2e_session() {
    use crate::session::Engine;
    use std::sync::{Arc, Mutex};
    let model = std::env::var("VOXTAKE_MODEL").expect("VOXTAKE_MODEL");
    let (x, sr, script) = if std::env::var("VOXTAKE_QA_SERIES").as_deref() == Ok("uk") {
        let fixtures = std::path::PathBuf::from(std::env::var_os("VOXTAKE_QA_DIR").unwrap());
        let mut audio = vec![];
        let mut lines = vec![];
        for i in 1..=3 {
            let (x, sr) = crate::decode::decode(&fixtures.join(format!("uk-{i}.wav"))).unwrap();
            audio.extend(crate::dsp::resample(&x, sr, 16_000));
            lines.push(std::fs::read_to_string(fixtures.join(format!("uk-{i}.txt"))).unwrap());
        }
        (audio, 16_000, lines.join("\n"))
    } else {
        let (x, sr) = crate::decode::decode(std::path::Path::new(&std::env::var("VOXTAKE_MP3").unwrap())).unwrap();
        let script = std::fs::read_to_string(std::env::var("VOXTAKE_TEXT").unwrap()).unwrap();
        (x, sr, script)
    };
    let style_id = std::env::var("VOXTAKE_QA_STYLE").unwrap_or_else(|_| crate::settings::Settings::default().style_id);
    let st = style::builtin().into_iter().find(|st| st.id == style_id).expect("unknown QA style");
    let phrases = text::split(&script, st.tempo.syllables_per_sec, st.phrasing.phrase_len_sec_min, st.phrasing.phrase_len_sec_max);
    println!("Style {style_id}, {} phrases", phrases.len());
    let root = std::env::var_os("VOXTAKE_QA_DIR").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir)
        .join(format!("voxtake-e2e-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let pr = project::Project::create(&root, "e2e", script.clone(), st.id.clone(), test_language(), phrases.clone()).unwrap();
    let dir = pr.dir.clone();

    let mut cfg = crate::settings::Settings { tick_sound: false, stt_engine: "local".into(), ..Default::default() };
    if std::env::var("VOXTAKE_STRICT").is_err() {
        cfg.rules.words = false;
        cfg.rules.tempo = false;
        cfg.rules.intonation = false;
        cfg.rules.fluency = false;
        cfg.rules.min_score = 0;
    }
    let events: Arc<Mutex<Vec<(String, serde_json::Value)>>> = Arc::new(Mutex::new(vec![]));
    let ev2 = events.clone();
    let emit: crate::session::Emit = Arc::new(move |name, v| {
        if name != "meter" {
            ev2.lock().unwrap().push((name.to_string(), v));
        }
    });
    let s = stt::Stt::spawn();
    let info = s.load(model.clone().into(), true, qa_worker()).unwrap();
    println!("model on {}", info.device);
    let (engine, rx) = Engine::new(emit, s.clone(), cfg.clone());
    let tx = {
        let mut en = engine.lock();
        en.model_ready = true;
        en.set_project(pr, st.clone()).unwrap();
        let tx = en.external_audio(sr);
        en.start().unwrap();
        tx
    };
    Engine::run(engine.clone(), rx);

    // the "reader": real time, 10 ms chunks, then two seconds of quiet
    let chunk = (sr / 100) as usize;
    let t0 = std::time::Instant::now();
    let total = x.len() + 2 * sr as usize;
    let mut i = 0;
    while i < total {
        let c: Vec<f32> = (i..(i + chunk).min(total)).map(|k| x.get(k).copied().unwrap_or(0.0)).collect();
        tx.send(c).unwrap();
        i += chunk;
        let due = std::time::Duration::from_secs_f64(i as f64 / sr as f64);
        if let Some(wait) = due.checked_sub(t0.elapsed()) {
            std::thread::sleep(wait);
        }
    }
    engine.lock().stop();
    for _ in 0..600 {
        if engine.lock().pending_count() == 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    std::thread::sleep(std::time::Duration::from_millis(300));

    let evs = events.lock().unwrap().clone();
    let mut rollbacks = 0;
    for (name, v) in &evs {
        match name.as_str() {
            "take" => println!(
                "take ph{:>2} {:>3} {} acc {:.2} rate {:.1} [{:.2}..{:.2}] {} | {}",
                v["phrase"].as_u64().unwrap() + 1, v["verdict"]["score"], if v["good"].as_bool().unwrap() { "OK " } else { "BAD" },
                v["metrics"]["accuracy"].as_f64().unwrap(), v["metrics"]["rate"].as_f64().unwrap(),
                v["metrics"]["speech_start"].as_f64().unwrap(), v["metrics"]["speech_end"].as_f64().unwrap(),
                v["verdict"]["reasons"], v["heard"].as_str().unwrap_or("")
            ),
            "rollback" => {
                rollbacks += 1;
                println!("ROLLBACK ph{} {}", v["phrase"].as_u64().unwrap() + 1, v["reasons"]);
            }
            "error" => println!("ERROR {v}"),
            "trace" if std::env::var("VOXTAKE_TRACE").is_ok() => println!("  . {}", v.as_str().unwrap_or("")),
            "progress" if std::env::var("VOXTAKE_TRACE").is_ok() => println!("  . progress ph{} reached {} rate {}", v["phrase"].as_u64().unwrap() + 1, v["reached"], v["rate"]),
            _ => {}
        }
    }
    let (covered, n) = {
        let en = engine.lock();
        let p = en.project.as_ref().unwrap();
        (p.covered(), p.phrases.len())
    };
    println!("covered {covered}/{n}, rollbacks {rollbacks}");
    let require_full = std::env::var_os("VOXTAKE_REQUIRE_FULL").is_some();
    if require_full {
        assert_eq!(covered, n);
        assert_eq!(rollbacks, 0);
        assert!(evs.iter().all(|(event, _)| event != "error"));
    }

    // export and listen to the result with the recogniser
    let pr = project::Project::open(&dir).unwrap();
    let res = crate::export::export(&pr, &st, &cfg.export).unwrap();
    println!("final {:.1}s (reference {:.1}s), missing {:?}", res.seconds, x.len() as f32 / sr as f32, res.missing);
    let (y, ysr) = project::read_wav(std::path::Path::new(&res.path)).unwrap();
    let (rtx, rrx) = crossbeam_channel::unbounded();
    s.submit(stt::Job { audio: crate::dsp::resample(&y, ysr, 16_000), language: Some(test_language()), prompt: String::new(), fast: false, reply: rtx });
    let heard = rrx.recv().unwrap().unwrap();
    let all: Vec<text::WordMark> = phrases.iter().flat_map(|p| p.words.clone()).collect();
    let g = align::align(&all, &heard, st.tempo.syllables_per_sec);
    println!("export transcript: {}", heard.iter().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" "));
    println!("final.wav word accuracy {:.3}; missing: {:?}; repeats {}", g.accuracy(), g.missing(&all), g.repeats);
    println!("project kept at {}", dir.display());
    if require_full || std::env::var("VOXTAKE_STRICT").is_err() {
        assert!(covered * 10 >= n * 9, "covered {covered}/{n}");
        assert_eq!(g.repeats, 0);
        assert!(res.srt_path.is_some());
        assert!(g.accuracy() > 0.93, "final accuracy {}", g.accuracy());
    }
}

/// Print word times of the full pass: VOXTAKE_MODEL=... VOXTAKE_REF=ref16k.wav cargo test --lib e2e_words -- --ignored --nocapture
#[test]
#[ignore]
fn e2e_words() {
    let (x, _) = project::read_wav(std::path::Path::new(&std::env::var("VOXTAKE_REF").unwrap())).unwrap();
    let s = stt::Stt::spawn();
    s.load(std::env::var("VOXTAKE_MODEL").unwrap().into(), true, None).unwrap();
    let from: usize = std::env::var("VOXTAKE_FROM").ok().and_then(|v| v.parse().ok()).unwrap_or(0);
    let len: usize = std::env::var("VOXTAKE_LEN").ok().and_then(|v| v.parse().ok()).unwrap_or(12);
    let (tx, rx) = crossbeam_channel::unbounded();
    let t = std::time::Instant::now();
    s.submit(stt::Job { audio: x[from * 16_000..((from + len) * 16_000).min(x.len())].to_vec(), language: Some(test_language()), prompt: String::new(), fast: false, reply: tx });
    let words = rx.recv().unwrap().unwrap();
    println!("pass took {:.2}s", t.elapsed().as_secs_f32());
    for w in &words {
        println!("{:6.2} {:6.2}  {}", w.start + from as f32, w.end + from as f32, w.text);
    }
}
