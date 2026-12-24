// What the main window knows, in one place. Views read it and call `refresh` after changing it.
import { api, type Project, type SessionState, type Settings, type Style } from "./api";
export { bestTake } from "./api";

export const S = {
  settings: null as unknown as Settings,
  styles: [] as Style[],
  project: null as Project | null,
  state: null as SessionState | null,
  /** the style of the open project (or the default one) */
  style: null as Style | null,
  /** session seconds, from the meter stream */
  clock: 0,
  hasDraft: false,
};

type Listener = () => void;
const listeners: Record<string, Listener[]> = {};

/** Topics: "project" (opened, takes changed), "state" (session), "settings", "styles". */
export function listen(topic: string, fn: Listener) {
  (listeners[topic] ??= []).push(fn);
}

export function refresh(topic: string) {
  listeners[topic]?.forEach((fn) => fn());
}

export function styleOf(id: string | undefined): Style | null {
  return S.styles.find((s) => s.id === id) ?? null;
}

export function syncStyle() {
  const preferred = S.project ? S.project.style_id : S.settings.style_id;
  S.style = styleOf(preferred) ?? styleOf("natural-voice") ?? S.styles[0] ?? null;
}

/** Serialize writes so quick toggles never race an older settings snapshot. */
let pending = Promise.resolve();
export function saveSettings(patch: Partial<Settings>) {
  const write = pending.then(async () => {
    const next = { ...S.settings, ...patch };
    try {
      await api.saveSettings(next, patch.prompter != null);
    } catch (error) {
      // Device/hotkey errors can occur after persistence. Restore the actual state.
      S.settings = await api.settings().catch(() => S.settings);
      refresh("settings");
      throw error;
    }
  });
  pending = write.catch(() => {});
  return write;
}

export function acceptsChanges() {
  return S.state?.mode === "idle" && !S.state.pending && !S.state.exporting;
}

export async function activateProject(project: Project | null) {
  const state = await api.state();
  // Two open requests can complete in either order. The native session
  // owns the current directory and must agree with the displayed script.
  if ((project?.dir ?? null) !== state.project_dir) return false;
  S.project = project;
  S.state = state;
  syncStyle();
  refresh("project");
  refresh("state");
  return true;
}

export function tolerance(): number {
  return (S.settings.rules.tempo_tolerance_pct ?? S.style?.tempo.tolerance_pct ?? 20) / 100;
}
