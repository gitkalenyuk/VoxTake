import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import dammerJson from "../styles/dammer-true-crime.json";
import builtinJson from "../styles/builtin.json";

export interface WordMark { text: string; norm: string; syl: number; stress: boolean; pause_after: number; soft?: boolean }
export interface Phrase { idx: number; text: string; words: WordMark[]; syllables: number; est_sec: number }
export interface Parts { words: number; tempo: number; intonation: number; fluency: number }
export interface Verdict { score: number; good: boolean; reasons: string[]; parts: Parts }
export interface Metrics {
  rate: number; target_rate: number; f0_median: number; range_st: number; end_fall_st: number;
  max_pause: number; peak_db: number; clipped: boolean; accuracy: number; repeats: number; fillers: number;
  speech_start: number; speech_end: number;
}
export interface ClipEdit { start: number; end: number; cut_repeats: boolean }
export interface Recording { file: string; seconds: number; sample_rate: number }
export interface Segment { file: string; start: number; end: number }
export interface TakeMeta {
  id: string; phrase: number; file: string; good: boolean; forced: boolean;
  missing?: boolean; previous_text?: string | null;
  edit?: ClipEdit | null;
  origin?: { session: string; start: number } | null;
  recovered?: Segment | null;
  verdict: Verdict; metrics: Metrics; cuts: [number, number][]; heard: string; created: string;
}
export function eligible(t: TakeMeta) {
  return t.good && !t.missing && !t.previous_text;
}
export function bestTake(p: Pick<Project, "takes">, phrase: number) {
  let best: TakeMeta | null = null;
  for (const t of p.takes) {
    if (t.phrase !== phrase || !eligible(t)) continue;
    // Same ordering as TakeMeta::rank in Rust, including tied scores.
    if (!best || (t.forced !== best.forced ? t.forced :
      !!t.recovered !== !!best.recovered ? !t.recovered : t.verdict.score >= best.verdict.score)) best = t;
  }
  return best;
}
export interface Project {
  name: string; dir: string; text: string; style_id: string; language: string;
  phrases: Phrase[]; takes: TakeMeta[]; created: string; final_file?: string | null; final_srt?: boolean | null;
  archived_phrases?: { id: string; at: number; text: string; takes: TakeMeta[] }[];
}
export interface ProjectSummary {
  name: string; dir: string; phrases: number; covered: number; created: string; updated?: number | null; has_final: boolean;
  style_id: string; language: string; takes_count: number; avg_score: number | null;
}
export interface Style {
  id: string; name: string; source: string; language: string; builtin: boolean; has_reference: boolean;
  tempo: { syllables_per_sec: number; syllables_per_sec_std: number; tolerance_pct: number; words_per_min: number };
  pauses: { between_phrases_max_sec: number; inside_phrase_max_sec: number; silence_ratio: number };
  pitch: { f0_median_hz: number; f0_p10_hz: number; f0_p90_hz: number; range_semitones: number; phrase_end_fall_semitones: number; min_range_semitones: number; max_end_rise_semitones: number };
  loudness: { dynamic_range_db: number; target_lufs: number };
  timbre: { spectral_centroid_hz: number };
  phrasing: { phrase_len_sec_min: number; phrase_len_sec_max: number };
}
export interface Rules {
  words: boolean; tempo: boolean; intonation: boolean; fluency: boolean;
  min_word_accuracy: number; max_inside_pause_sec: number; tempo_tolerance_pct: number | null;
  min_score: number; extra_fillers: string[];
}
export interface Hotkeys { start_stop: string; pause: string; rollback: string; next: string; prev: string; good: string }
export function loudnessTargets(...other: (number | null)[]) {
  const targets = [-14, -16, -19, -20, -23, ...other.filter((n): n is number => n !== null && Number.isFinite(n))];
  return [...new Set(targets)].sort((a, b) => b - a);
}
export interface ExportOpts {
  cut_pauses: boolean; debreath: boolean; denoise: boolean; compress: boolean; normalize: boolean; eq: boolean;
  highpass: boolean; write_srt: boolean; target_lufs_override: number | null;
}
export interface PrompterOpts { font_scale: number; opacity: number; mirror: boolean }
export interface AssistantOpts { enabled: boolean; minimized: boolean; onboarding_done: boolean; voice: boolean; lang: string }
export interface MonitorOpts { mode: "off" | "dry" | "style"; voice_volume: number; music: string | null; music_volume: number }
export interface TtsOpts { engine: "system" | "openai" | "elevenlabs"; system_voice: string; openai_voice: string; elevenlabs_voice: string }
export type KaraokeView = "teleprompter" | "line" | "full";
export interface Settings {
  language: string; stt_model: string; input_device: string | null; preview_mic: boolean; projects_dir: string;
  rules: Rules; hotkeys: Hotkeys; karaoke_view: KaraokeView;
  trash_days: number; tick_sound: boolean; style_id: string;
  stt_engine: string; cloud: Record<string, CloudCfg>; use_gpu: boolean;
  export: ExportOpts; monitor: MonitorOpts; tts: TtsOpts; keep_raw: boolean;
  prompter: PrompterOpts; countdown_sec: number; assistant: AssistantOpts;
}
export interface Gpu { name: string; vendor: string; vram_mb: number | null; driver: string | null; cuda: string | null }
export interface Hardware { os: string; arch: string; cpu: string; threads: number; ram_gb: number | null; gpus: Gpu[] }
export interface GpuPlan {
  backend: string; title: string; detail: string; download_mb: number; worker_found: boolean;
  installed: boolean; installable: boolean; recommended_model: string; action_url: string | null;
}
export interface HardwareReport { hardware: Hardware; plan: GpuPlan; device: string }
export interface CloudCfg { model: string; region: string }
export interface ProviderInfo { id: string; name: string; models: string[]; needs_region: boolean; note: string; has_key: boolean }
export interface ModelInfo { id: string; name: string; size_mb: number; note: string; installed: boolean; incomplete?: boolean }
export interface SessionState {
  mode: "idle" | "recording" | "paused"; phrase: number; phrases: number; covered: number;
  take_started: number | null; device: string | null; model_ready: boolean; recognizer_device?: string;
  ready: boolean; engine: string; pending: number; exporting?: boolean; loading_model?: boolean; project_dir: string | null;
}
export interface Meter { db: number; peak_db: number; noise_db: number; clip: boolean; f0: number | null; t: number }
export interface Progress { phrase: number; reached: number | null; matched: boolean[]; rate: number | null }
export interface Rollback { phrase: number; reasons: string[]; manual: boolean }
export interface ExportResult { path: string; srt_path: string | null; seconds: number; lufs: number | null; peak_db: number; missing: number[]; steps: string[] }
export interface TakePeaks { peaks: number[]; seconds: number; start: number; end: number; cuts: [number, number][]; automatic: ClipEdit }
export interface AppInfo { version: string; os: string; projects_dir: string; data_dir: string; portable?: boolean; startup_errors?: string[] }

export const isTauri = typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;

// Browser-only preview fallback so the UI can be inspected via Vite when Tauri runtime is absent.
const preview = (() => {
  const listeners = new Map<string, Set<(p: any) => void>>();
  const emit = (ev: string, payload: any) => listeners.get(ev)?.forEach((fn) => fn(payload));

  const normStyle = (s: any): Style => ({
    id: s.id,
    name: s.name,
    source: s.source ?? "",
    language: s.language ?? "",
    builtin: true,
    has_reference: false,
    tempo: {
      syllables_per_sec: s.tempo.syllables_per_sec,
      syllables_per_sec_std: s.tempo.syllables_per_sec_std ?? 0.5,
      tolerance_pct: s.tempo.tolerance_pct ?? 15,
      words_per_min: s.tempo.words_per_min ?? Math.round((s.tempo.syllables_per_sec / 2.3) * 60),
    },
    pauses: {
      between_phrases_max_sec: s.pauses.between_phrases_max_sec,
      inside_phrase_max_sec: s.pauses.inside_phrase_max_sec,
      silence_ratio: s.pauses.silence_ratio ?? 0,
    },
    pitch: {
      f0_median_hz: s.pitch.f0_median_hz,
      f0_p10_hz: s.pitch.f0_p10_hz,
      f0_p90_hz: s.pitch.f0_p90_hz,
      range_semitones: s.pitch.range_semitones,
      phrase_end_fall_semitones: s.pitch.phrase_end_fall_semitones,
      min_range_semitones: s.pitch.min_range_semitones ?? 5,
      max_end_rise_semitones: s.pitch.max_end_rise_semitones ?? 6,
    },
    loudness: {
      dynamic_range_db: s.loudness.dynamic_range_db,
      target_lufs: s.loudness.target_lufs ?? -14,
    },
    timbre: { spectral_centroid_hz: s.timbre?.spectral_centroid_hz ?? 0 },
    phrasing: {
      phrase_len_sec_min: s.phrasing.phrase_len_sec_min,
      phrase_len_sec_max: s.phrasing.phrase_len_sec_max,
    },
  });

  const styles: Style[] = [normStyle(dammerJson), ...(builtinJson as any[]).map(normStyle)];

  const sylCount = (w: string) => {
    const clean = w.toLowerCase().replace(/[^a-zа-яёіїєґàèéìòùáíóúäöüâêîôû0-9]/g, "");
    if (!clean) return 1;
    const m = clean.match(/[аеёиоуыэюяєіїaeiouyàèéìòùáíóúäöüâêîôû]/g);
    return Math.max(1, m ? m.length : 1);
  };

  const makePhrase = (text: string, idx: number, rate: number): Phrase => {
    const tokens = text.trim().split(/\s+/).filter(Boolean);
    const words: WordMark[] = tokens.map((tok, i) => {
      const norm = tok.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");
      const pause_after = /[.!?…][»"')]*$/.test(tok) ? 2 : /[,;:—–][»"')]*$/.test(tok) ? 1 : 0;
      const stress = (i > 0 && /^[А-ЯІЇЄҐA-Z]/.test(tok)) || pause_after > 0 || /\d/.test(tok);
      return { text: tok, norm, syl: sylCount(norm), stress, pause_after };
    });
    const syllables = words.reduce((s, w) => s + w.syl, 0);
    return { idx, text: tokens.join(" "), words, syllables, est_sec: syllables / Math.max(1, rate) };
  };

  const splitByStyle = (text: string, styleId: string): Phrase[] => {
    const st = styles.find((s) => s.id === styleId);
    const rate = st?.tempo.syllables_per_sec ?? 6.0;
    const maxSec = st?.phrasing.phrase_len_sec_max ?? 8.0;
    const raw = text.split(/(?<=[.!?…])\s+/).flatMap((sent) => {
      const est = sylCount(sent) / rate;
      if (est <= maxSec) return [sent];
      return sent.split(/(?<=[,;—])\s+/);
    }).map((s) => s.trim()).filter(Boolean);
    return raw.map((t, i) => makePhrase(t, i, rate));
  };

  let settings: Settings = {
    language: "auto",
    stt_model: "large-v3-turbo",
    input_device: null,
    preview_mic: false,
    projects_dir: "~/Documents/VoxTake",
    rules: { words: true, tempo: true, intonation: true, fluency: true, min_word_accuracy: 0.85, max_inside_pause_sec: 0.7, tempo_tolerance_pct: null, min_score: 60, extra_fillers: [] },
    hotkeys: { start_stop: "Ctrl+Alt+R", pause: "Ctrl+Alt+P", rollback: "Ctrl+Alt+Backspace", next: "Ctrl+Alt+ArrowRight", prev: "Ctrl+Alt+ArrowLeft", good: "Ctrl+Alt+Enter" },
    karaoke_view: "teleprompter",
    trash_days: 7,
    tick_sound: true,
    style_id: "natural-voice",
    stt_engine: "local",
    cloud: {},
    use_gpu: true,
    export: { cut_pauses: true, debreath: true, denoise: true, compress: true, normalize: true, eq: true, highpass: true, write_srt: true, target_lufs_override: null },
    monitor: { mode: "off", voice_volume: 1, music: null, music_volume: 0.25 },
    tts: { engine: "system", system_voice: "", openai_voice: "onyx", elevenlabs_voice: "JBFqnCBsd6RMkjVDRZzb" },
    keep_raw: true,
    prompter: { font_scale: 1, opacity: 0.88, mirror: false },
    countdown_sec: 0,
    assistant: { enabled: true, minimized: false, onboarding_done: false, voice: false, lang: "" },
  };

  const demoText = "У тихому передмісті ніхто не звертав уваги на зачинені вікна старого будинку. Лише пізно ввечері сусіди чули приглушені кроки, але ніхто не наважився постукати у двері. Схема була відпрацьована до повного автоматизму.";
  const demoPhrases = splitByStyle(demoText, "dammer-true-crime");
  let projects: Project[] = [
    {
      name: "Історія старого будинку",
      dir: "~/Documents/VoxTake/true-crime-demo",
      text: demoText,
      style_id: "dammer-true-crime",
      language: "uk",
      phrases: demoPhrases,
      takes: [
        {
          id: "p001-t01",
          phrase: 0,
          file: "p001-t01-s89.wav",
          good: true,
          forced: false,
          verdict: { score: 89, good: true, reasons: [], parts: { words: 96, tempo: 84, intonation: 82, fluency: 92 } },
          metrics: { rate: 6.4, target_rate: 6.77, f0_median: 184, range_st: 12.4, end_fall_st: -6.5, max_pause: 0.18, peak_db: -4.2, clipped: false, accuracy: 0.98, repeats: 0, fillers: 0, speech_start: 0.12, speech_end: 4.15 },
          cuts: [],
          heard: demoPhrases[0]?.text ?? "",
          created: new Date().toISOString(),
        },
      ],
      created: new Date().toISOString(),
      final_file: null,
    },
  ];
  const archive: Project[] = [];
  let currentProject: Project | null = projects[0];
  const home = typeof window !== "undefined" && new URLSearchParams(location.search).has("home");
  if (home) currentProject = null;
  let state: SessionState = {
    mode: "idle",
    phrase: 1,
    phrases: demoPhrases.length,
    covered: 1,
    take_started: null,
    device: null,
    model_ready: true,
    ready: true,
    engine: "Whisper large-v3-turbo · CUDA",
    pending: 0,
    project_dir: projects[0].dir,
  };

  if (home) state = { ...state, phrase: 0, phrases: 0, covered: 0, device: null, project_dir: null };

  let elapsed = 0;
  let cancelExport = false;
  let meterTimer: number | null = null;
  const ensureMeter = () => {
    if (meterTimer != null || typeof window === "undefined") return;
    let t = 0;
    meterTimer = window.setInterval(() => {
      t += 0.05;
      const rec = state.mode === "recording";
      if (rec) elapsed += .05;
      if (!state.device) return;
      const db = rec ? -22 + Math.sin(t * 7) * 8 : -58 + Math.sin(t * 2) * 2.5;
      emit("meter", { db, peak_db: db + 3, noise_db: -58, clip: false, f0: rec ? 175 + Math.sin(t * 4) * 28 : null, t: elapsed } satisfies Meter);
    }, 50);
  };

  const syncSummaryState = () => {
    const p = currentProject;
    const covered = p ? p.phrases.filter((ph) => p.takes.some((t) => t.phrase === ph.idx && eligible(t))).length : 0;
    state = { ...state, phrases: p?.phrases.length ?? 0, covered, project_dir: p?.dir ?? null };
  };

  const demoWave = (n: number) => Array.from({ length: n }, (_, i) => {
    const x = i / n;
    return .03 + (.22 + .44 * Math.abs(Math.sin(31*x)) + .21 * Math.cos(83*x)) *
      Math.min(1, x*28, (1-x)*22) * (.8 + .2 * Math.sin(i*12.23));
  });
  const demoTransfers = new Set<string>();
  const demoModels: ModelInfo[] = [
    { id: "tiny", name: "Whisper Tiny", size_mb: 75, note: "Найшвидша, для слабких ПК, точність низька", installed: false },
    { id: "base-q5_1", name: "Whisper Base (q5)", size_mb: 57, note: "Дуже швидка, стиснута", installed: false },
    { id: "base", name: "Whisper Base", size_mb: 142, note: "Швидка, добра для живої підсвітки", installed: false },
    { id: "small-q5_1", name: "Whisper Small (q5)", size_mb: 181, note: "Баланс швидкості й точності", installed: false },
    { id: "small", name: "Whisper Small", size_mb: 466, note: "Рекомендована для CPU", installed: true },
    { id: "medium-q5_0", name: "Whisper Medium (q5)", size_mb: 514, note: "Точна, стиснута", installed: false },
    { id: "medium", name: "Whisper Medium", size_mb: 1460, note: "Точна, повільніша на CPU", installed: false },
    { id: "large-v3-turbo-q5_0", name: "Whisper Large v3 Turbo (q5)", size_mb: 547, note: "Найкраща якість на розмір", installed: false },
    { id: "large-v3-turbo", name: "Whisper Large v3 Turbo", size_mb: 1550, note: "Висока якість, швидка на GPU", installed: true },
    { id: "large-v3", name: "Whisper Large v3", size_mb: 2950, note: "Максимальна точність, потрібен GPU", installed: false },
  ];
  const handlers: Record<string, (args?: any) => any> = {
    get_settings: () => settings,
    load_draft: () => localStorage.getItem("voxtake.script.v1"),
    save_draft: ({ value }) => {
      if (value === null) localStorage.removeItem("voxtake.script.v1");
      else localStorage.setItem("voxtake.script.v1", value);
    },
    save_settings: ({ value, writePrompter }) => {
      const previewChanged = settings.preview_mic !== value.preview_mic;
      settings = { ...value, prompter: writePrompter ? value.prompter : settings.prompter };
      if (previewChanged && state.mode === "idle") {
        state = { ...state, device: settings.preview_mic && currentProject ? "Мікрофон (демо)" : null };
        emit("state", state);
      }
      emit("settings-changed", settings);
    },
    save_prompter: ({ value }) => { settings = { ...settings, prompter: value }; emit("settings-changed", settings); },
    list_styles: () => styles,
    save_style: ({ value }) => {
      const i = styles.findIndex((s) => s.id === value.id);
      const saved = { ...value, builtin: false };
      if (i >= 0) styles[i] = saved; else styles.push(saved);
      emit("style-changed", saved);
      return saved;
    },
    delete_style: ({ id }) => {
      const i = styles.findIndex((s) => s.id === id);
      if (i >= 0) styles.splice(i, 1);
    },
    list_devices: () => ["Системний мікрофон (Preview)", "Rode NT-USB"],
    list_models: () => demoModels,
    install_model: async ({ id }) => {
      const m = demoModels.find(m => m.id === id);
      if (!m || m.installed || demoTransfers.has(id)) throw new Error("Ця модель вже завантажена");
      demoTransfers.add(id);
      const total = m.size_mb * 1048576;
      for (let n = 1; n <= 20; n++) {
        await new Promise(resolve => setTimeout(resolve, 85));
        if (!demoTransfers.has(id)) return false;
        emit("model-progress", { id, done: total * n / 20, total });
      }
      demoTransfers.delete(id);
      m.installed = true;
      return true;
    },
    cancel_model_install: ({ id }) => demoTransfers.delete(id),
    delete_model: ({ id }) => {
      const model = demoModels.find(m => m.id === id);
      if (model && model.id !== settings.stt_model) model.installed = false;
    },
    use_model: ({ id }) => {
      settings.stt_model = id;
      state = { ...state, model_ready: true, ready: true, engine: `Whisper ${id} · CUDA` };
      emit("state", state);
    },
    split_text: ({ text, styleId }) => splitByStyle(text, styleId),
    mark_phrases: ({ phrases, styleId }) => {
      const rate = styles.find((s) => s.id === styleId)?.tempo.syllables_per_sec ?? 6.0;
      return (phrases as string[]).map((t, i) => makePhrase(t, i, rate));
    },
    create_project: ({ name, text, styleId, language, phrases }) => {
      const rate = styles.find((s) => s.id === styleId)?.tempo.syllables_per_sec ?? 6.0;
      const phs = phrases ? (phrases as string[]).map((t, i) => makePhrase(t, i, rate)) : splitByStyle(text, styleId);
      const p: Project = { name, dir: `${settings.projects_dir}\\${name}`, text, style_id: styleId, language, phrases: phs, takes: [], created: new Date().toISOString(), final_file: null };
      projects.unshift(p);
      currentProject = p;
      state = { ...state, mode: "idle", phrase: 0, phrases: phs.length, covered: 0, take_started: null, project_dir: p.dir };
      emit("state", state);
      return p;
    },
    open_project: ({ dir }) => {
      const p = projects.find((x) => x.dir === dir);
      if (!p) throw new Error("Проєкт відсутній");
      currentProject = p;
      state = { ...state, mode: "idle", phrase: 0, phrases: p.phrases.length, covered: p.phrases.filter((ph) => p.takes.some((t) => t.phrase === ph.idx && eligible(t))).length, project_dir: p.dir };
      emit("state", state);
      return p;
    },
    current_project: () => currentProject,
    list_projects: ({ archived } = {}): ProjectSummary[] => (archived ? archive : projects).map((p) => {
      const selected = p.phrases.map(ph => bestTake(p, ph.idx)).filter((t): t is TakeMeta => !!t);
      const scores = selected.filter(t => !t.recovered).map(t => t.verdict.score);
      return {
        name: p.name, dir: p.dir, phrases: p.phrases.length,
        covered: selected.length,
        created: p.created, has_final: !!p.final_file,
        style_id: p.style_id, language: p.language, takes_count: p.takes.length,
        avg_score: scores.length ? Math.round(scores.reduce((a, b) => a + b, 0) / scores.length) : null,
      };
    }),
    move_project: ({ dir, restore }) => {
      const source = restore ? archive : projects;
      const dest = restore ? projects : archive;
      const i = source.findIndex(p => p.dir === dir);
      if (i < 0) throw new Error("Проєкт відсутній");
      const [item] = source.splice(i, 1);
      const base = settings.projects_dir + (restore ? "/" : "/.voxtake-archive/") + item.name;
      let n = 2;
      item.dir = base;
      while (dest.some(p => p.dir === item.dir)) item.dir = base + " " + n++;
      dest.unshift(item);
      if (currentProject === item) {
        currentProject = null;
        state = { ...state, mode: "idle", phrase: 0, phrases: 0, covered: 0, take_started: null, project_dir: null, device: null };
        emit("state", state);
      }
    },
    delete_project: ({ dir }) => {
      const i = archive.findIndex(p => p.dir === dir);
      if (i >= 0) archive.splice(i, 1);
      else throw new Error("Проєкт відсутній в архіві");
    },
    close_project: () => {
      currentProject = null;
      state = { ...state, mode: "idle", phrase: 0, phrases: 0, covered: 0, take_started: null, project_dir: null };
      emit("state", state);
    },
    set_project_language: ({ language }) => {
      if (!currentProject) throw new Error("немає проєкту");
      currentProject.language = language;
      emit("project-updated", currentProject);
      return currentProject;
    },
    set_take_good: ({ id, good, forced }) => {
      if (!currentProject) throw new Error("немає проєкту");
      const t = currentProject.takes.find((x) => x.id === id);
      if (t) {
        t.good = good;
        t.forced = good && forced;
        if (t.forced) {
          t.previous_text = null;
          currentProject.takes.forEach((x) => { if (x.id !== id && x.phrase === t.phrase) x.forced = false; });
        }
        currentProject.final_file = null;
      }
      syncSummaryState();
      emit("state", state);
      emit("project-updated", currentProject);
      return currentProject;
    },
    delete_take: ({ id }) => {
      if (!currentProject) throw new Error("немає проєкту");
      currentProject.takes = currentProject.takes.filter((x) => x.id !== id);
      syncSummaryState();
      emit("state", state);
      emit("project-updated", currentProject);
      return currentProject;
    },
    take_peaks: ({ n, id }) => {
      const t = currentProject?.takes.find(t => t.id === id);
      if (!t) throw new Error("Дубль не знайдено");
      const seconds = t.metrics.speech_end + (t.recovered ? 0 : 0.28);
      const automatic = { start: Math.max(0, t.metrics.speech_start - .01), end: Math.min(seconds, t.metrics.speech_end + .02), cut_repeats: true };
      const edit = t.edit ?? automatic;
      return {
        peaks: demoWave(n || 100), seconds, automatic, start: edit.start, end: edit.end, cuts: edit.cut_repeats ? t.cuts : [],
      };
    },
    list_recordings: () => [{file:"session-20261224-101500-000000000.wav", seconds:93.7, sample_rate:48000}],
    recording_peaks: ({ segment }) => {
      const seconds = segment.end - segment.start;
      const automatic = {start:0, end:seconds, cut_repeats:false};
      return {peaks:demoWave(1200), seconds, automatic, ...automatic, cuts:[]};
    },
    recover_recording: ({dir, phrase, segment, expected}) => {
      const p = currentProject;
      if (!p || p.dir !== dir || p.phrases[phrase]?.text !== expected) throw new Error("Фраза змінилася");
      if (!bestTake(p, phrase)) { p.final_file = null; p.final_srt = false; }
      const id = "p" + String(phrase+1).padStart(3,"0") + "-t" + String(p.takes.length+1).padStart(2,"0");
      p.takes.push({
        id, file:id+"-s0.wav", phrase, recovered:segment, good:true, forced:false, heard:"", created:new Date().toISOString(), cuts:[],
        verdict:{score:0,good:true,reasons:[],parts:{words:0,tempo:0,intonation:0,fluency:0}},
        metrics:{rate:0,target_rate:0,f0_median:0,range_st:0,end_fall_st:0,max_pause:0,peak_db:-4,clipped:false,accuracy:0,repeats:0,fillers:0,speech_start:0,speech_end:segment.end-segment.start},
      });
      syncSummaryState();
      emit("state",state);
      emit("project-updated",p);
      return p;
    },
    edit_take: ({ dir, id, edit }) => {
      const t = currentProject?.takes.find(t => t.id === id);
      if (!currentProject || currentProject.dir !== dir || !t) throw new Error("Дубль не знайдено");
      t.edit = edit;
      currentProject.final_file = null;
      currentProject.final_srt = null;
      emit("project-updated", currentProject);
      return currentProject;
    },
    cancel_export: () => { cancelExport = true; return !!state.exporting; },
    export_project: async ({ options }: { options?: ExportOpts } = {}): Promise<ExportResult> => {
      if (!currentProject) throw new Error("немає проєкту");
      const opts = options ?? settings.export;
      cancelExport = false;
      state = { ...state, exporting: true };
      emit("state", state);
      try {
        for (const [percent, stage] of [[5, "Підготовка дублів"], [44, "Обробка звуку"], [87, "Вимірювання гучності"], [95, "Запис WAV"]]) {
          emit("export-progress", { percent, stage });
          await new Promise(resolve => setTimeout(resolve, 155));
          if (cancelExport) throw "Експорт скасовано. Попередні файли збережено.";
        }
      } finally {
        state = { ...state, exporting: false };
        emit("state", state);
      }
      currentProject.final_file = "final.wav";
      currentProject.final_srt = opts.write_srt;
      emit("project-updated", currentProject);
      return { path: `${currentProject.dir}\\final.wav`, srt_path: opts.write_srt ? `${currentProject.dir}\\final.srt` : null, seconds: 12.4, lufs: opts.normalize ? opts.target_lufs_override ?? -14.0 : null, peak_db: -1.0, missing: [], steps: ["фільтр 80 Гц", "шумодав", "компресія", "-14.0 LUFS"] };
    },
    update_phrase: ({ idx, text }) => {
      if (!currentProject) throw new Error("немає проєкту");
      const rate = styles.find((s) => s.id === currentProject!.style_id)?.tempo.syllables_per_sec ?? 6.0;
      const norm = (s: string) => s.toLowerCase().replace(/[^\p{L}\p{N}\s]/gu, "").trim().replace(/\s+/gu, " ");
      for (const t of currentProject.takes.filter(t => t.phrase === idx)) {
        const old = t.previous_text ?? currentProject.phrases[idx].text;
        t.previous_text = norm(old) === norm(text) ? null : old;
        if (t.previous_text) t.forced = false;
      }
      currentProject.phrases[idx] = makePhrase(text, idx, rate);
      currentProject.text = currentProject.phrases.map((p) => p.text).join(" ");
      currentProject.final_file = null;
      syncSummaryState();
      emit("state", state);
      emit("project-updated", currentProject);
      return currentProject;
    },
    insert_phrase: ({ afterIdx, text }) => {
      if (!currentProject) throw new Error("немає проєкту");
      const rate = styles.find((s) => s.id === currentProject!.style_id)?.tempo.syllables_per_sec ?? 6.0;
      const pos = Math.min(currentProject.phrases.length, afterIdx + 1);
      currentProject.archived_phrases?.forEach(a => { if (a.at >= pos) a.at++; });
      currentProject.phrases.splice(pos, 0, makePhrase(text, pos, rate));
      currentProject.phrases.forEach((p, i) => { p.idx = i; });
      currentProject.takes.forEach((t) => { if (t.phrase >= pos) t.phrase += 1; });
      currentProject.text = currentProject.phrases.map((p) => p.text).join(" ");
      currentProject.final_file = currentProject.final_srt = null;
      state = { ...state, phrase: pos, phrases: currentProject.phrases.length };
      emit("state", state);
      emit("project-updated", currentProject);
      return currentProject;
    },
    archive_phrase: ({ dir, idx }) => {
      if (!currentProject || currentProject.dir !== dir || currentProject.phrases.length <= 1) throw new Error("У проєкті має залишитись хоча б одна фраза");
      const entries = currentProject.archived_phrases ??= [];
      const after = entries.findIndex(a => a.at > idx);
      for (const a of entries) if (a.at > idx) a.at--;
      entries.splice(after < 0 ? entries.length : after, 0, {
        id: String(Date.now()), at: idx, text: currentProject.phrases[idx].text,
        takes: currentProject.takes.filter(t => t.phrase === idx),
      });
      currentProject.takes = currentProject.takes.filter((t) => t.phrase !== idx);
      currentProject.takes.forEach((t) => { if (t.phrase > idx) t.phrase -= 1; });
      currentProject.phrases.splice(idx, 1);
      currentProject.phrases.forEach((p, i) => { p.idx = i; });
      currentProject.text = currentProject.phrases.map((p) => p.text).join(" ");
      currentProject.final_file = currentProject.final_srt = null;
      state = { ...state, phrase: Math.min(state.phrase > idx ? state.phrase - 1 : state.phrase, currentProject.phrases.length - 1) };
      syncSummaryState();
      emit("state", state);
      emit("project-updated", currentProject);
      return currentProject;
    },
    restore_phrase: ({ dir, id }) => {
      const p = currentProject;
      const entries = p?.archived_phrases ?? [];
      const index = entries.findIndex(a => a.id === id);
      if (!p || p.dir !== dir || index < 0) throw new Error("Фразу не знайдено в архіві");
      const [entry] = entries.splice(index, 1);
      for (const a of entries.slice(index)) a.at++;
      const rate = styles.find(s => s.id === p.style_id)?.tempo.syllables_per_sec ?? 6.0;
      p.phrases.splice(entry.at, 0, makePhrase(entry.text, entry.at, rate));
      p.phrases.forEach((ph, i) => { ph.idx = i; });
      for (const t of p.takes) if (t.phrase >= entry.at) t.phrase++;
      for (const t of entry.takes) p.takes.push({ ...t, phrase: entry.at });
      p.text = p.phrases.map(ph => ph.text).join(" ");
      p.final_file = p.final_srt = null;
      state = { ...state, phrase: entry.at };
      syncSummaryState();
      emit("state", state);
      emit("project-updated", p);
      return p;
    },
    purge_phrase: ({ dir, id }) => {
      const p = currentProject;
      if (!p || p.dir !== dir) throw new Error("Проєкт змінився");
      p.archived_phrases = p.archived_phrases?.filter(a => a.id !== id);
      emit("project-updated", p);
      return p;
    },
    set_project_style: ({ styleId }) => {
      if (!currentProject) throw new Error("немає проєкту");
      const rate = styles.find((s) => s.id === styleId)?.tempo.syllables_per_sec ?? 6.0;
      currentProject.style_id = styleId;
      currentProject.phrases.forEach((p) => { p.est_sec = p.syllables / Math.max(1, rate); });
      emit("project-updated", currentProject);
      return currentProject;
    },
    rename_project: ({ dir, name }) => {
      const p = projects.find((x) => x.dir === dir);
      if (p) p.name = name;
      if (currentProject?.dir === dir) emit("project-updated", currentProject);
    },
    empty_trash: () => {
      if (!currentProject) throw new Error("немає проєкту");
      const before = currentProject.takes.length;
      currentProject.takes = currentProject.takes.filter((t) => t.good);
      emit("project-updated", currentProject);
      return [currentProject, before - currentProject.takes.length];
    },
    jump_uncovered: () => {
      if (!currentProject) return false;
      const n = currentProject.phrases.length;
      for (let off = 1; off <= n; off++) {
        const i = (state.phrase + off) % n;
        if (!currentProject.takes.some((t) => t.phrase === i && eligible(t))) {
          state = { ...state, phrase: i };
          emit("state", state);
          return true;
        }
      }
      return false;
    },
    focus_stage_phrase: ({ phrase }) => {
      state = { ...state, phrase };
      emit("state", state);
    },
    play_tick_cue: () => {},
    session_state: () => { ensureMeter(); return state; },
    session_action: ({ action, phrase }) => {
      const n = currentProject?.phrases.length ?? 0;
      if ((action === "start" || action === "toggle") && state.mode === "idle") elapsed = 0;
      if (action === "start") state = { ...state, mode: "recording", take_started: 0 };
      else if (action === "stop") state = { ...state, mode: "idle", take_started: null };
      else if (action === "rollback") emit("rollback", { phrase: state.phrase, reasons: [], manual: true });
      else if (action === "toggle") state = { ...state, mode: state.mode === "idle" ? "recording" : "idle", take_started: state.mode === "idle" ? 0 : null };
      else if (action === "pause") state = { ...state, mode: state.mode === "recording" ? "paused" : state.mode === "paused" ? "recording" : "idle" };
      else if (action === "next" && n > 0) state = { ...state, phrase: Math.min(n - 1, state.phrase + 1) };
      else if (action === "prev" && n > 0) state = { ...state, phrase: Math.max(0, state.phrase - 1) };
      else if (action === "goto" && n > 0) state = { ...state, phrase: Math.max(0, Math.min(n - 1, phrase ?? 0)) };
      state = { ...state, device: state.mode !== "idle" || settings.preview_mic ? "Мікрофон (демо)" : null };
      emit("state", state);
    },
    list_providers: (): ProviderInfo[] => [
      { id: "deepgram", name: "Deepgram", models: ["nova-3", "nova-2"], needs_region: false, note: "Nova з часовими позначками слів", has_key: false },
      { id: "groq", name: "Groq (Whisper)", models: ["whisper-large-v3-turbo", "whisper-large-v3"], needs_region: false, note: "Whisper Large і Turbo", has_key: false },
      { id: "openai", name: "OpenAI", models: ["whisper-1"], needs_region: false, note: "Whisper від OpenAI, слова з часом", has_key: false },
      { id: "elevenlabs", name: "ElevenLabs Scribe", models: ["scribe_v2", "scribe_v1"], needs_region: false, note: "Транскрипція без позначок звукових подій", has_key: false },
      { id: "assemblyai", name: "AssemblyAI", models: ["universal-2", "assemblyai-stt-3-7"], needs_region: false, note: "Асинхронна перевірка дубля", has_key: false },
      { id: "azure", name: "Azure Speech", models: ["fast-transcription"], needs_region: true, note: "Потрібен регіон ресурсу, напр. westeurope", has_key: false },
      { id: "google", name: "Google Speech-to-Text", models: ["latest_long", "default"], needs_region: false, note: "API-ключ Google Cloud", has_key: false },
    ],
    hardware_report: (): HardwareReport => ({
      hardware: { os: "windows", arch: "x86_64", cpu: "Intel Core i7-14700", threads: 28, ram_gb: 32, gpus: [{ name: "NVIDIA GeForce RTX 3060", vendor: "nvidia", vram_mb: 12288, driver: "566.36", cuda: "12.7" }] },
      plan: { backend: "cuda", title: "CUDA на NVIDIA GeForce RTX 3060", detail: "Драйвер 566.36, підтримує CUDA до 12.7.", download_mb: 0, worker_found: true, installed: true, installable: true, recommended_model: "large-v3-turbo", action_url: null },
      device: "CUDA",
    }),
    mic_on: () => {
      state = { ...state, device: state.device ?? "Мікрофон (демо)" };
      emit("state", state);
      return state.device;
    },
    mic_off: () => { state = { ...state, device: null }; emit("state", state); },
    toggle_prompter: () => window.open("/prompter.html", "vox-prompter", "popup,width=960,height=300"),
    open_takes: () => window.open("/takes.html", "vox-takes", "popup,width=1120,height=760"),
    suspend_hotkeys: () => {},
    app_info: (): AppInfo => ({ version: "2.0.0", os: "windows", projects_dir: settings.projects_dir, data_dir: "~/.local/share/VoxTake" }),
  };

  return {
    call: async <T>(cmd: string, args?: any): Promise<T> => {
      if (handlers[cmd]) return handlers[cmd](args) as T;
      throw new Error("Ця функція доступна в настільній програмі VoxTake");
    },
    on: async <T>(event: string, fn: (payload: T) => void): Promise<UnlistenFn> => {
      if (!listeners.has(event)) listeners.set(event, new Set());
      listeners.get(event)!.add(fn);
      return () => { listeners.get(event)?.delete(fn); };
    },
  };
})();

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  isTauri ? invoke<T>(cmd, args) : preview.call<T>(cmd, args);

export const api = {
  settings: () => call<Settings>("get_settings"),
  loadDraft: () => call<string | null>("load_draft"),
  saveDraft: (value: string | null) => call<void>("save_draft", { value }),
  saveSettings: (value: Settings, writePrompter = false) => call<void>("save_settings", { value, writePrompter }),
  savePrompter: (value: PrompterOpts) => call<void>("save_prompter", { value }),
  styles: () => call<Style[]>("list_styles"),
  devices: () => call<string[]>("list_devices"),
  models: () => call<ModelInfo[]>("list_models"),
  installModel: (id: string) => call<boolean>("install_model", { id }),
  cancelModelInstall: (id: string) => call<boolean>("cancel_model_install", { id }),
  deleteModel: (id: string) => call<void>("delete_model", { id }),
  useModel: (id: string) => call<void>("use_model", { id }),
  split: (text: string, styleId: string) => call<Phrase[]>("split_text", { text, styleId }),
  markPhrases: (phrases: string[], styleId: string) => call<Phrase[]>("mark_phrases", { phrases, styleId }),
  createProject: (name: string, text: string, styleId: string, language: string, phrases: string[] | null) =>
    call<Project>("create_project", { name, text, styleId, language, phrases }),
  openProject: (dir: string) => call<Project>("open_project", { dir }),
  current: () => call<Project | null>("current_project"),
  projects: (archived = false) => call<ProjectSummary[]>("list_projects", { archived }),
  moveProject: (dir: string, restore: boolean) => call<void>("move_project", { dir, restore }),
  deleteProject: (dir: string) => call<void>("delete_project", { dir }),
  closeProject: () => call<void>("close_project"),
  setProjectLanguage: (dir: string, language: string) => call<Project>("set_project_language", { dir, language }),
  updatePhrase: (dir: string, idx: number, text: string) => call<Project>("update_phrase", { dir, idx, text }),
  insertPhrase: (dir: string, afterIdx: number, text: string) => call<Project>("insert_phrase", { dir, afterIdx, text }),
  archivePhrase: (dir: string, idx: number) => call<Project>("archive_phrase", { dir, idx }),
  restorePhrase: (dir: string, id: string) => call<Project>("restore_phrase", { dir, id }),
  purgePhrase: (dir: string, id: string) => call<Project>("purge_phrase", { dir, id }),
  setProjectStyle: (dir: string, styleId: string) => call<Project>("set_project_style", { dir, styleId }),
  renameProject: (dir: string, name: string) => call<void>("rename_project", { dir, name }),
  emptyTrash: (dir: string) => call<[Project, number]>("empty_trash", { dir }),
  jumpUncovered: () => call<boolean>("jump_uncovered"),
  focusStagePhrase: (dir: string, phrase: number) => call<void>("focus_stage_phrase", { dir, phrase }),
  readScriptFile: (path: string) => call<string>("read_script_file", { path }),
  saveOutputCopy: (dir: string, dest: string, subtitles: boolean) => call<void>("save_output_copy", { dir, dest, subtitles }),
  exportStyleFile: (id: string, dest: string) => call<void>("export_style_file", { id, dest }),
  importStyleFile: (path: string) => call<Style>("import_style_file", { path }),
  playTick: () => call<void>("play_tick_cue"),
  setTakeGood: (dir: string, id: string, good: boolean, forced = good) => call<Project>("set_take_good", { dir, id, good, forced }),
  deleteTake: (dir: string, id: string) => call<Project>("delete_take", { dir, id }),
  takeAudio: (dir: string, id: string, whole = false, edit?: ClipEdit) => call<ArrayBuffer>("take_audio", { id, whole, edit, dir }),
  takePeaks: (dir: string, id: string, n: number) => call<TakePeaks>("take_peaks", { id, n, dir }),
  recordings: (dir: string) => call<Recording[]>("list_recordings", { dir }),
  recordingPeaks: (dir: string, segment: Segment) => call<TakePeaks>("recording_peaks", { dir, segment }),
  recordingAudio: (dir: string, segment: Segment) => call<ArrayBuffer>("recording_audio", { dir, segment }),
  recoverRecording: (dir: string, segment: Segment, phrase: number, expected: string) =>
    call<Project>("recover_recording", { dir, segment, phrase, expected }),
  editTake: (dir: string, id: string, edit: ClipEdit | null) => call<Project>("edit_take", { dir, id, edit }),
  finalAudio: (dir: string) => call<ArrayBuffer>("final_audio", { dir }),
  exportProject: (dir: string, options?: ExportOpts) => call<ExportResult>("export_project", { dir, options }),
  cancelExport: (dir: string) => call<boolean>("cancel_export", { dir }),
  state: () => call<SessionState>("session_state"),
  action: (action: string, phrase?: number) => call<void>("session_action", { action, phrase }),
  togglePrompter: () => call<void>("toggle_prompter"),
  openTakes: () => call<void>("open_takes"),
  reveal: (path: string) => call<void>("reveal", { path }),
  saveStyle: (value: Style) => call<Style>("save_style", { value }),
  deleteStyle: (id: string) => call<void>("delete_style", { id }),
  extractStyle: (path: string, name: string, language: string, engine: string) => call<Style>("extract_style", { path, name, language, engine }),
  attachReference: (styleId: string, path: string, language: string, engine: string) => call<number>("attach_reference", { styleId, path, language, engine }),
  styleSample: (styleId: string, seconds: number, nth: number) => call<ArrayBuffer>("style_sample", { styleId, seconds, nth }),
  ttsSample: (text: string) => call<ArrayBuffer>("tts_sample", { text }),
  providers: () => call<ProviderInfo[]>("list_providers"),
  setCloudKey: (provider: string, key: string) => call<void>("set_cloud_key", { provider, key }),
  testCloud: (provider: string) => call<string>("test_cloud", { provider }),
  hardware: () => call<HardwareReport>("hardware_report"),
  installGpu: () => call<string>("install_gpu"),
  removeGpu: (uninstall = false) => call<void>("remove_gpu", { uninstall }),
  micOn: () => call<string>("mic_on"),
  micOff: () => call<void>("mic_off"),
  suspendHotkeys: (on: boolean) => call<void>("suspend_hotkeys", { on }),
  appInfo: () => call<AppInfo>("app_info"),
};

export function on<T>(event: string, fn: (payload: T) => void): Promise<UnlistenFn> {
  return isTauri ? listen<T>(event, (e) => fn(e.payload)) : preview.on<T>(event, fn);
}

export const LANGS: [string, string][] = [
  ["auto", "Автовизначення"], ["uk", "Українська"], ["en", "Англійська"], ["ru", "Російська"], ["it", "Італійська"],
  ["es", "Іспанська"], ["de", "Німецька"], ["fr", "Французька"], ["pl", "Польська"], ["pt", "Португальська"],
  ["tr", "Турецька"], ["ja", "Японська"], ["zh", "Китайська"], ["ko", "Корейська"], ["ar", "Арабська"], ["hi", "Гінді"],
];
export const langName = (code: string) => LANGS.find((l) => l[0] === code)?.[1] ?? code;
