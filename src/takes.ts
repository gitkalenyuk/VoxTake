// The take editor: every phrase with all its takes. Listen, compare, choose what goes into the final.
import "./app.css";
import { ask } from "@tauri-apps/plugin-dialog";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, on, type Project, type SessionState, type TakeMeta, type TakePeaks } from "./api";
import { $, esc, fmtTime, guard, hydrateIcons, icon, initChrome, toast } from "./ui";
import { drawWave } from "./visual";
import * as player from "./player";

hydrateIcons();
initChrome();

let project: Project | null = null;
let projectDir: string | null = null;
let lastCovered = -1;
let filter = "all";
let searchQuery = "";
const SPEEDS = [1, 1.25, 1.5, 0.85];
let speedIdx = 0;
let playing = "";
let playingWhole = false;
let raf = 0;
const peaks = new Map<string, TakePeaks>();
const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

const best = (p: Project, phrase: number) => {
  const ts = p.takes.filter((t) => t.phrase === phrase && t.good);
  return ts.find((t) => t.forced) ?? [...ts].sort((a, b) => b.verdict.score - a.verdict.score)[0] ?? null;
};

function draw() {
  const p = project;
  ($("tk-export") as HTMLButtonElement).disabled = !p;
  ($("tk-final") as HTMLButtonElement).disabled = !p?.final_file;
  const badCount = p ? p.takes.filter((t) => !t.good).length : 0;
  const trashBtn = $("tk-trash") as HTMLButtonElement;
  trashBtn.disabled = !p || badCount === 0;
  trashBtn.querySelector("span:last-child")!.textContent = badCount ? `Очистити кошик (${badCount})` : "Кошик порожній";
  if (!p) {
    $("tk-title").textContent = "Немає проєкту";
    $("tk-sub").textContent = "Відкрий проєкт у головному вікні.";
    $("tk-list").innerHTML = "";
    return;
  }
  const bestList = p.phrases.map((x) => best(p, x.idx)).filter((x): x is TakeMeta => !!x);
  const covered = bestList.length;
  const avgScore = covered ? Math.round(bestList.reduce((s, t) => s + t.verdict.score, 0) / covered) : null;
  const estTotal = p.phrases.reduce((s, x) => s + x.est_sec, 0);
  $("tk-title").textContent = p.name;
  $("tk-sub").textContent = `${covered} з ${p.phrases.length} фраз готові · дублів: ${p.takes.length}${avgScore != null ? ` · середня оцінка ${avgScore}` : ""} · ≈ ${fmtTime(estTotal)}`;
  const q = searchQuery.trim().toLowerCase();
  const list = p.phrases.filter((ph) => {
    const ts = p.takes.filter((t) => t.phrase === ph.idx);
    if (filter === "todo" && best(p, ph.idx)) return false;
    if (filter === "multi" && ts.length <= 1) return false;
    if (q && !ph.text.toLowerCase().includes(q)) return false;
    return true;
  });
  $("tk-list").innerHTML = list.length
    ? list
        .map((ph) => {
          const b = best(p, ph.idx);
          const ts = p.takes.filter((t) => t.phrase === ph.idx).sort((x, y) => Number(y.good) - Number(x.good) || y.verdict.score - x.verdict.score);
          return `<section class="tk-phrase ${b ? "" : "missing"}">
            <div class="tk-ph-h">
              <span class="n">${String(ph.idx + 1).padStart(2, "0")}</span>
              <span class="txt">${esc(ph.text)}</span>
              <div class="tk-ph-acts">
                ${b ? "" : '<span class="tag accent">немає дубля</span>'}
                <button class="btn btn-sm btn-ghost" data-goto="${ph.idx}" title="Перейти до цієї фрази на сцені">${icon("mic")}На сцену</button>
              </div>
            </div>
            ${ts.length ? ts.map((t) => row(t, b?.id === t.id)).join("") : `<div class="tk-none">Цю фразу ще не читано.</div>`}
          </section>`;
        })
        .join("")
    : `<p class="empty">Тут порожньо: таких фраз немає.</p>`;

  document.querySelectorAll<HTMLElement>("[data-goto]").forEach((b) =>
    b.addEventListener("click", () => guard(api.focusStagePhrase(Number(b.dataset.goto)))),
  );

  document.querySelectorAll<HTMLElement>(".tk-take").forEach((el) => {
    const id = el.dataset.id!;
    const canvas = el.querySelector("canvas") as HTMLCanvasElement;
    const paint = (progress = -1) => {
      const liveCanvas = document.querySelector<HTMLCanvasElement>(`.tk-take[data-id="${id}"] canvas`) ?? canvas;
      const pk = peaks.get(id);
      if (pk) drawWave(liveCanvas, pk.peaks, pk.seconds, [pk.start, pk.end], pk.cuts, progress);
    };
    if (peaks.has(id)) paint();
    else api.takePeaks(id, 220).then((pk) => { peaks.set(id, pk); paint(); }).catch(() => {});
    const play = async (whole: boolean, startSec = 0) => {
      if (playing === id && startSec === 0 && whole === playingWhole) return player.stop();
      const bytes = await guard(api.takeAudio(id, whole));
      if (!bytes) return;
      playing = id;
      playingWhole = whole;
      const a = player.playBytes(bytes, "audio/wav", () => {
        playing = "";
        playingWhole = false;
        cancelAnimationFrame(raf);
        paint();
        setIcons();
      }, { rate: SPEEDS[speedIdx], startSec });
      const tick = () => {
        if (playing !== id) return;
        const pk = peaks.get(id);
        // the trimmed take plays from where the kept part begins
        paint(whole || !pk ? a.currentTime : pk.start + a.currentTime);
        raf = requestAnimationFrame(tick);
      };
      tick();
      setIcons();
    };
    el.querySelector("[data-play]")!.addEventListener("click", () => play(false));
    canvas.addEventListener("click", (ev) => {
      const pk = peaks.get(id);
      const rect = canvas.getBoundingClientRect();
      const ratio = rect.width > 0 ? Math.max(0, Math.min(1, (ev.clientX - rect.left) / rect.width)) : 0;
      const sec = pk ? ratio * pk.seconds : 0;
      if (playing === id && playingWhole) {
        player.seek(sec);
      } else {
        play(true, sec);
      }
    });
    el.querySelector("[data-pick]")!.addEventListener("click", async (e) => {
      const good = (e.currentTarget as HTMLElement).dataset.pick === "1";
      const pr = await guard(api.setTakeGood(id, good));
      if (pr) { project = pr; draw(); }
    });
    el.querySelector("[data-del]")!.addEventListener("click", async () => {
      if (!(await ask("Видалити цей дубль з диска назавжди?", { title: "VoxTake", kind: "warning", okLabel: "Видалити", cancelLabel: "Скасувати" }))) return;
      const pr = await guard(api.deleteTake(id));
      if (pr) { project = pr; peaks.delete(id); draw(); }
    });
  });
}

function setIcons() {
  document.querySelectorAll<HTMLElement>("[data-play]").forEach((b) => (b.innerHTML = icon(b.closest<HTMLElement>(".tk-take")!.dataset.id === playing ? "square" : "play")));
  $("tk-final").querySelector(".ic-wrap, .ic")!.outerHTML = icon(playing === "final" ? "square" : "play");
}

function row(t: TakeMeta, chosen: boolean): string {
  const m = t.metrics;
  const pt = t.verdict.parts;
  const why = t.good ? `чув: ${t.heard}` : t.verdict.reasons.join(" · ");
  return `<div class="tk-take ${chosen ? "chosen" : ""} ${t.good ? "" : "trash"}" data-id="${t.id}">
    <span class="sc" title="слова ${pt.words} · темп ${pt.tempo} · інтонація ${pt.intonation} · чистота ${pt.fluency}">${t.verdict.score}</span>
    <canvas class="tk-wave" title="Клацни, щоб почути весь запис дубля"></canvas>
    <div class="tk-info">
      <div class="l1">${t.id}${chosen ? '<span class="tag good">у фінал</span>' : ""}${t.forced ? '<span class="tag">обрано вручну</span>' : ""}${t.good ? "" : '<span class="tag accent">кошик</span>'}
        <span>${m.rate.toFixed(1)} скл/с</span><span>${m.range_st.toFixed(0)} пт</span><span>${(m.speech_end - m.speech_start).toFixed(1)} с</span>${m.repeats ? `<span>повторів: ${m.repeats}</span>` : ""}</div>
      <div class="tk-parts"><span>слова ${pt.words}</span><span>темп ${pt.tempo}</span><span>інтон. ${pt.intonation}</span><span>чистота ${pt.fluency}</span></div>
      <div class="l2" title="${esc(why)}">${esc(why)}</div>
    </div>
    <div class="tk-acts">
      <button class="btn btn-icon" data-play title="Послухати так, як піде у фінал" aria-label="Послухати дубль">${icon(playing === t.id ? "square" : "play")}</button>
      <button class="btn btn-sm ${chosen ? "is-on" : ""}" data-pick="${chosen ? 0 : 1}">${chosen ? "Прибрати" : "У фінал"}</button>
      <button class="btn btn-ghost btn-icon btn-danger" data-del title="Видалити з диска" aria-label="Видалити дубль">${icon("trash-2")}</button>
    </div>
  </div>`;
}

document.querySelectorAll<HTMLElement>("#tk-filter button").forEach((b) =>
  b.addEventListener("click", () => {
    filter = b.dataset.f!;
    document.querySelectorAll("#tk-filter button").forEach((x) => x.classList.toggle("is-active", x === b));
    draw();
  }),
);
$("tk-search").addEventListener("input", (e) => {
  searchQuery = (e.target as HTMLInputElement).value;
  draw();
});
$("tk-speed").addEventListener("click", () => {
  speedIdx = (speedIdx + 1) % SPEEDS.length;
  const r = SPEEDS[speedIdx];
  $("tk-speed").textContent = `${r}×`;
  player.setRate(r);
});

$("tk-trash").addEventListener("click", async () => {
  if (!project) return;
  const bad = project.takes.filter((t) => !t.good).length;
  if (!bad) return;
  if (!(await ask(`Видалити всі погані дублі з кошика (${bad}) з диска назавжди?`, { title: "VoxTake", kind: "warning", okLabel: "Видалити", cancelLabel: "Скасувати" }))) return;
  const res = await guard(api.emptyTrash());
  if (!res) return;
  const [pr, removed] = res;
  project = pr;
  peaks.clear();
  draw();
  toast(`Видалено з кошика: ${removed}`, "ok");
});

$("tk-final").addEventListener("click", async () => {
  if (playing === "final") return player.stop();
  const bytes = await guard(api.finalAudio());
  if (!bytes) return;
  playing = "final";
  playingWhole = true;
  player.playBytes(bytes, "audio/wav", () => { playing = ""; playingWhole = false; setIcons(); }, { rate: SPEEDS[speedIdx] });
  setIcons();
});

$("tk-export").addEventListener("click", async () => {
  const b = $("tk-export") as HTMLButtonElement;
  const label = b.querySelector("span:last-child")!;
  b.disabled = true;
  label.textContent = "Збираю…";
  const r = await guard(api.exportProject());
  b.disabled = false;
  label.textContent = "Зібрати final.wav";
  if (!r) return;
  const miss = r.missing.length ? ` · без дубля фраз: ${r.missing.length}` : "";
  const extra = [r.lufs != null ? `${r.lufs.toFixed(1)} LUFS` : "", r.srt_path ? "+ final.srt" : ""].filter(Boolean).join(" · ");
  toast(`final.wav готовий: ${fmtTime(r.seconds)}${extra ? ` (${extra})` : ""}${miss}`, "ok", 5500);
  await load();
});

async function load() {
  const next = await api.current();
  if (next?.dir !== projectDir) {
    peaks.clear();
    projectDir = next?.dir ?? null;
  }
  project = next;
  draw();
}

on<TakeMeta>("take", () => load());
on<Project>("project-updated", (p) => {
  if (p.dir !== projectDir) peaks.clear();
  project = p;
  projectDir = p.dir;
  draw();
});
on<SessionState>("state", (s) => {
  if (s.project_dir !== projectDir || (project?.phrases.length ?? 0) !== s.phrases || s.covered !== lastCovered) {
    lastCovered = s.covered;
    load();
  }
});
if (isTauri) getCurrentWindow().onFocusChanged(({ payload }) => { if (payload) load(); });
load();
