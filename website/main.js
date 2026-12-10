// VoxTake 3D Layered Parallax Choreography + Pixel-Locked Style Configurator

const clamp = (v, a, b) => Math.max(a, Math.min(b, v));
const lerp = (a, b, t) => a + (b - a) * clamp(t, 0, 1);
const range = (p, start, end) => clamp((p - start) / (end - start), 0, 1);
const easeOut = (t) => 1 - Math.pow(1 - t, 3);

// ---------- 1. 3-Scene Pinned 3D-Parallax Cinema ----------
const cinema = document.getElementById("cinema");
const heroCopy = document.getElementById("hero-copy");
const heroMicWrap = document.getElementById("hero-mic-wrap");
const layerPop = document.getElementById("layer-pop");
const layerPhones = document.getElementById("layer-phones");
const fgPop = document.getElementById("fg-pop");
const fgPhones = document.getElementById("fg-phones");
const vortexCut = document.getElementById("vortex-cut");
const sceneVortex = document.getElementById("scene-vortex");
const vortexDisc = document.getElementById("vortex-disc");
const vortexCopy = document.getElementById("vortex-copy");
const vortexPills = Array.from(document.querySelectorAll(".v-pill"));
const scrollCue = document.getElementById("scroll-cue");
const railDots = Array.from(document.querySelectorAll(".rail-dot"));

const PILL_ANCHORS = [
  { x: -250, y: -150 },
  { x: 240, y: -125 },
  { x: -240, y: 145 },
  { x: 255, y: 155 },
];

const reducedMotion = matchMedia("(prefers-reduced-motion: reduce)");

function updateCinema() {
  if (!cinema || reducedMotion.matches) return;
  const rect = cinema.getBoundingClientRect();
  const maxScroll = Math.max(1, cinema.offsetHeight - window.innerHeight);
  const p = clamp(-rect.top / maxScroll, 0, 1);

  // Scene 1: 0 -> 0.44 (hero layers explode + blurred foreground sweeps past camera lens)
  const s1 = range(p, 0, 0.44);
  const e1 = easeOut(s1);

  if (heroCopy) {
    const fade1 = 1 - range(p, 0.18, 0.36);
    heroCopy.style.opacity = fade1.toFixed(3);
    heroCopy.style.transform = `translate3d(0, ${(-s1 * 68).toFixed(1)}px, 0)`;
    heroCopy.style.pointerEvents = fade1 > 0.15 ? "auto" : "none";
  }

  if (heroMicWrap) {
    const scale = lerp(1, 1.38, s1) - range(p, 0.34, 0.48) * 0.18;
    const fadeMic = 1 - range(p, 0.34, 0.46);
    heroMicWrap.style.opacity = fadeMic.toFixed(3);
    heroMicWrap.style.transform = `translate3d(${(s1 * -24).toFixed(1)}px, ${(s1 * -18).toFixed(1)}px, 0) scale(${scale.toFixed(3)})`;
  }

  if (layerPop) {
    const fadePop = 1 - range(p, 0.3, 0.44);
    layerPop.style.opacity = fadePop.toFixed(3);
    layerPop.style.transform = `translate3d(${(-e1 * 130).toFixed(1)}px, ${(-e1 * 90).toFixed(1)}px, 0) rotate(${(-e1 * 16).toFixed(1)}deg) scale(${lerp(0.96, 1.24, s1).toFixed(3)})`;
  }

  if (layerPhones) {
    const fadePhones = 1 - range(p, 0.3, 0.44);
    layerPhones.style.opacity = fadePhones.toFixed(3);
    layerPhones.style.transform = `translate3d(${(e1 * 145).toFixed(1)}px, ${(e1 * 95).toFixed(1)}px, 0) rotate(${(e1 * 18).toFixed(1)}deg) scale(${lerp(0.96, 1.26, s1).toFixed(3)})`;
  }

  // Camera-lens blurred foreground rush-past (from video technique)
  const fgVis = Math.sin(clamp(range(p, 0.04, 0.42), 0, 1) * Math.PI);
  if (fgPop) {
    const fgT = range(p, 0.04, 0.44);
    fgPop.style.opacity = (fgVis * 0.72).toFixed(3);
    fgPop.style.transform = `translate3d(${(-fgT * 240).toFixed(1)}px, ${(-fgT * 160).toFixed(1)}px, 0) rotate(${(-24 - fgT * 18).toFixed(1)}deg) scale(${lerp(1.15, 1.68, fgT).toFixed(3)})`;
  }
  if (fgPhones) {
    const fgT = range(p, 0.04, 0.44);
    fgPhones.style.opacity = (fgVis * 0.72).toFixed(3);
    fgPhones.style.transform = `translate3d(${(fgT * 260).toFixed(1)}px, ${(fgT * 170).toFixed(1)}px, 0) rotate(${(16 + fgT * 22).toFixed(1)}deg) scale(${lerp(1.15, 1.72, fgT).toFixed(3)})`;
  }

  if (scrollCue) scrollCue.style.opacity = (1 - range(p, 0.01, 0.12)).toFixed(3);

  // Scene 2: Invisible crimson-obsidian same-color cut -> acoustic vortex
  const cutIn = range(p, 0.34, 0.48);
  const cutOut = 1 - range(p, 0.82, 0.98);
  if (vortexCut) vortexCut.style.opacity = (cutIn * cutOut).toFixed(3);

  const vIn = range(p, 0.42, 0.56);
  const vOut = 1 - range(p, 0.78, 0.94);
  const vAlpha = vIn * vOut;
  const spinT = range(p, 0.4, 0.92);

  if (sceneVortex) {
    sceneVortex.style.opacity = vAlpha.toFixed(3);
    sceneVortex.style.transform = `scale(${lerp(0.84, 1.06, vIn).toFixed(3)})`;
  }
  if (vortexDisc) {
    vortexDisc.style.transform = `rotate(${(spinT * 125).toFixed(1)}deg)`;
  }
  if (vortexCopy) {
    vortexCopy.style.opacity = vAlpha.toFixed(3);
    vortexCopy.style.transform = `translate3d(0, ${(lerp(28, 0, easeOut(vIn))).toFixed(1)}px, 0)`;
  }

  vortexPills.forEach((pill, i) => {
    const a = PILL_ANCHORS[i % PILL_ANCHORS.length];
    const pull = lerp(1.25, 0.55, spinT);
    const angle = spinT * 0.45;
    const rx = a.x * Math.cos(angle) - a.y * Math.sin(angle);
    const ry = a.x * Math.sin(angle) + a.y * Math.cos(angle);
    pill.style.opacity = vAlpha.toFixed(3);
    pill.style.transform = `translate3d(${(rx * pull).toFixed(1)}px, ${(ry * pull).toFixed(1)}px, 0)`;
  });

  // Progress rail state
  const activeIdx = p < 0.4 ? 0 : p < 0.78 ? 1 : 2;
  railDots.forEach((d, idx) => d.classList.toggle("is-active", idx === activeIdx));
}

let rafPending = false;
function onScroll() {
  if (rafPending) return;
  rafPending = true;
  requestAnimationFrame(() => {
    rafPending = false;
    updateCinema();
  });
}

window.addEventListener("scroll", onScroll, { passive: true });
window.addEventListener("resize", updateCinema, { passive: true });
updateCinema();

railDots.forEach((dot) => {
  dot.addEventListener("click", () => {
    if (!cinema) return;
    const pTarget = Number(dot.dataset.p || 0);
    const maxScroll = Math.max(1, cinema.offsetHeight - window.innerHeight);
    window.scrollTo({ top: cinema.offsetTop + maxScroll * pTarget, behavior: "smooth" });
  });
});

// ---------- 2. Pixel-Locked Style Configurator ----------
const STYLES = {
  crimson: { tempo: "6.0 скл/с", pitch: "7 пт", lufs: "−14 LUFS", pause: "0.38 с" },
  amber:   { tempo: "5.1 скл/с", pitch: "9 пт", lufs: "−16 LUFS", pause: "0.52 с" },
  emerald: { tempo: "5.6 скл/с", pitch: "11 пт", lufs: "−14 LUFS", pause: "0.35 с" },
};

const configurator = document.getElementById("styles");
const micVariants = Array.from(document.querySelectorAll(".mic-variant"));
const styleTabs = Array.from(document.querySelectorAll(".style-tab"));
const cfgTempo = document.getElementById("cfg-tempo");
const cfgPitch = document.getElementById("cfg-pitch");
const cfgLufs = document.getElementById("cfg-lufs");
const cfgPause = document.getElementById("cfg-pause");

styleTabs.forEach((tab) => {
  tab.addEventListener("click", () => {
    const mood = tab.dataset.style;
    if (!mood || !STYLES[mood]) return;
    if (configurator) configurator.dataset.mood = mood;
    styleTabs.forEach((t) => {
      const on = t.dataset.style === mood;
      t.classList.toggle("is-active", on);
      t.setAttribute("aria-selected", String(on));
    });
    micVariants.forEach((img) => img.classList.toggle("is-active", img.dataset.mood === mood));
    const spec = STYLES[mood];
    if (cfgTempo) cfgTempo.textContent = spec.tempo;
    if (cfgPitch) cfgPitch.textContent = spec.pitch;
    if (cfgLufs) cfgLufs.textContent = spec.lufs;
    if (cfgPause) cfgPause.textContent = spec.pause;
  });
});

const ENG_NOTES = {
  gpu: "94 секунди аудіо перевіряються за 3.6 с на NVIDIA CUDA або Apple Metal. Жодного байта в інтернет.",
  cloud: "Локальний Whisper підсвічує слова наживо, а підсумкову перевірку бере Deepgram Nova-3, ElevenLabs Scribe чи OpenAI.",
};
const engOpts = Array.from(document.querySelectorAll(".seg-opt"));
const cfgEngNote = document.getElementById("cfg-eng-note");
engOpts.forEach((btn) => {
  btn.addEventListener("click", () => {
    const k = btn.dataset.eng;
    engOpts.forEach((b) => b.classList.toggle("is-active", b.dataset.eng === k));
    if (cfgEngNote && k && ENG_NOTES[k]) cfgEngNote.textContent = ENG_NOTES[k];
  });
});

// ---------- 3. Product UI Screenshot Switcher ----------
const SHOT_TITLES = {
  stage: "VoxTake — Сцена запису та телесуфлер",
  styles: "VoxTake — 31 стиль зачитки та референс з аудіо",
  takes: "VoxTake — Менеджер дублів, хвилеформа та експорт .srt",
};
const uiTabs = Array.from(document.querySelectorAll(".ui-tab"));
const shotImgs = Array.from(document.querySelectorAll(".shot-img"));
const bezelTitle = document.getElementById("bezel-title");

uiTabs.forEach((tab) => {
  tab.addEventListener("click", () => {
    const key = tab.dataset.shot;
    uiTabs.forEach((t) => {
      const on = t.dataset.shot === key;
      t.classList.toggle("is-active", on);
      t.setAttribute("aria-selected", String(on));
    });
    shotImgs.forEach((img) => img.classList.toggle("is-active", img.dataset.shot === key));
    if (bezelTitle && key && SHOT_TITLES[key]) bezelTitle.textContent = SHOT_TITLES[key];
  });
});

// ---------- 4. GitHub Releases hydration (Windows + macOS Apple Silicon / Intel) ----------
const REPO = "gitkalenyuk/VoxTake";
const dlWin = document.getElementById("dl-win");
const dlMacArm = document.getElementById("dl-mac-arm");
const dlMacX64 = document.getElementById("dl-mac-x64");
const dlWinMeta = document.getElementById("dl-win-meta");
const dlMacArmMeta = document.getElementById("dl-mac-arm-meta");
const dlNote = document.getElementById("dl-release-note");

// Promote macOS button when visitor opens the site on a Mac
if (/Macintosh|Mac OS X/i.test(navigator.userAgent) && dlWin && dlMacArm) {
  dlMacArm.classList.remove("dl-alt");
  dlWin.classList.add("dl-alt");
  dlMacArm.classList.add("is-rec-os");
}

fetch(`https://api.github.com/repos/${REPO}/releases/latest`, { headers: { Accept: "application/vnd.github+json" } })
  .then((r) => (r.ok ? r.json() : null))
  .then((rel) => {
    if (!rel?.assets?.length) return;
    const fmtMb = (bytes) => `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
    const findAsset = (re) => rel.assets.find((a) => re.test(a.name));
    const winAsset = findAsset(/setup\.exe$/i) || findAsset(/\.exe$/i) || findAsset(/\.msi$/i);
    const armAsset = findAsset(/aarch64\.dmg$/i) || findAsset(/arm64\.dmg$/i);
    const intelAsset = findAsset(/x64\.dmg$/i) || findAsset(/x86_64\.dmg$/i);

    if (winAsset && dlWin) {
      dlWin.href = winAsset.browser_download_url;
      if (dlWinMeta) dlWinMeta.textContent = `.exe + CUDA · ${fmtMb(winAsset.size)}`;
    }
    if (armAsset && dlMacArm) {
      dlMacArm.href = armAsset.browser_download_url;
      if (dlMacArmMeta) dlMacArmMeta.textContent = `.dmg Metal · ${fmtMb(armAsset.size)}`;
    }
    if (intelAsset && dlMacX64) {
      dlMacX64.href = intelAsset.browser_download_url;
      dlMacX64.textContent = `macOS Intel (.dmg · ${fmtMb(intelAsset.size)})`;
    }
    if (dlNote && rel.tag_name) {
      dlNote.textContent = `Реліз ${rel.tag_name} · Open-Source (MIT) · 31 стиль · AI-помічник Воксі`;
    }
  })
  .catch(() => {});
