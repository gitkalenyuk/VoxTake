// The phrase column shared by the stage and the floating prompter.
import type { KaraokeView, Phrase, Project } from "./api";
import { esc, paintWords, runnerIndex, wordsHtml } from "./ui";

export class PrompterView {
  private idx = -1;
  private view: KaraokeView = "teleprompter";
  private matched: boolean[] | null = null;

  constructor(private root: HTMLElement, private onPick?: (phrase: number) => void) {
    new ResizeObserver(() => this.fit()).observe(root);
  }

  /** Shrink the type until the phrase and the one after it fit the box. */
  private fit() {
    const tp = this.root.querySelector<HTMLElement>(".tp");
    if (!tp || this.view === "full") return;
    let scale = 1;
    tp.style.setProperty("--tp-scale", "1");
    const room = this.root.clientHeight - 8;
    while (tp.offsetHeight > room && scale > 0.48) {
      scale -= 0.06;
      tp.style.setProperty("--tp-scale", scale.toFixed(2));
    }
  }

  /** Draw the column for phrase `idx`. */
  render(project: Project | null, idx: number, view: KaraokeView, emptyText: string) {
    this.view = view;
    this.idx = idx;
    this.matched = null;
    const p = project?.phrases[idx];
    if (!project || !p) {
      this.root.innerHTML = `<p class="prompt-empty">${esc(emptyText)}</p>`;
      return;
    }
    const ph = (i: number) => project.phrases[i];
    if (view === "full") {
      this.root.innerHTML = `<div class="tp full">${project.phrases
        .map((x) => `<p class="${x.idx === idx ? "cur" : ""}" data-ph="${x.idx}">${x.idx === idx ? wordsHtml(x) : esc(x.text)}</p>`)
        .join("")}</div>`;
      this.root.querySelector(".cur")?.scrollIntoView({ block: "center" });
      this.root.querySelectorAll<HTMLElement>("p[data-ph]").forEach((el) => el.addEventListener("click", () => this.onPick?.(Number(el.dataset.ph))));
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
    this.fit();
  }

  private cur(): Element | null {
    return this.root.querySelector(".tp-cur, .tp.full .cur");
  }

  /** Words the recogniser heard so far. */
  setMatched(phrase: number, matched: boolean[]) {
    if (phrase !== this.idx) return;
    this.matched = matched;
    const c = this.cur();
    if (c) paintWords(c, matched, null);
  }

  /** The tempo runner: where the style would be `elapsed` seconds into the take. */
  setRunner(p: Phrase, elapsed: number, rate: number) {
    if (p.idx !== this.idx) return;
    const c = this.cur();
    if (!c) return;
    const i = elapsed >= 0 ? runnerIndex(p, elapsed, rate) : null;
    paintWords(c, this.matched, i);
    if (this.view === "line") {
      const el = c.querySelector<HTMLElement>(".w.runner") ?? c.querySelector<HTMLElement>(".w:not(.heard)");
      const box = this.root.getBoundingClientRect().width;
      if (el) {
        const off = el.getBoundingClientRect().left - c.getBoundingClientRect().left;
        (c as HTMLElement).style.transform = `translateX(${Math.min(0, box * 0.28 - off)}px)`;
      }
    }
  }

  clearRunner() {
    const c = this.cur();
    if (c) paintWords(c, this.matched, null);
  }

  flashBack() {
    const el = this.root.firstElementChild as HTMLElement | null;
    if (!el) return;
    el.classList.remove("flash-back");
    void el.offsetWidth;
    el.classList.add("flash-back");
  }
}
