import "./app.css";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, on, type Project, type SessionState } from "./api";
import { $, esc, guessLang, hydrateIcons, initChrome, kbd, toast } from "./ui";
import { S, healLanguage, listen, refresh, syncStyle } from "./store";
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

function nav(view: string) {
  if (current !== view) views[current]?.leave?.();
  current = view;
  document.querySelectorAll<HTMLElement>(".rail-btn").forEach((b) => b.classList.toggle("is-active", b.dataset.view === view));
  document.querySelectorAll(".view").forEach((v) => v.classList.toggle("is-active", v.id === `view-${view}`));
  views[view]?.show?.();
  assistant?.onViewChange();
}
document.querySelectorAll<HTMLElement>(".rail-btn").forEach((b) => b.addEventListener("click", () => nav(b.dataset.view!)));

function drawTitle() {
  const p = S.project;
  $("tb-project").innerHTML = p ? `<b>${esc(p.name)}</b> · ${esc(S.style?.name ?? "")}` : "";
  const ready = !!S.state?.ready;
  $("pill-engine").classList.toggle("on", ready);
  $("pill-engine-text").textContent = ready ? S.state!.engine : "Розпізнавання не налаштоване";
  const mic = S.state?.device;
  $("pill-mic").classList.toggle("on", !!mic);
  $("pill-mic-text").textContent = mic ?? "Мікрофон вимкнено";
}
$("pill-engine").addEventListener("click", () => nav("models"));
$("pill-mic").addEventListener("click", () => nav("settings"));

let stageCtrl: ReturnType<typeof initStage> | null = null;

function toggleShortcuts(open?: boolean) {
  const modal = $("hk-modal");
  const show = open ?? modal.hidden;
  if (show && S.settings) {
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
      ["Ця довідка", "?"],
    ];
    const render = (rows: [string, string][]) =>
      rows
        .map(([label, combo]) => `<div class="hk-row"><span>${esc(label)}</span><span>${combo === "ArrowRight / ArrowLeft" ? `${kbd("ArrowRight")} ${kbd("ArrowLeft")}` : combo === "?" ? "<kbd>?</kbd>" : kbd(combo) || "—"}</span></div>`)
        .join("");
    $("hk-global").innerHTML = render(gRows);
    $("hk-local").innerHTML = render(lRows);
  }
  modal.hidden = !show;
}

$("pill-help").addEventListener("click", () => toggleShortcuts());
$("hk-close").addEventListener("click", () => toggleShortcuts(false));
$("hk-modal").addEventListener("click", (e) => {
  if (e.target === $("hk-modal")) toggleShortcuts(false);
});

// keys inside the window (the global shortcuts work everywhere; these are for the focused stage)
document.addEventListener("keydown", (e) => {
  const t = e.target as HTMLElement;
  if (e.key === "Escape" && !$("hk-modal").hidden) {
    e.preventDefault();
    toggleShortcuts(false);
    return;
  }
  if (t.closest("input, textarea, select, [contenteditable], .hk-input")) return;
  if (e.key === "?" && !e.ctrlKey && !e.altKey && !e.metaKey) {
    e.preventDefault();
    toggleShortcuts();
    return;
  }
  if (!$("hk-modal").hidden || current !== "stage" || e.ctrlKey || e.altKey || e.metaKey) return;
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
  await healLanguage(guessLang);

  stageCtrl = initStage(nav);
  views.stage = {};
  const script = initScript(nav);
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
  on<SessionState>("state", (s) => {
    S.state = s;
    refresh("state");
  });
  on<Project>("project-updated", (p) => {
    S.project = p;
    syncStyle();
    refresh("project");
  });
  on<string>("info", (msg) => toast(msg, "info", 5000));
  drawTitle();

  // the microphone is live only while the window is in front with a project open
  if ("__TAURI_INTERNALS__" in window) {
    getCurrentWindow().onFocusChanged(({ payload }) => {
      if (payload && S.project && !S.state?.device) api.micOn().catch(() => {});
    });
  }

  const info = await api.appInfo().catch(() => null);
  if (info) $("rail-ver").textContent = `v${info.version}`;
})();
