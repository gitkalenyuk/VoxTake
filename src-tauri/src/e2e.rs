//! Pipeline check on a real reading: recognise, align, measure, score.
//! Run: VOXTAKE_MODEL=... VOXTAKE_REF=ref16k.wav VOXTAKE_TEXT=script.txt cargo test --lib e2e -- --ignored --nocapture

use crate::{align, project, stt, style, take, text};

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
    s.submit(stt::Job { audio: x.clone(), language: Some("ru".into()), prompt: String::new(), fast: false, reply: tx });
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
        let al = align::align(&p.words, &local, st.tempo.syllables_per_sec);
        let (m, v) = take::analyze(seg, &local, &al, p, &st, &rules);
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
    s.submit(stt::Job { audio: x16, language: Some("ru".into()), prompt: String::new(), fast: false, reply: tx });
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
    let (x, sr) = crate::decode::decode(std::path::Path::new(&std::env::var("VOXTAKE_MP3").unwrap())).unwrap();
    let script = std::fs::read_to_string(std::env::var("VOXTAKE_TEXT").unwrap()).unwrap();
    let st = style::builtin().into_iter().next().unwrap();
    let phrases = text::split(&script, st.tempo.syllables_per_sec, st.phrasing.phrase_len_sec_min, st.phrasing.phrase_len_sec_max);
    let root = std::env::temp_dir().join(format!("voxtake-e2e-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let pr = project::Project::create(&root, "e2e", script.clone(), st.id.clone(), "ru".into(), phrases.clone()).unwrap();
    let dir = pr.dir.clone();

    let mut cfg = crate::settings::Settings::default();
    cfg.tick_sound = false;
    cfg.stt_engine = "local".into();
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
    let info = s.load(model.clone().into(), true, None).unwrap();
    println!("model on {}", info.device);
    let (engine, rx) = Engine::new(emit, s.clone(), cfg.clone());
    let tx = {
        let mut en = engine.lock();
        en.model_ready = true;
        en.set_project(pr, st.clone());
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
        let _ = tx.send(c);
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

    // export and listen to the result with the recogniser
    let pr = project::Project::open(&dir).unwrap();
    let res = crate::export::export(&pr, &st, &cfg.export).unwrap();
    println!("final {:.1}s (reference {:.1}s), missing {:?}", res.seconds, x.len() as f32 / sr as f32, res.missing);
    let (y, ysr) = project::read_wav(std::path::Path::new(&res.path)).unwrap();
    let (rtx, rrx) = crossbeam_channel::unbounded();
    s.submit(stt::Job { audio: crate::dsp::resample(&y, ysr, 16_000), language: Some("ru".into()), prompt: String::new(), fast: false, reply: rtx });
    let heard = rrx.recv().unwrap().unwrap();
    let all: Vec<text::WordMark> = phrases.iter().flat_map(|p| p.words.clone()).collect();
    let g = align::align(&all, &heard, st.tempo.syllables_per_sec);
    println!("final.wav word accuracy {:.3}; missing: {:?}; repeats {}", g.accuracy(), g.missing(&all), g.repeats);
    println!("project kept at {}", dir.display());
    if std::env::var("VOXTAKE_STRICT").is_err() {
        assert!(covered * 10 >= n * 9, "covered {covered}/{n}");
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
    s.submit(stt::Job { audio: x[from * 16_000..((from + len) * 16_000).min(x.len())].to_vec(), language: Some("ru".into()), prompt: String::new(), fast: false, reply: tx });
    let words = rx.recv().unwrap().unwrap();
    println!("pass took {:.2}s", t.elapsed().as_secs_f32());
    for w in &words {
        println!("{:6.2} {:6.2}  {}", w.start + from as f32, w.end + from as f32, w.text);
    }
}
