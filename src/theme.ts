// Give each reading style its own waveform colours. The controls stay consistent.
import type { Style } from "./api";

export type StudioMood = "crimson" | "amber" | "emerald" | "coral";

const PALETTES: Record<StudioMood, [string, string]> = {
  crimson: ["#7361ed", "#b184f9"],
  amber: ["#b46c26", "#eca255"],
  coral: ["#d25f7f", "#fa9879"],
  emerald: ["#138f96", "#50c6a9"],
};

export function classifyMood(style: Style | null): StudioMood {
  if (!style) return "crimson";
  const key = `${style.id} ${style.name}`.toLowerCase();
  const rate = style.tempo?.syllables_per_sec ?? 5.5;

  if (/true-crime|dammer|дамер|crime|кримінал|horror|жах|noir|thriller|трилер|mystery|драм/.test(key)) {
    return "crimson";
  }
  if (/news|новин|doc|документ|science|наук|lecture|лекц|tech|тех|tutorial|урок|review|огляд|essay|есе|explainer|поясн/.test(key)) {
    return "emerald";
  }
  if (/ad-|реклам|promo|промо|trailer|трейлер|youtube|ютуб|energ|енерг|sport|спорт/.test(key) || rate >= 6.5) {
    return "coral";
  }
  if (/podcast|подкаст|audiobook|аудіокниг|calm|спокій|warm|тепл|story|істор|fairy|kids|казк|asmr|шепіт|bedtime|ніч/.test(key) || rate < 5.3) {
    return "amber";
  }
  return "crimson";
}

export function applyStyleTheme(style: Style | null, target: HTMLElement = document.documentElement): StudioMood {
  const mood = classifyMood(style);
  const [ink, tint] = PALETTES[mood];
  target.dataset.studioMood = mood;
  target.style.setProperty("--voice", ink);
  target.style.setProperty("--voice-end", tint);
  window.dispatchEvent(new Event("voxtake:theme"));
  return mood;
}
