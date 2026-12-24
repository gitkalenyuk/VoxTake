import { api, eligible } from "../api";
import { S } from "../store";
import { $, esc, fmtTime, guard, icon } from "../ui";

export function initPhraseMap() {
  const box = $("phrase-map");
  const strip = $("strip");
  const search = $<HTMLInputElement>("map-search");
  const filter = $("map-filter");
  const maxRows = 120;
  let todo = false;
  let prevDir = "";
  let page = 0;
  let previousPhrase = -1;

  function showSearch(open = $("map-search-wrap").hidden) {
    $("map-search-wrap").hidden = !open;
    $("map-search-btn").setAttribute("aria-expanded", String(open));
    if (open) { search.focus(); search.select(); }
    else {
      search.value = "";
      draw(true);
      $("map-search-btn").focus();
    }
  }

  function draw(follow = false) {
    const p = S.project;
    if (!p) {
      strip.replaceChildren();
      box.replaceChildren();
      return;
    }
    const current = S.state?.phrase ?? 0;
    if (p.dir !== prevDir) {
      search.value = "";
      page = 0;
      todo = false;
      prevDir = p.dir;
      previousPhrase = -1;
      $("map-search-wrap").hidden = true;
      $("map-search-btn").setAttribute("aria-expanded", "false");
    }
    const changed = current !== previousPhrase;
    previousPhrase = current;
    const good = new Set<number>();
    const read = new Set<number>();
    for (const t of p.takes) {
      read.add(t.phrase);
      if (eligible(t)) good.add(t.phrase);
    }
    const status = (i: number) => good.has(i) ? "good" : read.has(i) ? "bad" : "";
    const query = search.value.toLowerCase().trim();
    const rows = p.phrases.filter(ph => (!todo || !good.has(ph.idx)) && (!query || ph.text.toLowerCase().includes(query) || String(ph.idx + 1) === query));
    filter.setAttribute("aria-pressed", String(todo));
    $("map-count").textContent = query || todo ? `${rows.length}/${p.phrases.length}` : String(p.phrases.length);
    if (follow || changed) {
      const index = rows.findIndex(ph => ph.idx === current);
      if (index >= 0) page = Math.floor(index / maxRows);
    }
    const pages = Math.ceil(rows.length / maxRows);
    page = Math.max(0, Math.min(page, pages - 1));
    const visible = rows.slice(page * maxRows, (page + 1) * maxRows);
    const pager = (dir: number, label: string) => `<button class="text-link map-page" data-shift="${dir}">${label}</button>`;
    box.innerHTML = (page ? pager(-1, "Попередні фрази") : "") +
      (visible.map(ph => {
        const done = good.has(ph.idx);
        const here = ph.idx === current;
        const state = done ? "Готово" : read.has(ph.idx) ? "Перечитати" : "Без дубля";
        return `<button class="map-row ${status(ph.idx)} ${here ? "current" : ""}" data-i="${ph.idx}" title="${esc(ph.text)}" ${here ? 'aria-current="true"' : ""}>
          <span class="map-number">${String(ph.idx+1).padStart(2,"0")}</span><span class="map-text">${esc(ph.text)}</span>
          <span class="map-status" aria-label="${state}" title="${state}">${icon(done ? "circle-check" : read.has(ph.idx) ? "circle-alert" : here ? "audio-lines" : "circle-dashed")}</span>
        </button>`;
      }).join("") || `<p class="empty">${query ? "Збігів немає" : "Усі фрази записано"}</p>`) +
      (page + 1 < pages ? pager(1, "Наступні фрази") : "");
    const selected = box.querySelector<HTMLElement>(".current");
    if (selected && (changed || follow)) {
      const rel = selected.getBoundingClientRect().top - box.getBoundingClientRect().top;
      if (rel < 0 || rel + selected.offsetHeight > box.clientHeight) {
        box.scrollTop += rel - (box.clientHeight - selected.offsetHeight) / 2;
      }
    }
    const range = p.phrases.slice(Math.max(0, current - 90), current + 91);
    strip.innerHTML = range.map(ph => `<button class="chip ${status(ph.idx)} ${current === ph.idx ? "cur" : ""}" style="--w:${Math.max(1, ph.est_sec).toFixed(1)}" data-i="${ph.idx}" title="${ph.idx + 1}. ${esc(ph.text)}" aria-label="Фраза ${ph.idx + 1}"></button>`).join("");
    const remain = p.phrases.reduce((s, ph) => s + (good.has(ph.idx) ? 0 : ph.est_sec), 0);
    $("b-jump-todo").hidden = good.size === p.phrases.length;
    $("tl-total").innerHTML = `<b>${good.size} з ${p.phrases.length}</b> фраз готово${remain ? `<span>·</span>залишилось ≈ ${fmtTime(remain)}` : " · Усе записано"}`;
  }

  function select(e: MouseEvent) {
    const b = (e.target as Element).closest("button");
    if (b?.dataset.shift) {
      page += Number(b.dataset.shift);
      draw();
      box.scrollTop = 0;
    } else if (b?.dataset.i != null) {
      void guard(api.action("goto", Number(b.dataset.i)));
    }
  }
  strip.addEventListener("click", select);
  box.addEventListener("click", select);
  $("map-search-btn").addEventListener("click", () => showSearch());
  filter.addEventListener("click", () => { todo = !todo; page = 0; draw(true); });
  search.addEventListener("input", () => { page = 0; draw(); box.scrollTop = 0; });
  search.addEventListener("keydown", (e) => {
    if (e.key === "Escape") { e.preventDefault(); showSearch(false); }
    if (e.key === "Enter") { e.preventDefault(); box.querySelector<HTMLElement>(".map-row")?.click(); }
  });

  function reveal() {
    todo = false;
    search.value = "";
    $("map-search-wrap").hidden = true;
    $("map-search-btn").setAttribute("aria-expanded", "false");
    draw(true);
  }
  return { draw, search: () => showSearch(true), reveal };
}
