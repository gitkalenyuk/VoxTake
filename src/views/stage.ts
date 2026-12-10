// The stage: prompter, live meters, timeline of phrases, takes of the current phrase, transport.
import { ask, save } from "@tauri-apps/plugin-dialog";
import { api, LANGS, on, type ExportResult, type Meter, type Progress, type Rollback, type TakeMeta } from "../api";
import { $, clock, esc, fmtTime, guard, icon, kbdOne as kbd, toast } from "../ui";
import { PitchPlot, VoiceRibbon } from "../visual";
import { PrompterView } from "../prompterview";
import * as player from "../player";
import { S, bestTake, listen, refresh, saveSettings, syncStyle, tolerance } from "../store";
import { applyStyleTheme } from "../theme";
import studioMicUrl from "../assets/studio-mic.webp";

export function initStage(nav: (view: string) => void) {
  const ribbon = new VoiceRibbon($("stage-canvas") as HTMLCanvasElement);
  const pitch = new PitchPlot($("pitch-canvas") as HTMLCanvasElement);
  const prompter = new PrompterView($("stage-text"), (i) => guard(api.action("goto", i)));
  let shownPhrase = -1;
  let shownMode = "";
  let recAccumMs = 0;
  let recResumeAt = 0;
  let playingId = "";
  let countdownTimer: number | null = null;
  let lastExport: ExportResult | null = null;
  let lastProjectDir: string | null = S.project?.dir ?? null;
  let editingOpen = false;
  let editInsertMode = false;

  const phrase = () => (S.project && S.state ? S.project.phrases[S.state.phrase] ?? null : null);

  function cancelCountdown() {
    if (countdownTimer != null) {
      clearInterval(countdownTimer);
      countdownTimer = null;
    }
    const ov = $("countdown-overlay");
    ov.hidden = true;
    ov.textContent = "";
  }

  function fillProjectStyles() {
    const sel = $("st-style") as HTMLSelectElement;
    if (!S.project) {
      sel.hidden = true;
      return;
    }
    sel.hidden = false;
    sel.innerHTML = S.styles.map((s) => `<option value="${esc(s.id)}">${esc(s.name)}</option>`).join("");
    sel.value = S.styles.some((s) => s.id === S.project!.style_id) ? S.project!.style_id : S.styles[0]?.id ?? "";
  }

  function closeEditor() {
    editingOpen = false;
    editInsertMode = false;
    $("phrase-edit").hidden = true;
  }

  function openEditor(insertAfter = false) {
    const ph = phrase();
    if (!S.project || !ph) return;
    if (S.state && S.state.mode !== "idle") return toast("Спершу зупини запис");
    editingOpen = true;
    editInsertMode = insertAfter;
    $("phrase-edit").hidden = false;
    const ta = $("pe-text") as HTMLTextAreaElement;
    ta.value = insertAfter ? "" : ph.text;
    ta.placeholder = insertAfter ? "Введи текст нової фрази після поточної" : "Текст фрази";
    ($("pe-del") as HTMLButtonElement).hidden = insertAfter || S.project.phrases.length <= 1;
    ($("pe-add") as HTMLButtonElement).hidden = insertAfter;
    ta.focus();
  }

  // ---------- prompter ----------
  function drawPrompter() {
    closeEditor();
    const empty = !S.project ? "Створи проєкт у розділі «Текст»: встав текст і обери стиль." : "У проєкті немає фраз.";
    prompter.render(S.project, S.state?.phrase ?? 0, S.settings.karaoke_view, empty);
    shownPhrase = S.state?.phrase ?? -1;
    $("st-n").textContent = S.project && S.state ? String(S.state.phrase + 1).padStart(2, "0") : "—";
    $("st-of").textContent = S.project ? `/ ${S.project.phrases.length}` : "/ —";
    document.querySelectorAll<HTMLElement>("#view-seg button").forEach((b) => b.classList.toggle("is-active", b.dataset.v === S.settings.karaoke_view));
    const st = S.style;
    ($("b-sample-ref") as HTMLButtonElement).hidden = !st?.has_reference;
    // the voice sample shows only when there is a voice that can read this language
    ($("b-sample-tts") as HTMLButtonElement).hidden = !phrase() || !player.ttsAvailable(S.settings, S.project?.language ?? S.settings.language);
    const lang = $("st-lang") as HTMLSelectElement;
    lang.hidden = !S.project;
    if (S.project) lang.value = S.project.language || "auto";
    fillProjectStyles();
    ($("b-edit-phrase") as HTMLButtonElement).hidden = !S.project;
    syncPhraseMeters();
  }

  function syncPhraseMeters() {
    const p = S.project;
    const ph = phrase();
    if (!p || !ph) {
      setScore(null);
      if (S.state?.mode !== "recording") setTempo(null);
      return;
    }
    const ts = p.takes.filter((t) => t.phrase === ph.idx);
    const shown = bestTake(p, ph.idx) ?? ts[ts.length - 1] ?? null;
    setScore(shown);
    if (S.state?.mode !== "recording") {
      setTempo(shown ? shown.metrics.rate : null);
    }
  }

  function flash(msg: string, ok = false) {
    const f = $("prompt-flash");
    f.textContent = msg;
    f.classList.toggle("ok", ok);
    f.classList.add("show");
    clearTimeout((f as any)._h);
    (f as any)._h = setTimeout(() => f.classList.remove("show"), 3200);
  }

  // ---------- meters ----------
  function setTempo(rate: number | null) {
    const target = S.style?.tempo.syllables_per_sec ?? 6;
    $("v-target").textContent = target.toFixed(1);
    $("v-rate").textContent = rate == null ? "—" : rate.toFixed(1);
    // the needle: the target is straight up, ±50% at the ends
    const k = rate == null ? 0 : Math.max(-1, Math.min(1, (rate - target) / (target * 0.5)));
    ($("g-needle") as unknown as SVGLineElement).style.transform = `rotate(${k * 90}deg)`;
    const tol = tolerance();
    $("v-rate").style.color = rate == null ? "" : Math.abs(rate - target) / target > tol ? (rate > target ? "var(--warn)" : "#7fb4ea") : "var(--good)";
  }

  function drawStyleBand() {
    const st = S.style;
    if (!st) return;
    pitch.range = st.pitch.range_semitones;
    $("v-range").textContent = `${st.pitch.range_semitones.toFixed(0)} пт`;
    $("v-target").textContent = st.tempo.syllables_per_sec.toFixed(1);
    const tol = tolerance();
    const pt = (k: number) => {
      const ang = Math.PI / 2 - k * (Math.PI / 2);
      return `${(100 + 80 * Math.cos(ang)).toFixed(1)} ${(100 - 80 * Math.sin(ang)).toFixed(1)}`;
    };
    $("g-zone").setAttribute("d", `M ${pt(-tol / 0.5)} A 80 80 0 0 1 ${pt(tol / 0.5)}`);
    syncPhraseMeters();
  }

  function setScore(t: TakeMeta | null) {
    const ring = $("ring-fill") as unknown as SVGCircleElement;
    if (!t) {
      ring.style.strokeDashoffset = "314";
      $("v-score").textContent = "—";
      $("score-parts").innerHTML = `<span>слова —</span><span>темп —</span><span>інтонація —</span>`;
      return;
    }
    ring.style.strokeDashoffset = String(314 - (314 * t.verdict.score) / 100);
    ring.style.stroke = t.good ? "var(--good)" : "var(--bad)";
    $("v-score").textContent = String(t.verdict.score);
    const p = t.verdict.parts;
    $("score-parts").innerHTML = `<span>слова ${p.words}</span><span>темп ${p.tempo}</span><span>інтонація ${p.intonation}</span>`;
  }

  // ---------- timeline ----------
  function drawTimeline() {
    const strip = $("strip");
    const p = S.project;
    if (!p) {
      strip.innerHTML = "";
      $("tl-total").textContent = "";
      return;
    }
    strip.innerHTML = p.phrases
      .map((ph) => {
        const ts = p.takes.filter((t) => t.phrase === ph.idx);
        const cls = ts.some((t) => t.good) ? "good" : ts.length ? "bad" : "";
        const cur = S.state?.phrase === ph.idx ? "cur" : "";
        return `<button class="chip ${cls} ${cur}" style="--w:${Math.max(1, ph.est_sec).toFixed(1)}" data-i="${ph.idx}" title="${ph.idx + 1}. ${esc(ph.text)}" aria-label="Фраза ${ph.idx + 1}"></button>`;
      })
      .join("");
    strip.querySelectorAll<HTMLElement>(".chip").forEach((c) => c.addEventListener("click", () => guard(api.action("goto", Number(c.dataset.i)))));
    const total = p.phrases.reduce((s, x) => s + x.est_sec, 0);
    const covered = p.phrases.filter((x) => bestTake(p, x.idx)).length;
    const remSec = p.phrases.filter((x) => !bestTake(p, x.idx)).reduce((s, x) => s + x.est_sec, 0);
    ($("b-jump-todo") as HTMLButtonElement).hidden = covered >= p.phrases.length;
    $("tl-total").textContent = `готово ${covered} з ${p.phrases.length} · ${remSec > 0 ? `залишилось ≈ ${fmtTime(remSec)}` : `усе записано · ≈ ${fmtTime(total)}`}`;
  }

  // ---------- takes of the current phrase ----------
  function drawTakes() {
    const box = $("takes");
    const ph = phrase();
    const p = S.project;
    if (!p || !ph) {
      box.innerHTML = `<p class="empty">Дублі з'являться тут під час запису.</p>`;
      $("side-final").innerHTML = "";
      return;
    }
    const best = bestTake(p, ph.idx);
    const ts = p.takes.filter((t) => t.phrase === ph.idx).slice().reverse();
    box.innerHTML = ts.length
      ? ts
          .map((t) => {
            const why = t.good
              ? `${t.metrics.rate.toFixed(1)} скл/с · інтонація ${t.metrics.range_st.toFixed(0)} пт${t.metrics.repeats ? ` · вирізано повторів: ${t.metrics.repeats}` : ""}`
              : t.verdict.reasons.join(" · ");
            return `<div class="take ${t.good ? "" : "bad"} ${best?.id === t.id ? "best" : ""}">
              <span class="sc">${t.verdict.score}</span>
              <div><div class="t-id">Дубль ${Number(t.id.split("-t")[1])}${best?.id === t.id ? '<span class="tag good">у фінал</span>' : ""}</div><div class="t-why" title="${esc(why)}">${esc(why)}</div></div>
              <div class="t-acts">
                <button class="btn btn-ghost btn-icon" data-play="${t.id}" title="Послухати" aria-label="Послухати дубль">${icon(playingId === t.id ? "square" : "play")}</button>
                <button class="btn btn-ghost btn-icon" data-pick="${t.id}" data-good="${best?.id === t.id ? 0 : 1}" title="${best?.id === t.id ? "Прибрати з фіналу" : "Взяти у фінал"}" aria-label="${best?.id === t.id ? "Прибрати з фіналу" : "Взяти у фінал"}">${icon(best?.id === t.id ? "x" : "check")}</button>
              </div>
            </div>`;
          })
          .join("")
      : `<p class="empty">Цю фразу ще не читано.</p>`;
    box.querySelectorAll<HTMLElement>("[data-play]").forEach((b) =>
      b.addEventListener("click", async () => {
        const id = b.dataset.play!;
        if (playingId === id) return player.stop();
        const bytes = await guard(api.takeAudio(id));
        if (!bytes) return;
        playingId = id;
        player.playBytes(bytes, "audio/wav", () => { playingId = ""; drawTakes(); });
        drawTakes();
      }),
    );
    box.querySelectorAll<HTMLElement>("[data-pick]").forEach((b) =>
      b.addEventListener("click", async () => {
        const pr = await guard(api.setTakeGood(b.dataset.pick!, b.dataset.good === "1"));
        if (pr) {
          S.project = pr;
          refresh("project");
        }
      }),
    );
    drawFinal();
  }

  function drawFinal() {
    const p = S.project;
    const box = $("side-final");
    if (!p?.final_file) {
      box.innerHTML = "";
      return;
    }
    const metaInfo = lastExport
      ? `${fmtTime(lastExport.seconds)}${lastExport.lufs != null ? ` · ${lastExport.lufs.toFixed(1)} LUFS` : ""}`
      : p.dir;
    const hasSrt = !!lastExport?.srt_path || S.settings.export.write_srt;
    box.innerHTML = `<div class="final-row">
      <button class="btn btn-icon" id="b-final-play" aria-label="Послухати final.wav">${icon(playingId === "final" ? "square" : "play")}</button>
      <div class="f-meta"><b>final.wav</b><small title="${esc(p.dir)}">${esc(metaInfo)}</small></div>
      <div class="final-acts">
        <button class="btn btn-ghost btn-icon" id="b-final-save" title="Зберегти копію final.wav…" aria-label="Зберегти копію final.wav">${icon("share")}</button>
        ${hasSrt ? `<button class="btn btn-ghost btn-icon" id="b-final-srt" title="Зберегти субтитри final.srt…" aria-label="Зберегти субтитри">${icon("subtitles")}</button>` : ""}
        <button class="btn btn-ghost btn-icon" id="b-final-open" title="Показати в папці" aria-label="Показати в папці">${icon("folder-open")}</button>
      </div>
    </div>`;
    $("b-final-play").addEventListener("click", async () => {
      if (playingId === "final") return player.stop();
      const bytes = await guard(api.finalAudio());
      if (!bytes) return;
      playingId = "final";
      player.playBytes(bytes, "audio/wav", () => { playingId = ""; drawFinal(); });
      drawFinal();
    });
    $("b-final-save").addEventListener("click", async () => {
      const dest = await save({ defaultPath: `${p.name}-final.wav`, filters: [{ name: "WAV аудіо", extensions: ["wav"] }] });
      if (typeof dest === "string" && (await guard(api.saveFinalCopy(dest).then(() => true)))) toast("Копію final.wav збережено", "ok");
    });
    $("b-final-srt")?.addEventListener("click", async () => {
      const dest = await save({ defaultPath: `${p.name}.srt`, filters: [{ name: "Субтитри SRT", extensions: ["srt"] }] });
      if (typeof dest === "string" && (await guard(api.saveSrtCopy(dest).then(() => true)))) toast("Субтитри .srt збережено", "ok");
    });
    $("b-final-open").addEventListener("click", () => guard(api.reveal(`${p.dir}/final.wav`)));
  }

  // ---------- transport & chrome ----------
  function drawMode() {
    const mode = S.state?.mode ?? "idle";
    if (mode !== "idle") cancelCountdown();
    document.body.classList.toggle("is-rec", mode === "recording");
    document.body.classList.toggle("is-paused", mode === "paused");
    ribbon.setHot(mode === "recording");
    $("onair-label").textContent = mode === "recording" ? "В ефірі" : mode === "paused" ? "Пауза" : "Тиша";
    $("b-rec-label").textContent = mode === "idle" ? "Запис" : "Стоп";
    $("b-rec").setAttribute("aria-label", mode === "idle" ? "Почати запис" : "Зупинити запис");
    $("b-pause").querySelector("b")!.textContent = mode === "paused" ? "Продовжити" : "Пауза";
    for (const id of ["b-pause", "b-rollback", "b-good"]) ($(id) as HTMLButtonElement).disabled = mode === "idle";
    for (const id of ["b-prev", "b-next"]) ($(id) as HTMLButtonElement).disabled = !S.project;
    ($("b-rec") as HTMLButtonElement).disabled = !S.project;
    ($("b-export") as HTMLButtonElement).disabled = !S.project || mode !== "idle";
    ($("b-edit-phrase") as HTMLButtonElement).disabled = !S.project || mode !== "idle";
    ($("st-style") as HTMLSelectElement).disabled = !S.project || mode !== "idle";
    if (mode !== "idle") closeEditor();
    $("tr-pending").hidden = !(S.state?.pending ?? 0);
    $("rail-rec").hidden = mode === "idle";
    if (mode === "recording" && shownMode === "idle") {
      recAccumMs = 0;
      recResumeAt = performance.now();
      pitch.reset();
      setScore(null);
    } else if (mode === "paused" && shownMode === "recording") {
      recAccumMs += performance.now() - recResumeAt;
    } else if (mode === "recording" && shownMode === "paused") {
      recResumeAt = performance.now();
    } else if (mode === "idle") {
      recAccumMs = 0;
    }
    shownMode = mode;
  }

  function drawKeys() {
    const h = S.settings.hotkeys;
    $("k-start").innerHTML = kbd(h.start_stop);
    $("k-pause").innerHTML = kbd(h.pause);
    $("k-rollback").innerHTML = kbd(h.rollback);
    $("k-prev").innerHTML = kbd(h.prev);
    $("k-next").innerHTML = kbd(h.next);
    $("k-good").innerHTML = kbd(h.good);
  }

  function drawOnboard() {
    const box = $("onboard");
    const ready = !!S.state?.ready;
    const mic = !!S.state?.device;
    if (S.project) {
      box.hidden = true;
      $("stage-grid").hidden = false;
      return;
    }
    box.hidden = false;
    box.innerHTML = `<div class="onboard-grid">
      <div class="onboard-copy">
        <span class="onboard-eyebrow">Studio Stage · Local AI</span>
        <h3>Три кроки до чистого дубля</h3>
        <p>Далі все на гарячих клавішах: читаєш текст, а VoxTake сам відкочує на початок фрази, обирає кращі дублі й збирає ефірний фінал.</p>
        <div class="steps">
          <button class="step ${ready ? "done" : ""}" data-go="models"><span class="num">${ready ? "✓" : "1"}</span><b>Розпізнавання</b><small>${ready ? esc(S.state!.engine) : "Встанови модель Whisper або додай ключ хмари"}</small></button>
          <button class="step ${mic ? "done" : ""}" data-go="settings"><span class="num">${mic ? "✓" : "2"}</span><b>Мікрофон</b><small>${mic ? esc(S.state!.device!) : "Обери мікрофон і перевір рівень"}</small></button>
          <button class="step" data-go="script"><span class="num">3</span><b>Текст</b><small>Встав текст, обери стиль і створи проєкт</small></button>
        </div>
      </div>
      <div class="onboard-visual" aria-hidden="true">
        <div class="onboard-halo"></div>
        <img class="onboard-mic" src="${studioMicUrl}" alt="" decoding="async" />
      </div>
    </div>`;
    box.querySelectorAll<HTMLElement>(".step").forEach((b) => b.addEventListener("click", () => nav(b.dataset.go!)));
    const micEl = box.querySelector<HTMLElement>(".onboard-mic");
    const haloEl = box.querySelector<HTMLElement>(".onboard-halo");
    if (micEl && haloEl && !matchMedia("(prefers-reduced-motion: reduce)").matches && !(box as any)._parallaxBound) {
      (box as any)._parallaxBound = true;
      box.addEventListener("mousemove", (e: MouseEvent) => {
        const m = box.querySelector<HTMLElement>(".onboard-mic");
        const h = box.querySelector<HTMLElement>(".onboard-halo");
        if (!m || !h) return;
        const r = box.getBoundingClientRect();
        const nx = (e.clientX - r.left) / Math.max(1, r.width) - 0.5;
        const ny = (e.clientY - r.top) / Math.max(1, r.height) - 0.5;
        m.style.transform = `translate3d(${(nx * -12).toFixed(1)}px, ${(ny * -8).toFixed(1)}px, 0)`;
        h.style.transform = `translate3d(${(nx * 14).toFixed(1)}px, ${(ny * 10).toFixed(1)}px, 0)`;
      });
      box.addEventListener("mouseleave", () => {
        const m = box.querySelector<HTMLElement>(".onboard-mic");
        const h = box.querySelector<HTMLElement>(".onboard-halo");
        if (m) m.style.transform = "";
        if (h) h.style.transform = "";
      });
    }
  }

  function drawTickBtn() {
    const onTick = S.settings.tick_sound;
    const btn = $("b-tick-toggle");
    btn.innerHTML = icon(onTick ? "bell" : "bell-off");
    btn.classList.toggle("is-muted", !onTick);
    btn.title = onTick ? "Звук «тік» при відкаті увімкнено (клацни, щоб вимкнути)" : "Звук «тік» при відкаті вимкнено (клацни, щоб увімкнути)";
  }

  function drawAll() {
    drawOnboard();
    drawPrompter();
    drawStyleBand();
    drawTimeline();
    drawTakes();
    drawMode();
    drawTickBtn();
  }

  // ---------- events from the engine ----------
  on<Meter>("meter", (m) => {
    S.clock = m.t;
    ribbon.push(m.db);
    const rec = S.state?.mode === "recording";
    if (rec) pitch.push(m.t, m.f0);
    $("vu-fill").style.width = `${Math.max(0, Math.min(100, ((m.db + 60) / 60) * 100))}%`;
    $("vu-peak").style.left = `${Math.max(0, Math.min(100, ((m.peak_db + 60) / 60) * 100))}%`;
    $("v-db").textContent = m.db > -90 ? m.db.toFixed(0) : "—";
    $("clip").classList.toggle("on", m.clip);
    $("v-f0").textContent = m.f0 ? m.f0.toFixed(0) : "—";
    const p = phrase();
    if (p && rec && S.state?.take_started != null && S.style) prompter.setRunner(p, S.clock - S.state.take_started, S.style.tempo.syllables_per_sec);
    if (S.state?.mode === "recording") $("rail-rec-time").textContent = clock((recAccumMs + (performance.now() - recResumeAt)) / 1000);
    else if (S.state?.mode === "paused") $("rail-rec-time").textContent = clock(recAccumMs / 1000);
  });

  on<Progress>("progress", (p) => {
    if (p.phrase !== S.state?.phrase) return;
    prompter.setMatched(p.phrase, p.matched);
    if (p.rate != null) setTempo(p.rate);
  });

  on<TakeMeta>("take", (t) => {
    const p = S.project;
    if (!p) return;
    const i = p.takes.findIndex((x) => x.id === t.id);
    if (i >= 0) p.takes[i] = t;
    else p.takes.push(t);
    setScore(t);
    setTempo(t.metrics.rate);
    drawTimeline();
    drawTakes();
  });

  on<Rollback>("rollback", (r) => {
    flash(r.manual ? "Відкат: читай фразу ще раз" : `Ще раз: ${r.reasons.join(" · ")}`);
    prompter.flashBack();
  });

  on("complete", () => flash("Усі фрази мають хороший дубль. Зупини запис і збирай final.wav", true));
  on<string>("error", (m) => toast(m));

  listen("state", () => {
    drawMode();
    drawOnboard();
    if (S.state && S.state.phrase !== shownPhrase) {
      drawPrompter();
      drawTimeline();
      drawTakes();
    } else if (S.state?.take_started == null) {
      prompter.clearRunner();
    }
  });
  listen("project", () => {
    const nextDir = S.project?.dir ?? null;
    if (nextDir !== lastProjectDir) {
      lastExport = null;
      lastProjectDir = nextDir;
    }
    drawAll();
  });
  listen("settings", () => { drawKeys(); drawTickBtn(); drawPrompter(); drawStyleBand(); });
  listen("styles", () => { drawPrompter(); drawStyleBand(); });

  function toggleRec() {
    if (!S.project) return;
    if (countdownTimer != null) {
      cancelCountdown();
      return;
    }
    const sec = S.settings.countdown_sec || 0;
    if ((S.state?.mode ?? "idle") === "idle" && sec > 0) {
      if (!S.state?.ready) {
        guard(api.action("start"));
        return;
      }
      let left = sec;
      const ov = $("countdown-overlay");
      ov.hidden = false;
      ov.textContent = String(left);
      api.playTick().catch(() => {});
      countdownTimer = window.setInterval(() => {
        left -= 1;
        if (left <= 0) {
          cancelCountdown();
          guard(api.action("start"));
        } else {
          ov.textContent = String(left);
          api.playTick().catch(() => {});
        }
      }, 1000);
      return;
    }
    guard(api.action("toggle"));
  }

  document.addEventListener("keydown", (e) => {
    if (e.key === "Escape" && countdownTimer != null) cancelCountdown();
  });

  // ---------- controls ----------
  $("b-rec").addEventListener("click", toggleRec);
  $("b-pause").addEventListener("click", () => guard(api.action("pause")));
  $("b-rollback").addEventListener("click", () => guard(api.action("rollback")));
  $("b-prev").addEventListener("click", () => guard(api.action("prev")));
  $("b-next").addEventListener("click", () => guard(api.action("next")));
  $("b-good").addEventListener("click", () => guard(api.action("good")));
  $("b-prompter").addEventListener("click", () => guard(api.togglePrompter()));
  $("b-tick-toggle").addEventListener("click", async () => {
    await guard(saveSettings({ tick_sound: !S.settings.tick_sound }));
    toast(S.settings.tick_sound ? "Звук «тік» при відкаті увімкнено" : "Звук «тік» вимкнено", "info", 2200);
  });
  $("b-takes").addEventListener("click", () => guard(api.openTakes()));
  document.querySelectorAll<HTMLElement>("#view-seg button").forEach((b) => b.addEventListener("click", () => guard(saveSettings({ karaoke_view: b.dataset.v as any }))));
  ($("st-lang") as HTMLSelectElement).innerHTML = LANGS.map(([v, l]) => `<option value="${v}">${l}</option>`).join("");
  $("st-lang").addEventListener("change", async (e) => {
    const p = await guard(api.setProjectLanguage((e.target as HTMLSelectElement).value));
    if (p && S.project) {
      S.project.language = p.language;
      toast("Мову проєкту змінено", "ok");
    }
  });
  $("st-style").addEventListener("change", async (e) => {
    const sid = (e.target as HTMLSelectElement).value;
    const p = await guard(api.setProjectStyle(sid));
    if (p && S.project) {
      S.project = p;
      syncStyle();
      applyStyleTheme(S.style);
      drawAll();
      toast(`Стиль проєкту змінено на «${S.style?.name ?? sid}»`, "ok");
    }
  });
  $("b-edit-phrase").addEventListener("click", () => (editingOpen ? closeEditor() : openEditor(false)));
  $("pe-cancel").addEventListener("click", closeEditor);
  $("pe-save").addEventListener("click", async () => {
    const ph = phrase();
    const txt = ($("pe-text") as HTMLTextAreaElement).value.trim();
    if (!ph || !txt) return toast("Введи текст фрази");
    const pr = editInsertMode
      ? await guard(api.insertPhrase(ph.idx, txt))
      : await guard(api.updatePhrase(ph.idx, txt));
    if (!pr) return;
    S.project = pr;
    if (editInsertMode) S.state = await api.state();
    closeEditor();
    drawAll();
    toast(editInsertMode ? "Фразу додано" : "Фразу оновлено", "ok");
  });
  $("pe-add").addEventListener("click", () => openEditor(true));
  $("pe-del").addEventListener("click", async () => {
    const ph = phrase();
    if (!S.project || !ph) return;
    if (!(await ask("Видалити цю фразу та її дублі з проєкту?", { title: "VoxTake", kind: "warning", okLabel: "Видалити", cancelLabel: "Скасувати" }))) return;
    const pr = await guard(api.deletePhrase(ph.idx));
    if (!pr) return;
    S.project = pr;
    S.state = await api.state();
    closeEditor();
    drawAll();
    toast("Фразу видалено", "ok");
  });
  $("pe-text").addEventListener("keydown", (e) => {
    if (e.key === "Escape") { e.preventDefault(); closeEditor(); }
    else if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) { e.preventDefault(); $("pe-save").click(); }
  });
  $("b-jump-todo").addEventListener("click", async () => {
    const moved = await guard(api.jumpUncovered());
    if (moved === false) toast("Усі фрази вже мають хороший дубль", "info");
  });
  $("b-sample-tts").addEventListener("click", () => {
    const p = phrase();
    if (p) player.sampleTts(p.text, S.style, S.project?.language ?? S.settings.language, S.settings);
  });
  $("b-sample-ref").addEventListener("click", () => {
    const p = phrase();
    if (p && S.style) player.sampleRef(S.style, p.est_sec);
  });
  $("b-export").addEventListener("click", async () => {
    const p = S.project;
    if (!p) return;
    const missing = p.phrases.filter((x) => !bestTake(p, x.idx)).length;
    if (missing === p.phrases.length) return toast("Ще немає жодного хорошого дубля");
    if (missing && !(await ask(`Без хорошого дубля ще ${missing} з ${p.phrases.length} фраз. Зібрати файл без них?`, { title: "VoxTake", kind: "warning", okLabel: "Зібрати", cancelLabel: "Скасувати" }))) return;
    const b = $("b-export") as HTMLButtonElement;
    const label = b.querySelector("span:last-child")!;
    b.disabled = true;
    label.textContent = "Збираю…";
    const r = await guard(api.exportProject());
    b.disabled = false;
    label.textContent = "Зібрати final.wav";
    if (!r) return;
    lastExport = r;
    p.final_file = "final.wav";
    drawFinal();
    const extra = [r.lufs != null ? `${r.lufs.toFixed(1)} LUFS` : "", r.srt_path ? "+ final.srt" : ""].filter(Boolean).join(" · ");
    toast(`final.wav готовий: ${fmtTime(r.seconds)}${extra ? ` (${extra})` : ""} · ${r.steps.join(", ")}`, "ok", 6500);
  });

  player.onVoices(drawPrompter);
  drawKeys();
  drawAll();
  return { drawAll, toggleRec };
}
