// Shared canvas renderers. Paint only visible canvases, cap resolution on HiDPI screens.
function fit(canvas: HTMLCanvasElement) {
  const r = canvas.getBoundingClientRect();
  const d = Math.min(2, devicePixelRatio || 1);
  canvas.width = Math.max(1, Math.round(r.width * d));
  canvas.height = Math.max(1, Math.round(r.height * d));
}

export class VoiceRibbon {
  private ctx: CanvasRenderingContext2D;
  private history = new Float32Array(220);
  private cursor = 0;
  private hot = false;
  private motion = matchMedia("(prefers-reduced-motion: reduce)");
  private visible = false;
  private frame = 0;
  private previous = 0;
  private startColor = "#7157ed";
  private endColor = "#ac89ff";
  private loudness = 0;

  constructor(private canvas: HTMLCanvasElement) {
    this.ctx = canvas.getContext("2d")!;
    const theme = () => {
      const css = getComputedStyle(document.documentElement);
      this.startColor = css.getPropertyValue("--voice").trim() || "#7157ed";
      this.endColor = css.getPropertyValue("--voice-end").trim() || "#ac89ff";
      this.draw();
    };
    theme();
    window.addEventListener("voxtake:theme", theme);
    new ResizeObserver(() => { fit(canvas); this.draw(); }).observe(canvas);
    new IntersectionObserver(([entry]) => { this.visible = entry.isIntersecting; this.sync(); }).observe(canvas);
    document.addEventListener("visibilitychange", this.sync);
    this.motion.addEventListener("change", this.sync);
  }

  push(db: number) {
    const level = Math.max(0, Math.min(1, (db + 55) / 48));
    this.loudness += (level - this.loudness) * .38;
    this.history[this.cursor] = level;
    this.cursor = (this.cursor + 1) % this.history.length;
    if (this.hot && this.visible && !document.hidden) this.draw();
  }

  setHot(on: boolean) {
    if (this.hot === on) return;
    this.hot = on;
    if (on) this.history.fill(0);
    this.sync();
  }

  private sync = () => {
    cancelAnimationFrame(this.frame);
    if (!this.visible || document.hidden) return;
    this.draw();
    if (!this.motion.matches && !this.hot) this.frame = requestAnimationFrame(this.animate);
  };

  private animate = (now: number) => {
    if (now - this.previous > 48) {
      this.draw(now / 1000);
      this.previous = now;
    }
    this.frame = requestAnimationFrame(this.animate);
  };

  private draw(time = 0) {
    const { ctx, canvas, history, hot } = this;
    const w = canvas.width, h = canvas.height;
    if (w < 2 || h < 2) return;
    const n = Math.min(history.length, Math.max(32, Math.floor(canvas.clientWidth / 5.3)));
    const step = w / n;
    ctx.clearRect(0, 0, w, h);
    const gradient = ctx.createLinearGradient(0, 0, w, 0);
    gradient.addColorStop(0, this.endColor);
    gradient.addColorStop(.45, this.startColor);
    gradient.addColorStop(1, this.endColor);
    ctx.strokeStyle = gradient;
    ctx.lineWidth = step * .50;
    ctx.lineCap = "round";
    // A soft decorative wave when idle. Live recording shows the actual level history.
    for (let i = 0; i < n; i++) {
      const u = (i + .5) / n;
      const x = step * (i + .5);
      const envelope = Math.sin(Math.PI * u);
      const level = history[(this.cursor + history.length - n + i) % history.length];
      const carrier = Math.abs(Math.sin(u * 23 + Math.sin(u * 14 + time * .6) + time * .48));
      const texture = .3 + .7 * Math.abs(Math.sin(i * 2.26 + time * .7) * Math.cos(i * .83 - time * .28));
      const size = hot ? level * .96 : (.55 + .3 * this.loudness) * envelope * (.25 + carrier * .85) * texture;
      const half = Math.max(.2, Math.min(h * .46, size * h * .5));
      ctx.globalAlpha = hot ? .86 : .23 + envelope * .52;
      ctx.beginPath();
      ctx.moveTo(x, h / 2 - half);
      ctx.lineTo(x, h / 2 + half);
      ctx.stroke();
    }
    ctx.globalAlpha = 1;
  }
}

/** Pitch in semitones around the reader's own median; the band is the range the style asks for. */
export class PitchPlot {
  private ctx: CanvasRenderingContext2D;
  private pts: { t: number; f: number | null }[] = [];
  private recent: number[] = [];
  private median = 0;
  private samples = 0;
  /** semitones the style spans (p10..p90) */
  range = 12;

  constructor(private canvas: HTMLCanvasElement, private span = 7) {
    this.ctx = canvas.getContext("2d")!;
    new ResizeObserver(() => { fit(canvas); this.draw(); }).observe(canvas);
    fit(canvas);
  }

  reset() {
    this.pts = [];
    this.recent = [];
    this.median = 0;
    this.draw();
  }

  push(t: number, f: number | null) {
    this.pts.push({ t, f });
    while (this.pts.length && this.pts[0].t < t - this.span) this.pts.shift();
    if (f) {
      this.recent.push(f);
      if (this.recent.length > 400) this.recent.shift();
      if (++this.samples % 10 === 0 || !this.median) {
        const s = [...this.recent].sort((a, b) => a - b);
        this.median = s[s.length >> 1];
      }
    }
    this.draw();
  }

  private draw() {
    const { ctx, canvas } = this;
    const w = canvas.width, h = canvas.height, d = devicePixelRatio || 1;
    ctx.clearRect(0, 0, w, h);
    const view = Math.max(10, this.range * 0.75 + 4); // semitones from the centre to the edge
    const y = (st: number) => h / 2 - (st / view) * (h / 2);
    const half = this.range / 2;
    ctx.fillStyle = "rgba(79,195,138,0.10)";
    ctx.fillRect(0, y(half), w, y(-half) - y(half));
    ctx.strokeStyle = "rgba(79,195,138,0.30)";
    ctx.lineWidth = 1;
    ctx.setLineDash([4 * d, 5 * d]);
    ctx.beginPath();
    ctx.moveTo(0, h / 2);
    ctx.lineTo(w, h / 2);
    ctx.stroke();
    ctx.setLineDash([]);
    if (!this.pts.length || !this.median) return;
    const tEnd = this.pts[this.pts.length - 1].t;
    ctx.strokeStyle = "#15ac8c";
    ctx.lineWidth = 2 * d;
    ctx.lineJoin = "round";
    ctx.lineCap = "round";
    ctx.beginPath();
    let pen = false;
    for (const p of this.pts) {
      if (p.f == null) { pen = false; continue; }
      const x = w - ((tEnd - p.t) / this.span) * w;
      const yy = y(12 * Math.log2(p.f / this.median));
      pen ? ctx.lineTo(x, yy) : ctx.moveTo(x, yy);
      pen = true;
    }
    ctx.stroke();
  }
}

/** A take as bars; the part that goes into the final is bright, the rest dim, cuts struck out. */
export function drawWave(canvas: HTMLCanvasElement, peaks: number[], seconds: number, keep: [number, number], cuts: [number, number][], progress = -1) {
  fit(canvas);
  const ctx = canvas.getContext("2d")!;
  const w = canvas.width, h = canvas.height, d = devicePixelRatio || 1;
  ctx.clearRect(0, 0, w, h);
  const n = peaks.length;
  if (!n) return;
  const max = Math.max(0.05, ...peaks);
  const bw = Math.max(1, (w / n) * 0.7);
  const hi = getComputedStyle(document.documentElement).getPropertyValue("--accent-hi").trim() || "#ff4a62";
  for (let i = 0; i < n; i++) {
    const t = ((i + 0.5) / n) * seconds;
    const inKeep = t >= keep[0] && t <= keep[1] && !cuts.some(([a, b]) => t >= a && t < b);
    const played = progress >= 0 && t <= progress;
    ctx.fillStyle = !inKeep ? "rgba(136,142,171,.32)" : played ? hi : "rgba(125,112,212,.82)";
    const bh = Math.max(1.5 * d, (peaks[i] / max) * (h - 4 * d));
    ctx.fillRect((i / n) * w, (h - bh) / 2, bw, bh);
  }
}
