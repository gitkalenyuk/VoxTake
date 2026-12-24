// One audio player for the whole window (takes, the final, samples) and the system voice.
import { api, type Settings, type Style } from "./api";
import { toast } from "./ui";

let generation = 0;
let audio: HTMLAudioElement | null = null;
let url = "";
let onStop: (() => void) | null = null;

export function stop() {
  ++generation;
  window.speechSynthesis?.cancel();
  if (audio) {
    audio.pause();
    audio = null;
  }
  if (url) {
    URL.revokeObjectURL(url);
    url = "";
  }
  const cb = onStop;
  onStop = null;
  cb?.();
}

/** A newer request, a project switch or a recording can cancel even a pending decode. */
export async function playRequest(
  load: () => Promise<ArrayBuffer | Uint8Array>,
  mime: string,
  ended?: () => void,
  opts?: { rate?: number; startSec?: number },
): Promise<HTMLAudioElement | null> {
  stop();
  const request = generation;
  let bytes: ArrayBuffer | Uint8Array;
  try {
    bytes = await load();
  } catch (e) {
    if (request === generation) toast(String(e));
    return null;
  }
  if (request !== generation) return null;
  if (!bytes?.byteLength) {
    toast("Немає аудіо для відтворення", "info");
    return null;
  }
  url = URL.createObjectURL(new Blob([bytes as BlobPart], { type: mime }));
  const a = new Audio(url);
  audio = a;
  onStop = ended ?? null;
  if (opts?.rate) a.playbackRate = opts.rate;
  const applyStart = () => {
    if (opts?.startSec && opts.startSec > 0 && isFinite(a.duration)) {
      a.currentTime = Math.min(opts.startSec, Math.max(0, a.duration - 0.05));
    }
    if (opts?.rate) a.playbackRate = opts.rate;
  };
  a.addEventListener("loadedmetadata", applyStart, { once: true });
  a.addEventListener("ended", () => { if (audio === a) stop(); });
  a.addEventListener("error", () => { if (audio === a) { stop(); toast("Не вдалося відтворити звук"); } });
  a.play().catch(() => {
    if (audio !== a) return;
    stop();
    toast("Не вдалося почати відтворення звуку");
  });
  return a;
}

export function setRate(rate: number) {
  if (audio) audio.playbackRate = rate;
}

export function seek(sec: number) {
  if (audio && isFinite(audio.duration)) {
    audio.currentTime = Math.max(0, Math.min(sec, Math.max(0, audio.duration - 0.05)));
  }
}

export const isPlaying = () => !!audio || !!window.speechSynthesis?.speaking;

/** The system voice reads the phrase at the tempo of the style. */
function speakSystem(text: string, style: Style | null, lang: string, voiceName: string): boolean {
  if (!window.speechSynthesis || !window.SpeechSynthesisUtterance) return false;
  const u = new SpeechSynthesisUtterance(text);
  const voices = speechSynthesis.getVoices();
  const code = lang && lang !== "auto" ? lang : "";
  const voice = voices.find((v) => v.name === voiceName) ?? (code ? voices.find((v) => v.lang.toLowerCase().startsWith(code)) : undefined);
  if (code && !voice) return false;
  if (voice) {
    u.voice = voice;
    u.lang = voice.lang;
  }
  // a neutral synthetic voice speaks about 5 syllables a second at rate 1
  u.rate = Math.max(0.6, Math.min(2, (style?.tempo.syllables_per_sec ?? 5) / 5));
  u.pitch = 1;
  speechSynthesis.cancel();
  speechSynthesis.speak(u);
  return true;
}

export async function sampleTts(text: string, style: Style | null, lang: string, settings: Settings) {
  stop();
  if (settings.tts.engine === "system") {
    if (!speakSystem(text, style, lang, settings.tts.system_voice)) {
      toast(`У системі немає голосу для мови «${lang}». Додай його в параметрах Windows (Час і мова → Мовлення) або обери хмарний голос у налаштуваннях.`, "info", 6000);
    }
    return;
  }
  await playRequest(() => api.ttsSample(text), "audio/mpeg");
}

let refNth = 0;
let refKey = "";
/** A phrase of the reference about as long as the one being read; repeated clicks walk through candidates. */
export async function sampleRef(style: Style, seconds: number) {
  const key = `${style.id}:${Math.round(seconds)}`;
  refNth = key === refKey ? refNth + 1 : 0;
  refKey = key;
  await playRequest(() => api.styleSample(style.id, seconds, refNth), "audio/wav");
}

export function systemVoices(): SpeechSynthesisVoice[] {
  return window.speechSynthesis?.getVoices() ?? [];
}

/** Can a sample of this language be spoken at all with the chosen voice engine? */
export function ttsAvailable(settings: Settings, lang: string): boolean {
  if (settings.tts.engine !== "system") return true;
  const voices = systemVoices();
  if (!voices.length) return false;
  return !lang || lang === "auto" || voices.some((v) => v.lang.toLowerCase().startsWith(lang));
}

/** Voices arrive a moment after start-up. */
export function onVoices(fn: () => void) {
  window.speechSynthesis?.addEventListener("voiceschanged", fn);
}
