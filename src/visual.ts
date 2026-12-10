// The live "stage": a glowing voice ribbon that answers the microphone,
// the pitch curve against the range of the style, and take waveforms.

function fit(canvas: HTMLCanvasElement) {
  const r = canvas.getBoundingClientRect();
  const d = devicePixelRatio || 1;
  canvas.width = Math.max(1, Math.round(r.width * d));
  canvas.height = Math.max(1, Math.round(r.height * d));
}

export class VoiceRibbon {
  private ctx: CanvasRenderingContext2D;
  private levels: number[] = new Array(140).fill(0);
  private target = 0;
  private live = 0;
  private hot = false;
  private t0 = performance.now();
  private still = matchMedia("(prefers-reduced-motion: reduce)").matches;
  private accentRgb = "255,74,98";
  private rgbTick = 0;

  constructor(private canvas: HTMLCanvasElement) {
    this.ctx = canvas.getContext("2d")!;
    this.refreshAccent();
    new ResizeObserver(() => { fit(canvas); this.draw(); }).observe(canvas);
    fit(canvas);
    if (!this.still) requestAnimationFrame(this.loop);
    else this.draw();
  }

  private refreshAccent() {
    const raw = getComputedStyle(document.documentElement).getPropertyValue("--studio-accent-rgb").trim();
    if (raw) this.accentRgb = raw;
  }

  /** level in dBFS */
  push(db: number) {
    this.target = Math.max(0, Math.min(1, (db + 58) / 48));
  }

  setHot(on: boolean) {
    this.hot = on;
    if (this.still) this.draw();
  }

  private loop = () => {
    // nothing to draw while the window is hidden
    if (!document.hidden) {
      this.live += (this.target - this.live) * 0.3;
      this.target *= 0.93;
      this.levels.push(this.live);
      this.levels.shift();
      this.draw();
    }
    requestAnimationFrame(this.loop);
  };

  private draw() {
    const { ctx, canvas } = this;
    if (++this.rgbTick % 12 === 0 || this.still) this.refreshAccent();
    const w = canvas.width, h = canvas.height, d = devicePixelRatio || 1;
    ctx.clearRect(0, 0, w, h);
    const mid = h * 0.78;
    const t = (performance.now() - this.t0) / 1000;
    const n = this.levels.length;
    const rgb = this.hot ? this.accentRgb : "150,150,158";
    for (let layer = 0; layer < 3; layer++) {
      ctx.beginPath();
      for (let i = 0; i < n; i++) {
        const x = (i / (n - 1)) * w;
        const env = Math.sin((i / (n - 1)) * Math.PI);
        const a = this.levels[i] * h * 0.2 * env;
        const y = mid + Math.sin(i * 0.2 + t * (2 + layer * 0.8) + layer * 1.7) * (a + 1.5 * d) * (1 - layer * 0.25);
        i === 0 ? ctx.moveTo(x, y) : ctx.lineTo(x, y);
      }
      ctx.strokeStyle = `rgba(${rgb},${(this.hot ? 0.8 : 0.35) - layer * 0.22})`;
      ctx.lineWidth = (2 - layer * 0.5) * d;
      ctx.shadowColor = `rgba(${rgb},0.9)`;
      ctx.shadowBlur = (this.hot ? 16 : 4) * d;
      ctx.stroke();
    }
    ctx.shadowBlur = 0;
    if (this.hot) {
      const g = ctx.createRadialGradient(w / 2, h * 1.08, 0, w / 2, h * 1.08, w * 0.5);
      g.addColorStop(0, `rgba(${this.accentRgb},${0.12 + this.live * 0.32})`);
      g.addColorStop(1, "rgba(0,0,0,0)");
      ctx.fillStyle = g;
      ctx.fillRect(0, 0, w, h);
    }
  }
}

/** Pitch in semitones around the reader's own median; the band is the range the style asks for. */
export class PitchPlot {
  private ctx: CanvasRenderingContext2D;
  private pts: { t: number; f: number | null }[] = [];
  private recent: number[] = [];
  private median = 0;
  /** semitones the style spans (p10..p90) */
  range = 12;

  constructor(private canvas: HTMLCanvasElement, private span = 7) {
    this.ctx = canvas.getContext("2d")!;
    new ResizeObserver(() => { fit(canvas); this.draw(); }).observe(canvas);
    fit(canvas);
  }

  reset() {
    this.pts = [];
    this.draw();
  }

  push(t: number, f: number | null) {
    this.pts.push({ t, f });
    while (this.pts.length && this.pts[0].t < t - this.span) this.pts.shift();
    if (f) {
      this.recent.push(f);
      if (this.recent.length > 400) this.recent.shift();
      if (this.recent.length % 10 === 0 || !this.median) {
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
    ctx.strokeStyle = "#f2f2f3";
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
    ctx.fillStyle = !inKeep ? "rgba(255,255,255,0.14)" : played ? hi : "rgba(242,242,243,0.82)";
    const bh = Math.max(1.5 * d, (peaks[i] / max) * (h - 4 * d));
    ctx.fillRect((i / n) * w, (h - bh) / 2, bw, bh);
  }
}
