// Dynamic studio atmosphere driven by the active reading style (pixel-locked palette shifts).
import type { Style } from "./api";

export type StudioMood = "crimson" | "amber" | "emerald" | "coral";

interface MoodPalette {
  accent: string;
  accentHi: string;
  accentSoft: string;
  glow: string;
  rgb: string;
  tint: string;
  cardGlow: string;
  selection: string;
}

const PALETTES: Record<StudioMood, MoodPalette> = {
  crimson: {
    accent: "#d11a33",
    accentHi: "#ff4a62",
    accentSoft: "rgba(209, 26, 51, 0.16)",
    glow: "rgba(224, 36, 62, 0.55)",
    rgb: "255, 74, 98",
    tint: "rgba(209, 26, 51, 0.14)",
    cardGlow: "#28070d",
    selection: "rgba(209, 26, 51, 0.45)",
  },
  amber: {
    accent: "#c97a16",
    accentHi: "#f5a623",
    accentSoft: "rgba(245, 166, 35, 0.16)",
    glow: "rgba(245, 166, 35, 0.48)",
    rgb: "245, 166, 35",
    tint: "rgba(217, 128, 22, 0.14)",
    cardGlow: "#271706",
    selection: "rgba(217, 128, 22, 0.42)",
  },
  emerald: {
    accent: "#1d9a6c",
    accentHi: "#34d399",
    accentSoft: "rgba(52, 211, 153, 0.15)",
    glow: "rgba(52, 211, 153, 0.45)",
    rgb: "52, 211, 153",
    tint: "rgba(29, 154, 108, 0.13)",
    cardGlow: "#072219",
    selection: "rgba(29, 154, 108, 0.4)",
  },
  coral: {
    accent: "#d94826",
    accentHi: "#ff6b4a",
    accentSoft: "rgba(255, 107, 74, 0.16)",
    glow: "rgba(255, 107, 74, 0.48)",
    rgb: "255, 107, 74",
    tint: "rgba(217, 72, 38, 0.14)",
    cardGlow: "#290e08",
    selection: "rgba(217, 72, 38, 0.42)",
  },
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
  const p = PALETTES[mood];
  target.dataset.studioMood = mood;
  target.style.setProperty("--accent", p.accent);
  target.style.setProperty("--accent-hi", p.accentHi);
  target.style.setProperty("--accent-soft", p.accentSoft);
  target.style.setProperty("--glow", p.glow);
  target.style.setProperty("--studio-accent-rgb", p.rgb);
  target.style.setProperty("--studio-tint", p.tint);
  target.style.setProperty("--studio-card-glow", p.cardGlow);
  target.style.setProperty("--studio-selection", p.selection);
  return mood;
}
