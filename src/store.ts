// What the main window knows, in one place. Views read it and call `refresh` after changing it.
import { api, type Project, type SessionState, type Settings, type Style } from "./api";

export const S = {
  settings: null as unknown as Settings,
  styles: [] as Style[],
  project: null as Project | null,
  state: null as SessionState | null,
  /** the style of the open project (or the default one) */
  style: null as Style | null,
  /** session seconds, from the meter stream */
  clock: 0,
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
  S.style = styleOf(S.project?.style_id) ?? styleOf(S.settings.style_id) ?? S.styles[0] ?? null;
}

/** Save a change to the settings right away. */
export async function saveSettings(patch: Partial<Settings>) {
  const next = { ...S.settings, ...patch };
  try {
    // the backend stores the settings even when a shortcut then fails to register
    await api.saveSettings(next);
  } finally {
    S.settings = next;
    refresh("settings");
  }
}

/** A project whose language does not fit its text (an old one, made when the language came
 *  from the style) is put right when it opens. Returns the new language, or null. */
export async function healLanguage(guess: (text: string) => string | null): Promise<string | null> {
  const p = S.project;
  if (!p) return null;
  const g = guess(p.text);
  if (!g || g === p.language || p.language === "auto") return null;
  try {
    const fixed = await api.setProjectLanguage(g);
    p.language = fixed.language;
    return g;
  } catch {
    return null;
  }
}

export function tolerance(): number {
  return (S.settings.rules.tempo_tolerance_pct ?? S.style?.tempo.tolerance_pct ?? 20) / 100;
}

export function bestTake(p: Project, phrase: number) {
  const ts = p.takes.filter((t) => t.phrase === phrase && t.good);
  return ts.find((t) => t.forced) ?? ts.sort((a, b) => b.verdict.score - a.verdict.score)[0] ?? null;
}
