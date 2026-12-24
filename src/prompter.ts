import "./app.css";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, isTauri, on, type Meter, type Progress, type Project, type Rollback, type SessionState, type Settings, type Style, type TakeMeta } from "./api";
import { hydrateIcons, icon } from "./ui";
import { VoiceRibbon } from "./visual";
import { PrompterView } from "./prompterview";
import { applyStyleTheme } from "./theme";

hydrateIcons();
const $ = (id: string) => document.getElementById(id)!;
const ribbon = new VoiceRibbon($("pr-canvas") as HTMLCanvasElement);
const view = new PrompterView($("pr-text"), (i) => action("goto", i));

let project: Project | null = null;
let state: SessionState | null = null;
let style: Style | null = null;
let settings: Settings | null = null;
let shown = -1;
let projectDir: string | null = null;

let loadId = 0;
let loading = false;
let appearanceQueue = Promise.resolve();
let pendingAppearance = 0;

function action(name: string, idx?: number) {
  void api.action(name, idx).catch(e => reason(String(e)));
}
$("pr-close").addEventListener("click", () => { if (isTauri) getCurrentWindow().hide(); else window.close(); });
$("pr-rec").addEventListener("click", () => action("toggle"));
$("pr-prev").addEventListener("click", () => action("prev"));
$("pr-next").addEventListener("click", () => action("next"));

function savePrompter(patch: Partial<Settings["prompter"]>) {
  if (!settings) return;
  const value = { ...settings.prompter, ...patch };
  settings = { ...settings, prompter: value };
  applyAppearance();
  ++pendingAppearance;
  appearanceQueue = appearanceQueue.then(() => api.savePrompter(value)).catch(async e => {
    reason(String(e));
    if (pendingAppearance === 1) settings = await api.settings().catch(() => settings);
  }).finally(() => { --pendingAppearance; applyAppearance(); view.fit(); });
}

$("pr-font-down").addEventListener("click", () => {
  const cur = settings?.prompter.font_scale ?? 1;
  savePrompter({ font_scale: Math.max(0.6, Math.round((cur - 0.1) * 100) / 100) });
});
$("pr-font-up").addEventListener("click", () => {
  const cur = settings?.prompter.font_scale ?? 1;
  savePrompter({ font_scale: Math.min(1.8, Math.round((cur + 0.1) * 100) / 100) });
});
$("pr-mirror").addEventListener("click", () => {
  savePrompter({ mirror: !(settings?.prompter.mirror ?? false) });
});

const phrase = () => (project && state ? project.phrases[state.phrase] ?? null : null);

function applyAppearance() {
  const pr = $("pr");
  const p = settings?.prompter ?? { font_scale: 1, opacity: 0.88, mirror: false };
  pr.style.setProperty("--pr-alpha", String(p.opacity ?? 0.88));
  pr.style.setProperty("--pr-font", String(p.font_scale ?? 1));
  pr.classList.toggle("is-mirror", !!p.mirror);
  $("pr-mirror").classList.toggle("is-on", !!p.mirror);
  $("pr-mirror").setAttribute("aria-pressed", String(!!p.mirror));
  ($("pr-font-down") as HTMLButtonElement).disabled = p.font_scale <= 0.6;
  ($("pr-font-up") as HTMLButtonElement).disabled = p.font_scale >= 1.8;
}

function render() {
  const rec = state?.mode === "recording";
  $("pr").classList.toggle("is-rec", rec);
  ribbon.setHot(rec);
  $("pr-air-label").textContent = rec ? "В ефірі" : state?.mode === "paused" ? "Пауза" : "Тиша";
  const active = rec || state?.mode === "paused";
  $("pr-rec").innerHTML = icon(active ? "square" : "mic");
  $("pr-rec").title = active ? "Зупинити запис" : "Почати запис";
  $("pr-rec").setAttribute("aria-label", $("pr-rec").title);
  ($("pr-rec") as HTMLButtonElement).disabled = !project || !!state?.exporting || (!active && !!state?.pending);
  ($("pr-prev") as HTMLButtonElement).disabled = !project || !state?.phrase;
  ($("pr-next") as HTMLButtonElement).disabled = !project || (state?.phrase ?? 0) >= project.phrases.length - 1;
  applyAppearance();
  view.render(project, state?.phrase ?? 0, settings?.karaoke_view ?? "teleprompter", "Відкрий проєкт у головному вікні");
  shown = state?.phrase ?? -1;
  $("pr-count").textContent = project && state ? `${state.phrase + 1} / ${project.phrases.length}` : "";
}

function reason(text: string) {
  const r = $("pr-reason");
  r.textContent = text;
  r.classList.add("show");
  clearTimeout((r as any)._h);
  (r as any)._h = setTimeout(() => r.classList.remove("show"), 3200);
}

on<Meter>("meter", (m) => {
  ribbon.push(m.db);
  const p = phrase();
  if (p && state?.mode === "recording" && state.take_started != null && style) view.setRunner(p, m.t - state.take_started, style.tempo.syllables_per_sec);
});

on<Progress>("progress", (p) => {
  view.setMatched(p.phrase, p.matched);
  if (p.rate != null && style) {
    const t = style.tempo.syllables_per_sec;
    const tol = (settings?.rules.tempo_tolerance_pct ?? style.tempo.tolerance_pct) / 100;
    const el = $("pr-tempo");
    el.textContent = `${p.rate.toFixed(1)} скл/с`;
    el.className = `pr-tempo ${p.rate > t * (1 + tol) ? "fast" : p.rate < t * (1 - tol) ? "slow" : "ok"}`;
  }
});

on<SessionState>("state", async (s) => {
  const other = s.project_dir !== projectDir || s.phrases !== (project?.phrases.length ?? 0);
  const changed = s.phrase !== shown || s.mode !== state?.mode || s.pending !== state?.pending || s.exporting !== state?.exporting;
  if (s.mode !== "recording" || s.take_started !== state?.take_started || s.phrase !== shown) {
    view.reset();
    $("pr-tempo").textContent = "";
  }
  state = s;
  if (other && !loading) await load();
  else if (!other && changed) render();
  else if (s.take_started == null) view.clearRunner();
});

on<Settings>("settings-changed", (s) => {
  const viewChanged = s.karaoke_view !== settings?.karaoke_view;
  settings = pendingAppearance && settings ? { ...s, prompter: settings.prompter } : s;
  applyAppearance();
  view.fit();
  if (viewChanged) render();
});

on<Style>("style-changed", (s) => {
  if (style?.id === s.id || project?.style_id === s.id) {
    style = s;
    applyStyleTheme(style);
  }
});

on<Project>("project-updated", async (p) => {
  if (state && state.project_dir !== p.dir) return;
  const styleChanged = project?.style_id !== p.style_id;
  project = p;
  projectDir = p.dir;
  if (styleChanged) {
    const styles = await api.styles();
    if (project?.style_id !== p.style_id) return;
    style = styles.find((x) => x.id === p.style_id) ?? null;
    applyStyleTheme(style);
  }
  render();
});

on<TakeMeta>("take", (t) => {
  $("pr-score").textContent = String(t.verdict.score);
  $("pr-score").style.color = t.good ? "var(--good)" : "var(--bad)";
});

on<Rollback>("rollback", (r) => {
  reason(r.manual ? "Відкат: читай фразу ще раз" : `Ще раз: ${r.reasons.join(" · ")}`);
  view.reset();
  view.flashBack();
});

async function load() {
  const request = ++loadId;
  loading = true;
  try {
    const [current, opts, session, styles] = await Promise.all([api.current(), api.settings(), api.state(), api.styles()]);
    if (request !== loadId) return;
    if (projectDir !== session.project_dir) {
      view.reset();
      $("pr-score").textContent = "";
      $("pr-tempo").textContent = "";
    }
    project = current;
    if (!pendingAppearance) settings = opts;
    state = session;
    projectDir = current?.dir ?? null;
    style = styles.find((x) => x.id === project?.style_id) ?? null;
    applyStyleTheme(style);
    render();
  } catch (e) {
    if (request === loadId) reason(String(e));
  } finally {
    if (request === loadId) loading = false;
  }
}

load();
// the project or the view mode may have changed while the prompter was hidden
if (isTauri) getCurrentWindow().onFocusChanged(({ payload }) => { if (payload) load(); });
document.addEventListener("visibilitychange", () => { if (!document.hidden) load(); });
