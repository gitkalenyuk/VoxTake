// Listen, compare, restore or choose the recordings that go into the final.
import "./app.css";
import { ask } from "./dialogs";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, eligible, isTauri, on, type Project, type SessionState, type Settings, type TakeMeta } from "./api";
import { $, esc, fmtTime, guard, hydrateIcons, icon, initChrome, toast } from "./ui";
import { S, acceptsChanges, bestTake, syncStyle } from "./store";
import { openExport } from "./views/export";
import { Waveforms } from "./waveforms";
import { cancelTrim, openTrim } from "./trim";
import { cancelRecovery, openRecovery } from "./recovery";
import * as player from "./player";

hydrateIcons();
initChrome();
const list = $("tk-list");
const waves = new Waveforms(list);
const speeds = [1, 1.25, 1.5, 0.85];
let visible = !isTauri;
let generation = 0;
let filter = "all";
let speedIdx = 0;
let playing = "";
let playingWhole = false;
let frame = 0;
let updateTimer = 0;
let changing = false;
let currentDir: string | null = null;

function drawControls() {
  const p = S.project;
  const writable = !!p && acceptsChanges() && !changing;
  const canPlay = S.state?.mode !== "recording" && !S.state?.exporting;
  const bad = p?.takes.filter(t => !t.good).length ?? 0;
  $<HTMLButtonElement>("tk-export").disabled = !writable || !p?.takes.some(eligible);
  $<HTMLButtonElement>("tk-recover").disabled = !writable;
  $<HTMLButtonElement>("tk-final").disabled = !canPlay || !p?.final_file;
  const trash = $<HTMLButtonElement>("tk-trash");
  trash.hidden = filter !== "trash";
  trash.disabled = !writable || !bad;
  trash.querySelector("span:last-child")!.textContent = bad ? `Очистити (${bad})` : "Кошик порожній";
  document.querySelector<HTMLElement>('[data-f="trash"]')!.textContent = bad ? `Кошик · ${bad}` : "Кошик";
  for (const b of list.querySelectorAll<HTMLButtonElement>("[data-change], [data-delete], [data-trim]")) b.disabled = !writable;
  for (const b of list.querySelectorAll<HTMLButtonElement>("[data-play]")) b.disabled = !canPlay;
}

function draw() {
  waves.reset();
  const p = S.project;
  if (!p) {
    $("tk-title").textContent = "Немає проєкту";
    $("tk-sub").textContent = "Відкрий проєкт у головному вікні.";
    list.innerHTML = "";
    drawControls();
    return;
  }
  const byPhrase = new Map<number, TakeMeta[]>();
  for (const t of p.takes) {
    if (!byPhrase.has(t.phrase)) byPhrase.set(t.phrase, []);
    byPhrase.get(t.phrase)!.push(t);
  }
  const q = $<HTMLInputElement>("tk-search").value.trim().toLowerCase();
  let total = 0, covered = 0, sum = 0, scored = 0;
  const sections: string[] = [];
  for (const ph of p.phrases) {
    const takes = byPhrase.get(ph.idx) ?? [];
    const best = bestTake({ takes }, ph.idx);
    if (best) {
      covered++;
      if (!best.recovered) { scored++; sum += best.verdict.score; }
    }
    total += ph.est_sec;
    if (filter === "todo" && best || filter === "multi" && takes.length < 2) continue;
    if (q && !ph.text.toLowerCase().includes(q) && !takes.some(t => t.heard?.toLowerCase().includes(q))) continue;
    const rows = filter === "trash" ? takes.filter(t => !t.good) : takes;
    if (filter === "trash" && !rows.length) continue;
    rows.sort((a, b) => Number(b.id === best?.id) - Number(a.id === best?.id)
      || Number(b.good) - Number(a.good) || b.verdict.score - a.verdict.score);
    sections.push(`<section class="tk-phrase ${best ? "" : "missing"}" data-phrase="${ph.idx}" tabindex="-1">
      <div class="tk-ph-h">
        <span class="n">${String(ph.idx + 1).padStart(2, "0")}</span>
        <span class="txt">${esc(ph.text)}</span>
        <div class="tk-ph-acts">
          ${best ? "" : '<span class="tag accent">до запису</span>'}
          <button class="btn btn-sm btn-ghost" data-goto="${ph.idx}" title="Перейти до фрази у студії">${icon("mic")}У студію</button>
        </div>
      </div>
      ${rows.length ? rows.map(t => row(t, best?.id === t.id)).join("") : '<div class="tk-none">Для цієї фрази ще немає дублів.</div>'}
    </section>`);
  }
  $("tk-title").textContent = p.name;
  $("tk-sub").textContent = `Готово ${covered} з ${p.phrases.length} фраз · Дублів ${p.takes.length}${scored ? ` · Середня оцінка ${Math.round(sum / scored)}` : ""} · ≈ ${fmtTime(total)}`;
  const retention = S.settings.trash_days ? `Строк зберігання у кошику — ${S.settings.trash_days} дн.` : "Автоочищення вимкнено.";
  const notice = filter === "trash" ? `<p class="tk-notice">${icon("info")}Дублі можна відновити. ${retention}</p>` : "";
  list.innerHTML = notice + (sections.join("") || `<p class="empty">${q ? "Збігів не знайдено" : filter === "trash" ? "Кошик порожній" : filter === "todo" ? "Усі фрази готові" : "Поки немає фраз із кількома дублями"}</p>`);
  waves.watch(list, p.dir);
  drawControls();
}

function row(t: TakeMeta, chosen: boolean) {
  const m = t.metrics;
  const pt = t.verdict.parts;
  const why = t.previous_text ? "Раніше було «" + t.previous_text + "»" : t.recovered
    ? `Відновлено з ${t.recovered.file} · ${t.recovered.start.toFixed(2)}–${t.recovered.end.toFixed(2)} с`
    : t.good ? (t.heard || "Без розшифровки") : t.verdict.reasons.join(" · ") || "Переміщено в кошик";
  const name = "Дубль " + (Number(t.id.split("-t")[1]) || t.id);
  if (t.missing) return `<div class="tk-take trash">
    <span class="sc">${icon("info")}</span><div class="tk-info" style="grid-column:2/-1">
    <div class="l1">${esc(name)} · Файл відсутній</div>
    <div class="l2">Поверни ${esc((t.good ? "takes/" : "trash/") + t.file)} у папку проєкту й відкрий його знову.</div></div></div>`;
  const primary = !t.good ? "Відновити" : t.forced ? "Автовибір" : chosen ? "У фіналі" : "У фінал";
  const title = !t.good ? "Повернути до списку вдалих дублів" : t.forced ? "Дозволити автоматичний вибір за оцінкою" : "Обрати цей дубль для фіналу";
  return `<div class="tk-take ${chosen ? "chosen" : ""} ${t.good ? "" : "trash"}" data-id="${esc(t.id)}">
    <span class="sc" title="${t.recovered ? "Відновлено без оцінки" : "Оцінка зі 100"}">${t.recovered ? icon("history") : t.verdict.score}</span>
    <canvas class="tk-wave" data-wave="${esc(t.id)}" tabindex="0" role="button" aria-label="Слухати оригінал дубля" title="Клацни на хвилі, щоб почути запис без обрізання"></canvas>
    <div class="tk-info">
      <div class="l1">${esc(name)}${t.forced ? '<span class="tag good">вручну</span>' : ""}${!t.good ? '<span class="tag accent">кошик</span>' : ""}${t.previous_text ? '<span class="tag accent">текст змінено</span>' : ""}
        ${t.recovered ? '<span class="tag accent">відновлено</span>' : `<span>${m.rate.toFixed(1)} скл/с</span><span>${m.range_st.toFixed(0)} пт</span>`}
        <span>${(t.edit ? t.edit.end - t.edit.start : m.speech_end - m.speech_start).toFixed(1)} с</span>${m.repeats ? `<span>повторів ${m.repeats}</span>` : ""}</div>
      <div class="tk-parts">${t.recovered ? "Без автоматичної оцінки" : `<span>слова ${pt.words}</span><span>темп ${pt.tempo}</span><span>інтон. ${pt.intonation}</span><span>чистота ${pt.fluency}</span>`}</div>
      <div class="l2" title="${esc(why)}">${esc(why)}</div>
    </div>
    <div class="tk-acts">
      <button class="btn btn-icon" data-play title="Дубль після обрізання" aria-label="Послухати дубль">${icon(playing === t.id ? "square" : "play")}</button>
      <button class="btn btn-icon ${t.edit ? "trimmed" : "btn-ghost"}" data-trim title="${t.edit ? "Межі задано вручну" : "Змінити межі дубля"}" aria-label="Змінити межі дубля">${icon("scissors")}</button>
      ${chosen && !t.forced ? '<span class="tk-chosen">У фіналі</span>' : `<button class="btn btn-sm" data-change="${t.good && !t.forced ? "choose" : "restore"}" title="${title}">${primary}</button>`}
      ${t.good ? `<button class="btn btn-ghost btn-icon" data-change="discard" title="У кошик" aria-label="Перемістити дубль у кошик">${icon("trash-2")}</button>`
        : `<button class="btn btn-ghost btn-icon btn-danger" data-delete title="Видалити назавжди" aria-label="Видалити дубль назавжди">${icon("eraser")}</button>`}
    </div>
  </div>`;
}

function setIcons() {
  for (const b of list.querySelectorAll<HTMLElement>("[data-play]")) {
    const active = b.closest<HTMLElement>(".tk-take")!.dataset.id === playing;
    b.innerHTML = icon(active ? "square" : "play");
    b.setAttribute("aria-label", active ? "Зупинити відтворення" : "Послухати дубль");
  }
  $("tk-final").querySelector(".ic-wrap, .ic")!.outerHTML = icon(playing === "final" ? "square" : "play");
}

async function play(id: string, whole = false, startSec?: number) {
  if (!S.project || S.state?.mode === "recording" || S.state?.exporting) return;
  if (playing === id && whole === playingWhole) {
    if (startSec === undefined) player.stop();
    else player.seek(startSec);
    return;
  }
  const dir = S.project.dir;
  const a = await player.playRequest(() => id === "final" ? api.finalAudio(dir) : api.takeAudio(dir, id, whole), "audio/wav", () => {
    playing = "";
    playingWhole = false;
    cancelAnimationFrame(frame);
    waves.paint(id);
    setIcons();
  }, { rate: speeds[speedIdx], startSec });
  if (!a) return;
  playing = id;
  playingWhole = whole;
  setIcons();
  let last = -Infinity;
  function paint(time: number) {
    if (playing !== id || !a) return;
    if (time - last >= 32) {
      waves.paint(id, a.currentTime, whole);
      last = time;
    }
    frame = requestAnimationFrame(paint);
  }
  if (id !== "final") frame = requestAnimationFrame(paint);
}

async function mutate(dir: string, change: () => Promise<Project>) {
  if (changing || S.project?.dir !== dir || !acceptsChanges()) return;
  changing = true;
  drawControls();
  player.stop();
  try {
    const updated = await change();
    if (updated.dir === S.state?.project_dir) setProject(updated);
  } catch (e) {
    toast(String(e));
    await load();
  } finally {
    changing = false;
    drawControls();
  }
}

list.addEventListener("keydown", e => {
  const canvas = (e.target as HTMLElement).closest<HTMLCanvasElement>("canvas[data-wave]");
  if (!canvas || ![" ", "Enter"].includes(e.key)) return;
  e.preventDefault();
  void play(canvas.dataset.wave!, true);
});
list.addEventListener("click", async e => {
  const dir = S.project?.dir;
  if (!dir) return;
  const control = (e.target as HTMLElement).closest<HTMLElement>("button,canvas");
  if (!control) return;
  if (control.dataset.goto !== undefined) {
    player.stop();
    return void guard(api.focusStagePhrase(dir, Number(control.dataset.goto)));
  }
  const id = control.closest<HTMLElement>(".tk-take")?.dataset.id;
  if (!id) return;
  if (control.hasAttribute("data-play")) return void play(id);
  if (control.hasAttribute("data-trim")) {
    const take = S.project?.takes.find(t => t.id === id);
    if (take && S.project) await openTrim(S.project, take, p => { waves.reset(true); setProject(p); });
    return;
  }
  if (control instanceof HTMLCanvasElement) {
    const rect = control.getBoundingClientRect();
    const ratio = Math.max(0, Math.min(1, (e.clientX - rect.left) / Math.max(1, rect.width)));
    return void play(id, true, ratio * waves.duration(id));
  }
  const action = control.dataset.change;
  if (action) return void mutate(dir, () => api.setTakeGood(dir, id, action !== "discard", action === "choose"));
  if (control.hasAttribute("data-delete") && await ask("Назавжди видалити цей дубль з диска?", { title: "Кошик", kind: "warning", okLabel: "Видалити", cancelLabel: "Скасувати" })) {
    await mutate(dir, () => api.deleteTake(dir, id));
  }
});

function applyFilter(value: string) {
  filter = value;
  for (const b of document.querySelectorAll<HTMLElement>("#tk-filter button")) {
    b.classList.toggle("is-active", b.dataset.f === filter);
    b.setAttribute("aria-pressed", String(b.dataset.f === filter));
  }
  list.scrollTop = 0;
}
applyFilter("all");
for (const b of document.querySelectorAll<HTMLElement>("#tk-filter button")) {
  b.addEventListener("click", () => { applyFilter(b.dataset.f!); draw(); });
}
$("tk-search").addEventListener("input", () => { list.scrollTop = 0; draw(); });
$("tk-speed").addEventListener("click", () => {
  speedIdx = (speedIdx + 1) % speeds.length;
  $("tk-speed").textContent = speeds[speedIdx] + "×";
  player.setRate(speeds[speedIdx]);
});
$("tk-trash").addEventListener("click", async () => {
  const p = S.project;
  if (!p) return;
  const bad = p.takes.filter(t => !t.good).length;
  if (!bad || !await ask(`Назавжди видалити всі дублі з кошика проєкту «${p.name}» (${bad})?`, { title: "Очистити кошик", kind: "warning", okLabel: "Видалити всі", cancelLabel: "Скасувати" })) return;
  await mutate(p.dir, async () => {
    const [updated, removed] = await api.emptyTrash(p.dir);
    waves.reset(true);
    toast(`Видалено з кошика ${removed} дублів`, "ok");
    return updated;
  });
});
$("tk-final").addEventListener("click", () => play("final", true));
$("tk-recover").addEventListener("click", () => {
  if (!S.project || changing) return;
  void openRecovery(S.project, (p, phrase) => {
    $<HTMLInputElement>("tk-search").value = "";
    applyFilter("all");
    waves.reset(true);
    setProject(p);
    const active = list.querySelector<HTMLElement>(`[data-phrase="${phrase}"]`);
    active?.scrollIntoView({ block:"nearest" });
    active?.focus({ preventScroll:true });
  });
});
$("tk-export").addEventListener("click", () => {
  player.stop();
  const dir = S.project?.dir;
  if (dir) openExport(() => void load(), idx => api.focusStagePhrase(dir, idx));
});
document.addEventListener("keydown", e => {
  if ($<HTMLDialogElement>("trim-dialog").open || $<HTMLDialogElement>("recover-dialog").open) return;
  if (e.key === "Escape" && !$<HTMLDialogElement>("export-dialog").open) player.stop();
  if (e.code === "KeyF" && (e.ctrlKey || e.metaKey) && !$<HTMLDialogElement>("export-dialog").open) {
    e.preventDefault();
    $<HTMLInputElement>("tk-search").select();
  }
});

function setProject(project: Project | null) {
  const dir = project?.dir ?? null;
  if (dir !== currentDir) {
    cancelTrim();
    cancelRecovery();
    player.stop();
    waves.reset(true);
    currentDir = dir;
    $<HTMLInputElement>("tk-search").value = "";
    applyFilter("all");
    $<HTMLDialogElement>("export-dialog").close();
  }
  S.project = project;
  syncStyle();
  draw();
}

async function load() {
  if (!visible) return;
  clearTimeout(updateTimer);
  const request = ++generation;
  try {
    const [project, settings, state, styles] = await Promise.all([api.current(), api.settings(), api.state(), api.styles()]);
    if (request !== generation || !visible) return;
    S.settings = settings;
    S.styles = styles;
    S.state = state;
    setProject(project);
  } catch (e) {
    if (generation === request) toast(String(e));
  }
}
function scheduleReload() {
  if (!visible) return;
  clearTimeout(updateTimer);
  updateTimer = window.setTimeout(load, 65);
}
on<TakeMeta>("take", scheduleReload);
on<Project>("project-updated", p => {
  if (!visible || !S.settings || p.dir !== S.state?.project_dir) return;
  ++generation;
  clearTimeout(updateTimer);
  setProject(p);
});
on<Settings>("settings-changed", settings => { S.settings = settings; });
on<SessionState>("state", state => {
  if (!visible) return;
  const previous = S.state;
  S.state = state;
  if (state.mode === "recording" || state.exporting || state.project_dir !== currentDir) {
    cancelTrim();
    cancelRecovery();
    player.stop();
  }
  if (state.project_dir !== currentDir || S.project?.phrases.length !== state.phrases || state.covered !== previous?.covered) scheduleReload();
  if (previous?.mode !== state.mode || previous?.pending !== state.pending || previous?.exporting !== state.exporting) drawControls();
});
if (isTauri) {
  const win = getCurrentWindow();
  win.onFocusChanged(({ payload }) => {
    if (payload) { visible = true; void load(); }
  });
  on("window-hidden", () => {
    cancelTrim();
    cancelRecovery();
    visible = false;
    generation++;
    player.stop();
    waves.reset(true);
    clearTimeout(updateTimer);
  });
  void win.isVisible().then(shown => { if (shown) { visible = true; void load(); } });
} else void load();
