import { api, type TakePeaks } from "./api";
import { drawWave } from "./visual";

// Map time in render_take() back to the original WAV. Each join overlaps 8 ms.
export function sourceTime(pk: TakePeaks, elapsed: number) {
  let pos = pk.start;
  const end = pk.end;
  let t = Math.max(0, elapsed);
  const merged: [number, number][] = [];
  for (const [a, b] of [...pk.cuts].sort(([x], [y]) => x - y)) {
    const last = merged[merged.length - 1];
    if (last && last[1] >= a) last[1] = Math.max(last[1], b);
    else merged.push([a,b]);
  }
  for (const [a, b] of merged) {
    if (b <= pos || a >= end) continue;
    const kept = Math.max(0, a - pos);
    const overlap = Math.min(0.008, kept, Math.max(0, end - b));
    if (t < kept - overlap) return pos + t;
    t -= kept - overlap;
    pos = Math.min(end, b);
  }
  return Math.min(end, pos + t);
}

/** A long script can contain thousands of recordings. Decode only rows near the viewport. */
export class Waveforms {
  private cache = new Map<string, TakePeaks>();
  private pending = new Set<string>();
  private canvases = new Map<string, HTMLCanvasElement>();
  private version = 0;
  private directory = "";
  private observer: IntersectionObserver;
  private resize = new ResizeObserver(entries => {
    for (const { target } of entries) this.paint((target as HTMLCanvasElement).dataset.wave!);
  });

  constructor(root: HTMLElement) {
    this.observer = new IntersectionObserver(entries => {
      for (const { target, isIntersecting } of entries) {
        const canvas = target as HTMLCanvasElement;
        if (!isIntersecting || !canvas.isConnected) continue;
        this.observer.unobserve(target);
        this.resize.observe(target);
        void this.fetch(canvas.dataset.wave!);
      }
    }, { root, rootMargin: "225px" });
  }
  reset(clear = false) {
    this.observer.disconnect();
    this.resize.disconnect();
    this.canvases.clear();
    if (clear) {
      this.version++;
      this.cache.clear();
      this.pending.clear();
    }
  }
  watch(root: HTMLElement, dir: string) {
    if (dir !== this.directory) {
      this.reset(true);
      this.directory = dir;
    }
    for (const canvas of root.querySelectorAll<HTMLCanvasElement>("canvas[data-wave]")) {
      this.canvases.set(canvas.dataset.wave!, canvas);
      this.observer.observe(canvas);
    }
  }
  private async fetch(id: string) {
    if (this.pending.has(id)) return;
    if (this.cache.has(id)) return this.paint(id);
    const current = this.version;
    this.pending.add(id);
    try {
      const data = await api.takePeaks(this.directory, id, 320);
      if (this.version !== current) return;
      this.cache.set(id, data);
      this.paint(id);
    } catch (error) {
      const canvas = this.canvases.get(id);
      if (this.version === current && canvas) canvas.title = String(error);
    } finally {
      if (this.version === current) this.pending.delete(id);
    }
  }
  duration(id: string) { return this.cache.get(id)?.seconds ?? 0; }
  paint(id: string, elapsed = -1, whole = true) {
    const pk = this.cache.get(id);
    const canvas = this.canvases.get(id);
    if (!pk || !canvas || !canvas.isConnected) return;
    const progress = elapsed < 0 || whole ? elapsed : sourceTime(pk, elapsed);
    drawWave(canvas, pk.peaks, pk.seconds, [pk.start, pk.end], pk.cuts, progress);
  }
}
