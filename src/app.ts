import "./app.css";
import { api, isTauri, on, type Project, type SessionState, type Settings } from "./api";
import { $, esc, guard, hydrateIcons, icon, initChrome, kbd, toast } from "./ui";
import { S, listen, refresh, syncStyle } from "./store";
import { applyStyleTheme } from "./theme";
import { initAssistant } from "./assistant";
import { initStage } from "./views/stage";
import { initScript } from "./views/script";
import { initProjects } from "./views/projects";
import { initStyles } from "./views/styles";
import { initEngines } from "./views/engines";
import { initSettings } from "./views/settings";

hydrateIcons();
initChrome();

type View = { show?: () => void; leave?: () => void };
const views: Record<string, View> = {};
let current = "stage";

let assistant: ReturnType<typeof initAssistant> | null = null;

const titles: Record<string, string> = { stage: "Студія", projects: "Проєкти", script: "Новий проєкт", styles: "Стилі зачитки", models: "Розпізнавання", settings: "Налаштування" };

function nav(view: string) {
  if (!views[view]) return;
  $("view-title").textContent = titles[view];
  if (current !== view) views[current]?.leave?.();
  current = view;
  document.querySelectorAll<HTMLElement>(".rail-btn").forEach((b) => {
    b.classList.toggle("is-active", b.dataset.view === view);
    if (b.dataset.view === view) b.setAttribute("aria-current", "page");
    else b.removeAttribute("aria-current");
  });
  document.querySelectorAll(".view").forEach((v) => v.classList.toggle("is-active", v.id === `view-${view}`));
  drawTitle();
  views[view]?.show?.();
  assistant?.onViewChange();
}
document.querySelectorAll<HTMLElement>(".rail-btn").forEach((b) => b.addEventListener("click", () => nav(b.dataset.view!)));

function drawTitle() {
  const p = S.project;
  const project = $("tb-project");
  project.setAttribute("aria-label", p ? p.name + " · Перейти до проєктів" : "Проєкти");
  project.hidden = !p || current !== "stage";
  project.innerHTML = p ? `${icon("chevron-right")}<b>${esc(p.name)}</b>` : "";
  const ready = !!S.state?.ready;
  $("pill-engine").classList.toggle("on", ready);
  $("pill-engine-text").textContent = S.state?.loading_model ? "Завантаження…" : ready ? S.state!.engine : "Налаштувати модель";
  $("pill-engine").title = $("pill-engine-text").textContent;
  const mic = S.state?.device;
  $("pill-mic").classList.toggle("on", !!mic);
  $("pill-mic-text").textContent = mic ?? "Мікрофон";
  $("pill-mic").title = mic ?? "Мікрофон вимкнено · Налаштувати";
}
$("pill-engine").addEventListener("click", () => nav("models"));
$("pill-mic").addEventListener("click", () => nav("settings"));

$("tb-project").addEventListener("click", () => nav("projects"));
$("rail-rec").addEventListener("click", () => nav("stage"));
function setRail(compact: boolean) {
  document.body.classList.toggle("compact", compact);
  const el = $("rail-toggle");
  el.setAttribute("aria-expanded", String(!compact));
  el.title = compact ? "Розгорнути меню" : "Згорнути меню";
  el.setAttribute("aria-label", el.title);
}
const narrow = matchMedia("(max-width: 1050px)");
function updateRail() {
  const preferred = localStorage.getItem("voxtake.compact");
  setRail(preferred === "1" || (preferred !== "0" && narrow.matches));
}
updateRail();
narrow.addEventListener("change", updateRail);
$("rail-toggle").addEventListener("click", () => {
  const compact = !document.body.classList.contains("compact");
  setRail(compact);
  localStorage.setItem("voxtake.compact", compact ? "1" : "0");
});

let stageCtrl: ReturnType<typeof initStage> | null = null;

function toggleShortcuts(open?: boolean) {
  const modal = $<HTMLDialogElement>("hk-modal");
  const show = open ?? !modal.open;
  if (show && S.settings) {
    stageCtrl?.cancelPreview();
    const hk = S.settings.hotkeys;
    const gRows: [string, string][] = [
      ["Старт / стоп запису", hk.start_stop],
      ["Пауза", hk.pause],
      ["Відкат на початок фрази", hk.rollback],
      ["Наступна фраза", hk.next],
      ["Попередня фраза", hk.prev],
      ["Цей дубль хороший", hk.good],
    ];
    const lRows: [string, string][] = [
      ["Старт / стоп запису", "Space"],
      ["Пауза", "P"],
      ["Відкат фрази", "Backspace"],
      ["Наступна / попередня", "ArrowRight / ArrowLeft"],
      ["Цей дубль хороший", "Enter"],
      ["Режим фокуса", "F"],
      ["Репетиція без запису", "R"],
      ["Пошук у сценарії", "Ctrl+F"],
      ["Ця довідка", "?"],
    ];
    const render = (rows: [string, string][]) =>
      rows
        .map(([label, combo]) => `<div class="hk-row"><span>${esc(label)}</span><span>${combo === "ArrowRight / ArrowLeft" ? `${kbd("ArrowRight")} ${kbd("ArrowLeft")}` : combo === "?" ? "<kbd>?</kbd>" : kbd(combo) || "—"}</span></div>`)
        .join("");
    $("hk-global").innerHTML = render(gRows);
    $("hk-local").innerHTML = render(lRows);
  }
  if (show) modal.showModal();
  else modal.close();
}

$("pill-help").addEventListener("click", () => toggleShortcuts());
$("hk-close").addEventListener("click", () => toggleShortcuts(false));
$("hk-modal").addEventListener("click", (e) => {
  if (e.target === $("hk-modal")) toggleShortcuts(false);
});

// keys inside the window (the global shortcuts work everywhere; these are for the focused stage)
document.addEventListener("keydown", (e) => {
  const t = e.target as HTMLElement;
  if (e.defaultPrevented || e.repeat || e.isComposing || document.querySelector("dialog[open]:not(#hk-modal)")) return;
  if (e.key === "Escape" && $<HTMLDialogElement>("hk-modal").open) {
    e.preventDefault();
    toggleShortcuts(false);
    return;
  }
  if (e.key === "Escape" && current === "stage" && stageCtrl?.escapePreview()) {
    e.preventDefault();
    return;
  }
  if (t.closest("input, textarea, select, [contenteditable], .hk-input")) return;
  if (e.key === "?" && !e.ctrlKey && !e.altKey && !e.metaKey) {
    e.preventDefault();
    toggleShortcuts();
    return;
  }
  if ($<HTMLDialogElement>("hk-modal").open || current !== "stage" || !S.project) return;
  if ((e.ctrlKey || e.metaKey) && e.code === "KeyF") {
    e.preventDefault();
    stageCtrl?.search();
    return;
  }
  if (e.ctrlKey || e.altKey || e.metaKey || e.shiftKey) return;
  if (e.code === "KeyR") {
    e.preventDefault();
    stageCtrl?.toggleRehearsal();
    return;
  }
  if (e.code === "KeyF" || (e.key === "Escape" && document.body.classList.contains("focus-mode"))) {
    e.preventDefault();
    stageCtrl?.toggleFocus();
    return;
  }
  const act = ({ Space: "toggle", ArrowRight: "next", ArrowLeft: "prev", Backspace: "rollback", Enter: "good", KeyP: "pause" } as Record<string, string>)[e.code];
  if (!act || !S.project) return;
  if (t.closest("button") && (e.code === "Space" || e.code === "Enter")) return; // a focused button keeps its own click
  e.preventDefault();
  if (act === "toggle" && stageCtrl) stageCtrl.toggleRec();
  else api.action(act).catch((err) => toast(String(err)));
});

(async () => {
  S.settings = await api.settings();
  S.styles = await api.styles();
  S.state = await api.state();
  S.project = await api.current();
  syncStyle();
  applyStyleTheme(S.style);
  await on<Settings>("settings-changed", (settings) => {
    S.settings = settings;
    refresh("settings");
  });

  const draft = await guard(api.loadDraft());
  S.hasDraft = !!draft;
  stageCtrl = initStage(nav);
  views.stage = stageCtrl;
  const script = initScript(nav, draft);
  views.script = script;
  views.projects = initProjects(nav);
  views.styles = initStyles(() => script.fillStyles());
  views.models = initEngines();
  views.settings = initSettings();
  assistant = initAssistant(nav, () => current);

  listen("state", drawTitle);
  listen("project", () => { applyStyleTheme(S.style); drawTitle(); });
  listen("styles", () => { syncStyle(); applyStyleTheme(S.style); drawTitle(); });
  listen("settings", () => { syncStyle(); applyStyleTheme(S.style); });
  await on<SessionState>("state", (s) => {
    S.state = s;
    refresh("state");
  });
  await on<Project>("project-updated", (p) => {
    if (p.dir !== S.state?.project_dir) return;
    S.project = p;
    syncStyle();
    refresh("project");
  });
  on<string>("info", (msg) => toast(msg, "info", 5000));
  // A fast model load may have finished between the first read and registration.
  S.state = await api.state();
  refresh("state");
  on("focus-stage", () => nav("stage"));
  drawTitle();

  const info = await api.appInfo().catch(() => null);
  if (info) {
    $("rail-ver").textContent = `VoxTake ${info.version}${info.portable ? " · Portable" : isTauri ? "" : " · Демо"}`;
    for (const message of info.startup_errors ?? []) toast(message, "bad", 15000);
  }
})().catch((err) => {
  toast(`Не вдалося запустити студію. ${String(err)}`, "bad", 20000);
  const retry = document.createElement("button");
  retry.className = "btn btn-solid retry";
  retry.textContent = "Повторити запуск";
  retry.onclick = () => location.reload();
  $("view-stage").append(retry);
});
