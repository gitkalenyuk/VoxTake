// The phrase column shared by the stage and the floating prompter.
import type { KaraokeView, Phrase, Project } from "./api";
import { esc, paintWords, runnerIndex, wordsHtml } from "./ui";

export class PrompterView {
  private idx = -1;
  private view: KaraokeView = "teleprompter";
  private runner: number | null = null;
  private matched: boolean[] | null = null;
  private dir: string | null = null;
  private fullText = "";
  private active: HTMLElement | null = null;

  constructor(private root: HTMLElement, private onPick?: (phrase: number) => void) {
    root.addEventListener("click", e => {
      const row = (e.target as Element).closest<HTMLElement>(".tp.full [data-ph]");
      if (row) this.onPick?.(Number(row.dataset.ph));
    });
    new ResizeObserver(() => this.fit()).observe(root);
  }

  /** Keep the active line readable even when a long paragraph is pasted as one phrase. */
  fit() {
    const tp = this.root.querySelector<HTMLElement>(".tp");
    if (!tp || this.root.clientHeight < 10) return;
    if (this.view === "full") {
      this.followWord(true);
      return;
    }
    let scale = 1;
    tp.classList.remove("solo");
    tp.style.setProperty("--tp-scale", "1");
    const room = this.root.clientHeight - 8;
    while (tp.offsetHeight > room && scale > 0.70) {
      scale -= 0.06;
      tp.style.setProperty("--tp-scale", scale.toFixed(2));
    }
    if (tp.offsetHeight > room && this.view !== "line") tp.classList.add("solo");
    this.followWord(true);
  }

  /** Scroll only the text viewport. scrollIntoView can move the entire studio. */
  private followWord(center = false) {
    if (!this.active || this.view === "line") return;
    const box = this.view === "full" ? this.active.parentElement! : this.root;
    if (box.scrollHeight <= box.clientHeight + 1 || !box.clientHeight) return;
    const word = this.active.querySelector<HTMLElement>(".w.runner");
    const tall = this.active.offsetHeight > box.clientHeight * .8;
    const target = word ?? (tall ? this.active.querySelector<HTMLElement>(".w") : null) ?? this.active;
    const bounds = box.getBoundingClientRect();
    const rect = target.getBoundingClientRect();
    const margin = box.clientHeight * .1;
    if (!center && rect.top >= bounds.top + margin && rect.bottom <= bounds.bottom - margin) return;
    box.scrollTop += rect.top - bounds.top + (rect.height - box.clientHeight) / 2;
  }

  /** Draw the column for phrase `idx`. */
  render(project: Project | null, idx: number, view: KaraokeView, emptyText: string) {
    const changed = this.idx !== idx || this.dir !== project?.dir;
    if (changed) this.matched = null;
    const reuse = this.view === "full" && this.dir === project?.dir && this.fullText === project?.text;
    const old = this.active;
    const previous = this.idx;
    this.dir = project?.dir ?? null;
    this.view = view;
    this.idx = idx;
    this.runner = null;
    this.active = null;
    const p = project?.phrases[idx];
    if (!project || !p) {
      this.fullText = "";
      this.root.innerHTML = `<p class="prompt-empty">${esc(emptyText)}</p>`;
      return;
    }
    const ph = (i: number) => project.phrases[i];
    if (view === "full") {
      // Reusing the paragraph nodes keeps long scripts and scroll position stable.
      if (!reuse || !old || old.parentElement?.childElementCount !== project.phrases.length) {
        this.fullText = project.text;
        this.root.innerHTML = `<div class="tp full">${project.phrases
          .map(x => `<p data-ph="${x.idx}">${esc(x.text)}</p>`).join("")}</div>`;
      } else if (changed) {
        old.textContent = ph(previous).text;
        old.classList.remove("cur");
        old.removeAttribute("aria-current");
      }
      this.active = this.root.firstElementChild!.children[idx] as HTMLElement;
      this.active.classList.add("cur");
      this.active.setAttribute("aria-current", "true");
      this.active.innerHTML = wordsHtml(p);
    } else if (view === "line") {
      this.root.innerHTML = `<div class="tp line"><p class="tp-cur">${wordsHtml(p)}</p><p class="tp-next">${ph(idx + 1) ? esc(ph(idx + 1).text) : ""}</p></div>`;
    } else {
      this.root.innerHTML = `<div class="tp">
        <p class="tp-prev">${ph(idx - 1) ? esc(ph(idx - 1).text) : "&nbsp;"}</p>
        <p class="tp-cur">${wordsHtml(p)}</p>
        <p class="tp-next">${ph(idx + 1) ? esc(ph(idx + 1).text) : idx === project.phrases.length - 1 ? "кінець тексту" : "&nbsp;"}</p>
        <p class="tp-next2">${ph(idx + 2) ? esc(ph(idx + 2).text) : "&nbsp;"}</p>
      </div>`;
    }
    if (view !== "full") {
      this.active = this.root.querySelector(".tp-cur");
      this.root.scrollTop = 0;
    }
    this.fit();
    const cur = this.cur();
    if (cur && this.matched) paintWords(cur, this.matched, null);
  }

  private cur(): Element | null {
    return this.active;
  }

  /** Words the recogniser heard so far. */
  setMatched(phrase: number, matched: boolean[]) {
    if (phrase !== this.idx) return;
    this.matched = matched;
    const c = this.cur();
    if (c) paintWords(c, matched, this.runner);
  }

  /** The tempo runner: where the style would be `elapsed` seconds into the take. */
  setRunner(p: Phrase, elapsed: number, rate: number) {
    if (p.idx !== this.idx) return;
    const c = this.cur();
    if (!c) return;
    const i = elapsed >= 0 ? runnerIndex(p, elapsed, rate) : null;
    if (i === this.runner) return;
    this.runner = i;
    paintWords(c, this.matched, i);
    this.followWord();
    if (this.view === "line") {
      const el = c.querySelector<HTMLElement>(".w.runner") ?? c.querySelector<HTMLElement>(".w:not(.heard)");
      const box = this.root.getBoundingClientRect().width;
      if (el) {
        const off = el.offsetLeft;
        (c as HTMLElement).style.transform = `translateX(${Math.min(0, box * 0.28 - off)}px)`;
      }
    }
  }

  reset() {
    this.matched = null;
    this.clearRunner();
  }

  clearRunner() {
    this.runner = null;
    const c = this.cur();
    if (c) {
      paintWords(c, this.matched, null);
      (c as HTMLElement).style.transform = "";
    }
  }

  flashBack() {
    const el = this.root.firstElementChild as HTMLElement | null;
    if (!el) return;
    el.classList.remove("flash-back");
    void el.offsetWidth;
    el.classList.add("flash-back");
  }
}
