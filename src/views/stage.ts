// The stage: prompter, live meters, timeline of phrases, takes of the current phrase, transport.
import { ask, save } from "../dialogs";
import { api, eligible, LANGS, on, type ExportResult, type Meter, type Progress, type Rollback, type TakeMeta } from "../api";
import { $, clock, esc, fmtTime, guard, icon, kbdOne as kbd, toast } from "../ui";
import { PitchPlot, VoiceRibbon } from "../visual";
import { PrompterView } from "../prompterview";
import * as player from "../player";
import { S, bestTake, listen, refresh, saveSettings, syncStyle, tolerance } from "../store";
import { applyStyleTheme } from "../theme";
import { initHome } from "./home";
import { initPhraseMap } from "./phraseMap";
import { initPhraseArchive } from "./phraseArchive";
import { initRehearsal } from "./rehearsal";
import { openExport } from "./export";
import { acceptsChanges } from "../store";

export function initStage(nav: (view: string) => void) {
  const ribbon = new VoiceRibbon($("stage-canvas") as HTMLCanvasElement);
  const pitch = new PitchPlot($("pitch-canvas") as HTMLCanvasElement);
  const prompter = new PrompterView($("stage-text"), (i) => guard(api.action("goto", i)));
  let shownPhrase = -1;
  let shownMode = "";
  const drawOnboard = initHome(nav);
  const map = initPhraseMap();
  const drawTimeline = map.draw;
  let clockValue = 0;
  let clipUntil = 0;
  let zoom = Number(localStorage.getItem("voxtake.zoom")) || 1;
  let recBusy = false;
  let editPhrase = -1;
  function scaleText(step = 0) {
    zoom = Math.max(.7, Math.min(1.7, Math.round((zoom + step) * 10) / 10));
    $("stage-text").style.setProperty("--read-scale", String(zoom));
    localStorage.setItem("voxtake.zoom", String(zoom));
    $<HTMLButtonElement>("font-less").disabled = zoom <= .7;
    $<HTMLButtonElement>("font-more").disabled = zoom >= 1.7;
    prompter.fit();
  }
  function toggleFocus(on = !document.body.classList.contains("focus-mode")) {
    if (!S.project && on) return;
    document.body.classList.toggle("focus-mode", on);
    const button = $("b-focus");
    button.setAttribute("aria-pressed", String(on));
    button.innerHTML = icon(on ? "shrink" : "expand");
    button.title = on ? "Вийти з фокуса (Esc)" : "Режим фокуса (F)";
  }
  $("b-focus").addEventListener("click", () => toggleFocus());
  $("font-less").addEventListener("click", () => scaleText(-.1));
  $("font-more").addEventListener("click", () => scaleText(.1));
  scaleText();
  let playingId = "";
  let countdownTimer: number | null = null;
  let lastExport: ExportResult | null = null;
  let lastProjectDir: string | null = S.project?.dir ?? null;
  let editingOpen = false;
  let editInsertMode = false;

  const phrase = () => (S.project && S.state ? S.project.phrases[S.state.phrase] ?? null : null);
  const rehearsal = initRehearsal(prompter, drawMode);
  initPhraseArchive(() => { cancelPreview(); closeEditor(); player.stop(); }, map.reveal);

  function toggleRehearsal() {
    if (editingOpen || recBusy || countdownTimer != null) return;
    rehearsal.toggle();
  }

  function cancelPreview() {
    rehearsal.stop();
    cancelCountdown();
  }

  function escapePreview() {
    if (editingOpen) { closeEditor(); return true; }
    if (!rehearsal.running && countdownTimer == null) return false;
    cancelPreview();
    return true;
  }

  function cancelCountdown() {
    if (countdownTimer != null) {
      clearInterval(countdownTimer);
      countdownTimer = null;
      $<HTMLButtonElement>("b-rehearse").disabled = !acceptsChanges();
      $("b-rec").setAttribute("aria-label", "Почати запис");
    }
    const ov = $("countdown-overlay");
    ov.hidden = true;
    ov.textContent = "";
    $("b-rec-label").textContent = S.state?.mode === "idle" ? "Запис" : "Стоп";
    document.body.classList.remove("counting");
  }

  function fillProjectStyles() {
    const sel = $("st-style") as HTMLSelectElement;
    if (!S.project) {
      sel.hidden = true;
      return;
    }
    sel.hidden = false;
    sel.innerHTML = S.styles.map((s) => `<option value="${esc(s.id)}">${esc(s.name)}</option>`).join("");
    sel.value = S.style?.id ?? "";
    sel.title = sel.value === S.project.style_id ? "Стиль зачитки" : "Тимчасовий стиль. Поверни початковий стиль і відкрий проєкт знову.";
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
    if (!acceptsChanges()) return toast("Дочекайся обробки дублів");
    cancelPreview();
    editingOpen = true;
    editPhrase = ph.idx;
    $("pe-title").textContent = insertAfter ? `Додати після фрази ${ph.idx + 1}` : `Редагування фрази ${ph.idx + 1}`;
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
    if (editPhrase !== S.state?.phrase) closeEditor();
    const empty = !S.project ? "Вибери «Новий проєкт», встав текст і обери стиль." : "У проєкті немає фраз.";
    prompter.render(S.project, S.state?.phrase ?? 0, S.settings.karaoke_view, empty);
    shownPhrase = S.state?.phrase ?? -1;
    $("st-n").textContent = S.project && S.state ? String(S.state.phrase + 1).padStart(2, "0") : "—";
    $("st-of").textContent = S.project ? `/ ${S.project.phrases.length}` : "/ —";
    document.querySelectorAll<HTMLElement>("#view-seg button").forEach(b => {
      const active = b.dataset.v === S.settings.karaoke_view;
      b.classList.toggle("is-active", active);
      b.setAttribute("aria-pressed", String(active));
    });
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
      setTempo(shown && !shown.recovered ? shown.metrics.rate : null);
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
    $("v-rate").style.color = rate == null ? "" : Math.abs(rate - target) / target > tol ? (rate > target ? "var(--warn)" : "var(--accent)") : "var(--good)";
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
    if (!t || t.recovered) {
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

  // ---------- takes of the current phrase ----------
  function drawTakes() {
    const box = $("takes");
    $("take-count").textContent = "";
    const ph = phrase();
    const p = S.project;
    if (!p || !ph) {
      box.innerHTML = `<p class="empty">Дублі з'являться тут під час запису.</p>`;
      $("side-final").innerHTML = "";
      return;
    }
    const best = bestTake(p, ph.idx);
    const ts = p.takes.filter((t) => t.phrase === ph.idx).slice().reverse();
    $("take-count").textContent = String(ts.length);
    box.innerHTML = ts.length
      ? ts
          .map((t) => {
            if (t.missing) return `<div class="take bad"><span class="sc">${icon("info")}</span><div><div class="t-id">Файл відсутній</div><div class="t-why" title="${esc(t.file)}">${esc(t.file)}</div></div></div>`;
            const why = t.previous_text ? "Текст змінено. Прослухай дубль перед вибором." : t.recovered
              ? "З резервного запису · без оцінки" : t.good
              ? `${t.metrics.rate.toFixed(1)} скл/с · інтонація ${t.metrics.range_st.toFixed(0)} пт${t.metrics.repeats ? ` · вирізано повторів: ${t.metrics.repeats}` : ""}`
              : t.verdict.reasons.join(" · ");
            return `<div class="take ${t.good ? "" : "bad"} ${best?.id === t.id ? "best" : ""}">
              <span class="sc">${t.recovered ? icon("history") : t.verdict.score}</span>
              <div><div class="t-id">Дубль ${Number(t.id.split("-t")[1]) || esc(t.id)}${best?.id === t.id ? '<span class="tag good">у фінал</span>' : ""}</div><div class="t-why" title="${esc(why)}">${esc(why)}</div></div>
              <div class="t-acts">
                <button class="btn btn-ghost btn-icon" data-play="${esc(t.id)}" title="Послухати" aria-label="Послухати дубль">${icon(playingId === t.id ? "square" : "play")}</button>
                <button class="btn btn-ghost btn-icon" data-pick="${esc(t.id)}" data-good="${best?.id === t.id ? 0 : 1}" title="${best?.id === t.id ? "Перемістити дубль у кошик" : "Взяти у фінал"}" aria-label="${best?.id === t.id ? "Перемістити дубль у кошик" : "Взяти у фінал"}">${icon(best?.id === t.id ? "x" : "check")}</button>
              </div>
            </div>`;
          })
          .join("")
      : `<div class="empty no-takes">${icon("audio-waveform")}<p>Для цієї фрази ще немає дублів</p></div>`;
    box.querySelectorAll<HTMLElement>("[data-play]").forEach((b) =>
      b.addEventListener("click", async () => {
        const id = b.dataset.play!;
        if (playingId === id) return player.stop();
        if (S.state?.mode === "recording" || countdownTimer != null) return;
        const audio = await player.playRequest(() => api.takeAudio(p.dir, id), "audio/wav", () => { playingId = ""; drawTakes(); });
        if (!audio) return;
        playingId = id;
        drawTakes();
      }),
    );
    box.querySelectorAll<HTMLElement>("[data-pick]").forEach((b) =>
      b.addEventListener("click", async () => {
        const pr = await guard(api.setTakeGood(p.dir, b.dataset.pick!, b.dataset.good === "1"));
        if (pr && pr.dir === S.state?.project_dir) {
          S.project = pr;
          refresh("project");
        }
      }),
    );
    drawFinal();
    syncAudioControls();
  }

  function syncAudioControls() {
    const blocked = S.state?.mode === "recording" || !!S.state?.exporting || countdownTimer != null;
    document.querySelectorAll<HTMLButtonElement>("#b-sample-tts, #b-sample-ref, #takes [data-play], #b-final-play").forEach(b => {
      b.disabled = blocked;
    });
    document.querySelectorAll<HTMLButtonElement>("#takes [data-pick]").forEach(b => { b.disabled = !acceptsChanges(); });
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
    const hasSrt = p.final_srt ?? !!lastExport?.srt_path;
    box.innerHTML = `<div class="final-row">
      <button class="btn btn-icon" id="b-final-play" aria-label="Послухати final.wav">${icon(playingId === "final" ? "square" : "play")}</button>
      <div class="f-meta"><b>final.wav</b><small title="${esc(p.dir)}">${esc(metaInfo)}</small></div>
      <div class="final-acts">
        <button class="btn btn-ghost btn-icon" id="b-final-save" title="Зберегти копію final.wav…" aria-label="Зберегти копію final.wav">${icon("share")}</button>
        ${hasSrt ? `<button class="btn btn-ghost btn-icon" id="b-final-srt" title="Зберегти субтитри final.srt…" aria-label="Зберегти субтитри">${icon("subtitles")}</button>` : ""}
        <button class="btn btn-ghost btn-icon" id="b-final-open" title="Показати в папці" aria-label="Показати в папці">${icon("folder-open")}</button>
      </div>
    </div>`;
    syncAudioControls();
    $("b-final-play").addEventListener("click", async () => {
      if (playingId === "final") return player.stop();
      if (S.state?.mode === "recording" || countdownTimer != null) return;
      const audio = await player.playRequest(() => api.finalAudio(p.dir), "audio/wav", () => { playingId = ""; drawFinal(); });
      if (!audio) return;
      playingId = "final";
      drawFinal();
    });
    $("b-final-save").addEventListener("click", async () => {
      const dest = await save({ defaultPath: `${p.name}-final.wav`, filters: [{ name: "WAV аудіо", extensions: ["wav"] }] });
      if (typeof dest === "string" && (await guard(api.saveOutputCopy(p.dir, dest, false).then(() => true)))) toast("Копію final.wav збережено", "ok");
    });
    $("b-final-srt")?.addEventListener("click", async () => {
      const dest = await save({ defaultPath: `${p.name}.srt`, filters: [{ name: "Субтитри SRT", extensions: ["srt"] }] });
      if (typeof dest === "string" && (await guard(api.saveOutputCopy(p.dir, dest, true).then(() => true)))) toast("Субтитри .srt збережено", "ok");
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
    const idle = mode === "idle";
    const busy = !acceptsChanges();
    if (busy) rehearsal.stop();
    const ready = !!S.state?.ready;
    $("onair-label").textContent = rehearsal.running ? "Репетиція" : !idle ? (mode === "recording" ? "Запис" : "Пауза") : S.state?.exporting ? "Експорт" : ready ? "Готово" : S.state?.loading_model ? "Завантаження" : "Без моделі";
    $("onair").classList.toggle("ready", ready);
    $("b-rec-label").textContent = idle ? countdownTimer != null ? "Скасувати" : "Запис" : "Стоп";
    $("b-rec").setAttribute("aria-label", idle ? countdownTimer != null ? "Скасувати відлік" : "Почати запис" : "Стоп · Зупинити запис");
    $("b-pause").querySelector("b")!.textContent = mode === "paused" ? "Продовжити" : "Пауза";
    $("b-pause").querySelector(".ic-wrap")!.innerHTML = icon(mode === "paused" ? "play" : "pause");
    for (const id of ["b-pause", "b-good"]) $<HTMLButtonElement>(id).disabled = idle;
    $("b-good").hidden = idle;
    $("b-rehearse").hidden = !idle;
    $<HTMLButtonElement>("b-rehearse").disabled = busy || countdownTimer != null;
    $<HTMLButtonElement>("b-rollback").disabled = mode !== "recording";
    $<HTMLButtonElement>("b-prev").disabled = !S.project || !S.state?.phrase;
    $<HTMLButtonElement>("b-next").disabled = !S.project || (S.state?.phrase ?? 0) >= S.project.phrases.length - 1;
    $<HTMLButtonElement>("b-rec").disabled = !S.project || (idle && (busy || !!S.state?.loading_model));
    $<HTMLButtonElement>("b-export").disabled = !S.project || busy || !S.project.takes.some(eligible);
    for (const id of ["b-edit-phrase", "st-style", "st-lang"]) $<HTMLButtonElement>(id).disabled = !S.project || busy;
    syncAudioControls();
    if (!idle) closeEditor();
    $("tr-pending").hidden = !(S.state?.pending ?? 0);
    $("rail-rec").hidden = idle;
    if (mode === "recording" && mode !== shownMode) {
      player.stop();
      if (shownMode !== "paused") {
        clockValue = 0;
        pitch.reset();
        setScore(null);
        setTempo(null);
      }
    }
    if (mode !== "recording" && shownMode === "recording") {
      prompter.reset();
      syncPhraseMeters();
    }
    if (!S.state?.device) {
      $("v-db").textContent = "—";
      $("v-f0").textContent = "—";
      $("vu-fill").style.width = "0";
      $("vu-fill").parentElement?.setAttribute("aria-valuenow", "-60");
      $("vu-peak").style.left = "0";
      $("clip").classList.remove("on");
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
    $("vu-fill").parentElement?.setAttribute("aria-valuenow", String(Math.max(-60, Math.min(0, Math.round(m.db)))));
    if (m.clip) clipUntil = performance.now() + 1200;
    $("clip").classList.toggle("on", performance.now() < clipUntil);
    const homeLevel = document.querySelector<HTMLElement>("#home-level i");
    if (homeLevel) homeLevel.style.width = $("vu-fill").style.width;
    $("v-f0").textContent = m.f0 ? m.f0.toFixed(0) : "—";
    const p = phrase();
    if (p && rec && S.state?.take_started != null && S.style) prompter.setRunner(p, S.clock - S.state.take_started, S.style.tempo.syllables_per_sec);
    if (rec) clockValue = m.t;
    $("rail-rec-time").textContent = $("rec-time").textContent = clock(clockValue);
  });

  on<Progress>("progress", (p) => {
    if (S.state?.mode !== "recording" || p.phrase !== S.state?.phrase) return;
    prompter.setMatched(p.phrase, p.matched);
    if (p.rate != null) setTempo(p.rate);
  });

  on<TakeMeta & { project_dir: string }>("take", ({ project_dir, ...t }) => {
    const p = S.project;
    if (!p || p.dir !== project_dir) return;
    if (t.forced) for (const x of p.takes) { if (x.phrase === t.phrase) x.forced = false; }
    const i = p.takes.findIndex((x) => x.id === t.id);
    if (i >= 0) p.takes[i] = t;
    else p.takes.push(t);
    if (t.good || i >= 0) p.final_file = null;
    if (t.phrase === S.state?.phrase) {
      setScore(t);
      setTempo(t.metrics.rate);
    }
    drawTimeline();
    drawTakes();
  });

  on<Rollback>("rollback", (r) => {
    flash(r.manual ? "Відкат: читай фразу ще раз" : `Ще раз: ${r.reasons.join(" · ")}`);
    prompter.reset();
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
    } else if (S.state?.take_started == null && !rehearsal.running) {
      prompter.clearRunner();
    }
  });
  listen("project", () => {
    const nextDir = S.project?.dir ?? null;
    if (nextDir !== lastProjectDir) {
      player.stop();
      prompter.reset();
      closeEditor();
      cancelPreview();
      toggleFocus(false);
      clockValue = 0;
      $("rec-time").textContent = "00:00";
      pitch.reset();
      lastExport = null;
      lastProjectDir = nextDir;
    }
    drawAll();
  });
  listen("settings", () => { drawKeys(); drawTickBtn(); drawPrompter(); drawStyleBand(); });
  listen("styles", () => { drawPrompter(); drawStyleBand(); });

  async function sendRecord(action: string) {
    if (recBusy) return;
    recBusy = true;
    if (S.state?.mode === "idle") player.stop();
    try { await guard(api.action(action)); }
    finally { recBusy = false; }
  }

  function toggleRec() {
    if (!S.project || recBusy || editingOpen || $<HTMLButtonElement>("b-rec").disabled) return;
    rehearsal.stop();
    if (countdownTimer != null) {
      cancelCountdown();
      return;
    }
    if (S.state?.mode === "idle" && !S.state.ready) {
      nav("models");
      toast("Вибери локальну модель або під’єднай хмарний сервіс", "info");
      return;
    }
    const sec = S.settings.countdown_sec || 0;
    if ((S.state?.mode ?? "idle") === "idle" && sec > 0) {
      const dir = S.project.dir;
      player.stop();
      document.body.classList.add("counting");
      $("b-rec-label").textContent = "Скасувати";
      $("b-rec").setAttribute("aria-label", "Скасувати відлік");
      $<HTMLButtonElement>("b-rehearse").disabled = true;
      let left = sec;
      const ov = $("countdown-overlay");
      ov.hidden = false;
      ov.textContent = String(left);
      api.playTick().catch(() => {});
      countdownTimer = window.setInterval(() => {
        left -= 1;
        if (left <= 0) {
          cancelCountdown();
          if (dir === S.project?.dir && acceptsChanges()) void sendRecord("start");
        } else {
          ov.textContent = String(left);
          api.playTick().catch(() => {});
        }
      }, 1000);
      return;
    }
    void sendRecord("toggle");
  }

  // ---------- controls ----------
  $("b-rec").addEventListener("click", toggleRec);
  $("b-rehearse").addEventListener("click", toggleRehearsal);
  on("window-hidden", () => { cancelPreview(); player.stop(); });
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
    if (!S.project) return;
    const p = await guard(api.setProjectLanguage(S.project.dir, (e.target as HTMLSelectElement).value));
    if (p && p.dir === S.project?.dir && p.dir === S.state?.project_dir) {
      S.project.language = p.language;
      toast("Мову проєкту змінено", "ok");
    } else drawPrompter();
  });
  $("st-style").addEventListener("change", async (e) => {
    const sid = (e.target as HTMLSelectElement).value;
    if (!S.project) return;
    const p = await guard(api.setProjectStyle(S.project.dir, sid));
    if (p && p.dir === S.project?.dir && p.dir === S.state?.project_dir) {
      S.project = p;
      syncStyle();
      applyStyleTheme(S.style);
      drawAll();
      toast(`Стиль проєкту змінено на «${S.style?.name ?? sid}»`, "ok");
    } else drawPrompter();
  });
  $("b-edit-phrase").addEventListener("click", () => (editingOpen ? closeEditor() : openEditor(false)));
  $("pe-cancel").addEventListener("click", closeEditor);
  $("pe-save").addEventListener("click", async () => {
    const ph = phrase();
    const dir = S.project?.dir;
    if (!editingOpen || !dir || ph?.idx !== editPhrase) return;
    const txt = ($("pe-text") as HTMLTextAreaElement).value.trim();
    if (!ph || !txt) return toast("Введи текст фрази");
    const inserted = editInsertMode;
    const saveButton = $<HTMLButtonElement>("pe-save");
    saveButton.disabled = true;
    const pr = inserted
      ? await guard(api.insertPhrase(dir, ph.idx, txt))
      : await guard(api.updatePhrase(dir, ph.idx, txt));
    saveButton.disabled = false;
    if (!pr || pr.dir !== S.state?.project_dir) return;
    S.project = pr;
    if (inserted) S.state = await api.state();
    closeEditor();
    drawAll();
    toast(inserted ? "Фразу додано" : "Фразу оновлено", "ok");
  });
  $("pe-add").addEventListener("click", () => openEditor(true));
  $("pe-del").addEventListener("click", async () => {
    const ph = phrase();
    if (!S.project || !ph) return;
    const dir = S.project.dir;
    if (!await ask("Фраза зникне зі сценарію й експорту. Текст і дублі можна буде повернути через «Архів фраз» біля пошуку.", { title: "Перенести фразу в архів?", okLabel: "В архів", cancelLabel: "Скасувати" })) return;
    player.stop();
    const pr = await guard(api.archivePhrase(dir, ph.idx));
    if (!pr || pr.dir !== S.state?.project_dir) return;
    S.project = pr;
    S.state = await api.state();
    closeEditor();
    drawAll();
    toggleFocus(false);
    toast("Фразу з дублями перенесено в архів", "ok");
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
    if (p && countdownTimer == null) player.sampleTts(p.text, S.style, S.project?.language ?? S.settings.language, S.settings);
  });
  $("b-sample-ref").addEventListener("click", () => {
    const p = phrase();
    if (p && S.style && countdownTimer == null) player.sampleRef(S.style, p.est_sec);
  });
  $("b-export").addEventListener("click", () => {
    cancelPreview();
    openExport(result => {
      lastExport = result;
      if (S.project) {
        S.project.final_file = "final.wav";
        S.project.final_srt = !!result.srt_path;
      }
      drawFinal();
    });
  });
  player.onVoices(drawPrompter);
  drawKeys();
  drawAll();
  return {
    toggleRec, toggleFocus, toggleRehearsal, cancelPreview, escapePreview,
    search() { toggleFocus(false); map.search(); },
    show() { drawOnboard(true); prompter.fit(); drawTimeline(true); },
    leave() {
      toggleFocus(false);
      cancelPreview();
      player.stop();
      if (!S.project) void guard(api.micOff());
    },
  };
}
