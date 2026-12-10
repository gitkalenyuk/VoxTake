import "./app.css";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { api, on, type Meter, type Progress, type Project, type Rollback, type SessionState, type Settings, type Style, type TakeMeta } from "./api";
import { hydrateIcons, icon } from "./ui";
import { VoiceRibbon } from "./visual";
import { PrompterView } from "./prompterview";
import { applyStyleTheme } from "./theme";

hydrateIcons();
const $ = (id: string) => document.getElementById(id)!;
const ribbon = new VoiceRibbon($("pr-canvas") as HTMLCanvasElement);
const view = new PrompterView($("pr-text"), (i) => api.action("goto", i).catch(() => {}));

let project: Project | null = null;
let state: SessionState | null = null;
let style: Style | null = null;
let settings: Settings | null = null;
let shown = -1;
let projectDir: string | null = null;

const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
$("pr-close").addEventListener("click", () => { if (isTauri) getCurrentWindow().hide(); });
$("pr-rec").addEventListener("click", () => api.action("toggle").catch(() => {}));
$("pr-prev").addEventListener("click", () => api.action("prev").catch(() => {}));
$("pr-next").addEventListener("click", () => api.action("next").catch(() => {}));

async function savePrompter(patch: Partial<Settings["prompter"]>) {
  if (!settings) return;
  settings = { ...settings, prompter: { ...settings.prompter, ...patch } };
  applyAppearance();
  await api.saveSettings(settings).catch(() => {});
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
}

function render() {
  const rec = state?.mode === "recording";
  $("pr").classList.toggle("is-rec", rec);
  ribbon.setHot(rec);
  $("pr-air-label").textContent = rec ? "В ефірі" : state?.mode === "paused" ? "Пауза" : "Тиша";
  $("pr-rec").innerHTML = icon(rec ? "square" : "mic");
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
  const other = s.project_dir !== projectDir || !project || s.phrases !== project.phrases.length;
  const changed = s.phrase !== shown || s.mode !== state?.mode;
  state = s;
  if (other) await load();
  else if (changed) render();
  else if (s.take_started == null) view.clearRunner();
});

on<Settings>("settings-changed", (s) => {
  const viewChanged = s.karaoke_view !== settings?.karaoke_view;
  settings = s;
  applyAppearance();
  if (viewChanged) render();
});

on<Style>("style-changed", (s) => {
  if (style?.id === s.id || project?.style_id === s.id) {
    style = s;
    applyStyleTheme(style);
  }
});

on<Project>("project-updated", async (p) => {
  const styleChanged = project?.style_id !== p.style_id;
  project = p;
  projectDir = p.dir;
  if (styleChanged) {
    const styles = await api.styles();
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
  view.flashBack();
});

async function load() {
  [project, settings, state] = await Promise.all([api.current(), api.settings(), api.state()]);
  projectDir = project?.dir ?? state?.project_dir ?? null;
  const styles = await api.styles();
  style = styles.find((x) => x.id === project?.style_id) ?? null;
  applyStyleTheme(style);
  render();
}

load();
// the project or the view mode may have changed while the prompter was hidden
if (isTauri) getCurrentWindow().onFocusChanged(({ payload }) => { if (payload) load(); });
document.addEventListener("visibilitychange", () => { if (!document.hidden) load(); });
