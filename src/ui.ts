// Small shared pieces of the interface: icons, toasts, formatting, window chrome.
import { getCurrentWindow } from "@tauri-apps/api/window";
import type { Phrase } from "./api";

const raw = import.meta.glob("../node_modules/lucide-static/icons/{panel-left,panel-right,archive,archive-restore,history,sun,moon,sliders-vertical,arrow-up-right,arrow-right,list-filter,list,expand,shrink,bookmark,bookmark-check,book-open,focus,radio,circle-play,circle-dashed,clock-3,file-volume,case-sensitive,mouse-pointer-click,scan,align-center,file-plus-2,mic,square,pause,play,rotate-ccw,chevron-left,chevron-right,check,audio-lines,file-text,folder,sliders-horizontal,cpu,settings,download,trash-2,folder-open,volume-2,x,minus,copy,picture-in-picture-2,layers,plus,upload,search,zap,cloud,hard-drive,keyboard,headphones,wand-sparkles,circle-check,circle-alert,info,undo-2,skip-forward,skip-back,thumbs-up,music,gauge,activity,timer,speech,ear,refresh-cw,external-link,scissors,audio-waveform,captions,ellipsis,pencil,save,library,flip-horizontal-2,subtitles,file-up,eraser,fast-forward,share,file-audio,check-check,volume-x,bell,bell-off,sparkles,circle-help,message-circle,globe,bot,chevron-down}.svg", {
  query: "?raw",
  import: "default",
  eager: true,
}) as Record<string, string>;

const ICONS: Record<string, string> = {};
for (const [path, svg] of Object.entries(raw)) {
  const name = path.split("/").pop()!.replace(".svg", "");
  ICONS[name] = svg.replace(/<!--[\s\S]*?-->/, "").replace(/\s(width|height)="24"/g, "").replace(/class="[^"]*"/, 'class="ic" aria-hidden="true"');
}

export const icon = (name: string) => ICONS[name] ?? "";

export const $ = <T extends HTMLElement = HTMLElement>(id: string) => document.getElementById(id) as T;

export function esc(s: string): string {
  return String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]!);
}

/** Replace every <i data-ic="name"> placeholder under `root` with its icon. */
export function hydrateIcons(root: ParentNode = document) {
  root.querySelectorAll<HTMLElement>("[data-ic]").forEach((el) => {
    el.innerHTML = icon(el.dataset.ic!);
    el.removeAttribute("data-ic");
    el.classList.add("ic-wrap");
  });
}

// ---------- toasts ----------
let host: HTMLElement | null = null;
export function toast(msg: string, kind: "ok" | "bad" | "info" = "bad", ms = 3600) {
  if (!host) {
    host = document.createElement("div");
    host.className = "toasts";
    host.setAttribute("role", "status");
    host.setAttribute("aria-live", "polite");
    document.body.appendChild(host);
  }
  const el = document.createElement("div");
  el.className = `toast ${kind}`;
  el.innerHTML = `${icon(kind === "ok" ? "circle-check" : kind === "info" ? "info" : "circle-alert")}<span>${esc(msg)}</span>`;
  host.appendChild(el);
  requestAnimationFrame(() => el.classList.add("in"));
  setTimeout(() => {
    el.classList.remove("in");
    setTimeout(() => el.remove(), 260);
  }, ms);
  while (host.children.length > 4) host.firstElementChild!.remove();
}

export async function guard<T>(p: Promise<T>): Promise<T | undefined> {
  try {
    return await p;
  } catch (e) {
    toast(String(e));
    return undefined;
  }
}

// ---------- formatting ----------
export function fmtTime(sec: number): string {
  if (!isFinite(sec)) return "—";
  const seconds = Math.max(0, Math.round(sec));
  const m = Math.floor(seconds / 60);
  const s = seconds % 60;
  return m ? `${m} хв ${String(s).padStart(2, "0")} с` : `${s} с`;
}

export function clock(sec: number): string {
  sec = Number.isFinite(sec) ? Math.max(0, Math.floor(sec)) : 0;
  const m = Math.floor(sec / 60);
  return `${String(m).padStart(2, "0")}:${String(Math.floor(sec % 60)).padStart(2, "0")}`;
}

/** "Ctrl+Alt+ArrowRight" -> keyboard chips */
export function kbd(combo: string): string {
  if (!combo) return "";
  const nice: Record<string, string> = { ArrowRight: "→", ArrowLeft: "←", ArrowUp: "↑", ArrowDown: "↓", Backspace: "⌫", Enter: "↵", Space: "Пробіл", Escape: "Esc", CommandOrControl: "Ctrl", Control: "Ctrl" };
  return combo.split("+").map((k) => `<kbd>${esc(nice[k] ?? k)}</kbd>`).join("");
}

/** The same as one small chip, for tight places. */
export function kbdOne(combo: string): string {
  if (!combo) return "";
  const nice: Record<string, string> = { ArrowRight: "→", ArrowLeft: "←", ArrowUp: "↑", ArrowDown: "↓", Backspace: "⌫", Enter: "↵", Space: "Пробіл", Escape: "Esc" };
  return `<kbd>${esc(combo.split("+").map((k) => nice[k] ?? k).join(" "))}</kbd>`;
}

/** A key event as a shortcut string the backend understands, or null while only modifiers are down. */
export function comboFromEvent(e: KeyboardEvent): string | null {
  const code = e.code;
  if (/^(Control|Alt|Shift|Meta|OS)/.test(code)) return null;
  let key = code;
  const m = /^Key([A-Z])$/.exec(code) ?? /^Digit(\d)$/.exec(code);
  if (m) key = m[1];
  const mods = [e.ctrlKey && "Ctrl", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Super"].filter(Boolean) as string[];
  if (!mods.length && !/^F\d+$/.test(key)) return null; // a bare letter would steal typing everywhere
  return [...mods, key].join("+");
}

/** The language a text is written in, from its letters; null when the letters do not tell. */
export function guessLang(text: string): string | null {
  const t = text.toLowerCase();
  const n = (re: RegExp) => (t.match(re) ?? []).length;
  const cyr = n(/[а-яёіїєґ]/g);
  const lat = n(/[a-z]/g);
  if (cyr > lat && cyr >= 8) {
    const uk = n(/[іїєґ]/g);
    const ru = n(/[ыэъё]/g);
    if (uk > ru) return "uk";
    if (ru > uk) return "ru";
    return null;
  }
  if (lat > cyr && lat >= 20) {
    // a few very common words are enough to tell the big Latin-script languages apart
    const words = t.split(/[^a-zàèéìòùáíóúñäöüßçâêîôûãõąćęłńśźż]+/);
    const hits = (list: string) => {
      const common = new Set(list.split(" "));
      return words.filter((w) => common.has(w)).length;
    };
    const score: [string, number][] = [
      ["en", hits("the and of to is in that it was for with")],
      ["it", hits("il di che e la per un non sono con una gli")],
      ["es", hits("el de que y la en los se del las por con una")],
      ["de", hits("der die und das ist nicht ein zu den mit von")],
      ["fr", hits("le de et la les des est un une que dans pour")],
      ["pl", hits("nie się w z na to jest że do jak")],
      ["pt", hits("o de que e do da em um para não uma os")],
    ];
    score.sort((a, b) => b[1] - a[1]);
    return score[0][1] >= 2 && score[0][1] > score[1][1] ? score[0][0] : null;
  }
  return null;
}

// ---------- phrase rendering (stage, prompter) ----------
export function wordsHtml(p: Phrase): string {
  return p.words
    .map((w, i) => {
      const pz = w.pause_after ? `<i class="pz" aria-hidden="true">${w.pause_after === 2 ? "‖" : "|"}</i>` : "";
      return `<span class="w${w.stress ? " st" : ""}" data-i="${i}">${esc(w.text)}</span>${pz}`;
    })
    .join(" ");
}

/** Script word index the ideal tempo has reached `elapsed` seconds into a take. */
export function runnerIndex(p: Phrase, elapsed: number, rate: number): number {
  let syl = elapsed * rate;
  for (let i = 0; i < p.words.length; i++) {
    syl -= p.words[i].syl;
    if (syl < 0) return i;
  }
  return p.words.length - 1;
}

export function paintWords(root: Element, matched: boolean[] | null, runner: number | null) {
  root.querySelectorAll<HTMLElement>(".w").forEach((el) => {
    const i = Number(el.dataset.i);
    el.classList.toggle("heard", !!matched?.[i]);
    el.classList.toggle("runner", runner === i);
  });
}

// ---------- window chrome ----------
const isMac = navigator.userAgent.includes("Mac");

/** Wire a custom title bar: drag region is in the markup, buttons get their actions here. */
export function initChrome() {
  document.documentElement.classList.toggle("mac", isMac);
  document.querySelectorAll<HTMLButtonElement>("button[title]").forEach((b) => {
    if (!b.getAttribute("aria-label") && !b.innerText.trim()) b.setAttribute("aria-label", b.title);
  });
  const toggle = $("theme-toggle");
  function theme() {
    const dark = localStorage.getItem("voxtake.theme") === "dark";
    document.documentElement.dataset.theme = dark ? "dark" : "light";
    if (toggle) {
      toggle.innerHTML = icon(dark ? "sun" : "moon");
      toggle.title = dark ? "Світла тема" : "Темна тема";
      toggle.setAttribute("aria-label", toggle.title);
    }
    window.dispatchEvent(new Event("voxtake:theme"));
  }
  theme();
  toggle?.addEventListener("click", () => {
    localStorage.setItem("voxtake.theme", document.documentElement.dataset.theme === "dark" ? "light" : "dark");
    theme();
  });
  window.addEventListener("storage", (e) => { if (e.key === "voxtake.theme") theme(); });
  if (!("__TAURI_INTERNALS__" in window)) {
    document.querySelectorAll<HTMLElement>(".tb-win").forEach((el) => { el.hidden = true; });
    return;
  }
  const w = getCurrentWindow();
  document.querySelector("[data-win=min]")?.addEventListener("click", () => w.minimize());
  document.querySelector("[data-win=max]")?.addEventListener("click", () => w.toggleMaximize());
  document.querySelector("[data-win=close]")?.addEventListener("click", () => w.close());
}
