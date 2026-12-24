import { api, type ProjectSummary } from "../api";
import { S } from "../store";
import { $, esc, guard, icon } from "../ui";
import { openStudioProject } from "./projects";
import micUrl from "../assets/microphone-lilac.png";

export function initHome(nav: (view: string) => void) {
  const box = $("onboard");
  let previous = "";
  let recent: ProjectSummary[] = [];
  let generation = 0;

  async function load() {
    const id = ++generation;
    const items = await guard(api.projects());
    if (!items || id !== generation) return;
    recent = items.slice(0, 3);
    const list = $("recent-projects");
    if (!list) return;
    list.innerHTML = recent.length
      ? recent.map((p, index) => `<button class="recent-row" data-project="${index}">
          <span class="recent-icon">${icon(p.has_final ? "file-volume" : "file-text")}</span>
          <span class="recent-title"><b>${esc(p.name)}</b><small>${esc(new Date(p.updated ?? p.created).toLocaleDateString("uk-UA", { day: "numeric", month: "long", year: "numeric" }))}</small></span>
          <span class="recent-count">${p.covered} / ${p.phrases} фраз</span>
          ${icon("chevron-right")}
        </button>`).join("")
      : `<div class="recent-empty">${icon("folder-open")}<b>Поки що тут порожньо</b><p>Після першого запису можна буде повернутися до проєкту звідси.</p></div>`;
  }

  box.addEventListener("click", async (event) => {
    const b = (event.target as Element).closest("button");
    if (!b) return;
    if (b.dataset.go) nav(b.dataset.go);
    if (b.dataset.project != null) {
      const item = recent[Number(b.dataset.project)];
      if (item) await openStudioProject(item.dir, nav);
    }
    if (b.id === "try-demo") {
      nav("script");
      window.dispatchEvent(new Event("voxtake:example"));
    }
    if (b.id === "home-mic") {
      if (S.state?.device) await guard(api.micOff());
      else {
        b.disabled = true;
        await guard(api.micOn());
        b.disabled = false;
      }
    }
  });

  function render(force = false) {
    const has = !!S.project;
    box.hidden = has;
    $("stage-grid").hidden = !has;
    $("transport").hidden = !has;
    if (has) { previous = ""; return; }
    const { ready, device, engine, loading_model } = S.state ?? {};
    const key = JSON.stringify([ready, device, engine, loading_model, S.settings.projects_dir, S.hasDraft]);
    if (previous === key && !force) return;
    previous = key;
    const bars = Array.from({ length: 85 }, (_, i) => {
      const height = 4 + Math.pow(Math.sin(i * 0.073), 2) * (38 + Math.sin(i * 1.91) * 21 + Math.cos(i * 0.42) * 19);
      return `<i style="height:${height.toFixed(1)}%;animation-delay:-${(i * .06).toFixed(2)}s"></i>`;
    }).join("");
    box.innerHTML = `<div class="home-content">
      <section class="welcome">
        <div class="welcome-copy">
          <h1>Студія озвучення</h1>
          <p>Додай текст, вибери стиль і читай у своєму темпі. VoxTake підсвітить слова й допоможе вибрати найкращі дублі.</p>
          <div class="row-actions">
            <button class="btn btn-solid" data-go="script">${icon(S.hasDraft ? "pencil" : "plus")}${S.hasDraft ? "Продовжити чернетку" : "Створити проєкт"}</button>
            <button class="btn" id="try-demo">${icon("book-open")}Текст для проби</button>
          </div>
        </div>
        <div class="welcome-art" aria-hidden="true">
          <div class="welcome-wave">${bars}</div><img src="${micUrl}" alt="" draggable="false" />
        </div>
      </section>
      <div class="home-grid">
        <section class="home-panel">
          <div class="side-h"><h3>Останні проєкти</h3><button class="text-link" data-go="projects">Усі проєкти ${icon("arrow-right")}</button></div>
          <div id="recent-projects"></div>
        </section>
        <section class="home-panel">
          <div class="side-h"><h3>Перед записом</h3><small>${Number(!!ready)+Number(!!device)} / 2</small></div>
          <button class="ready-row ${ready ? "done" : ""}" data-go="models">
            <span class="ready-icon">${icon(ready ? "check" : "cpu")}</span>
            <span><b>Розпізнавання</b><small>${loading_model ? "Модель завантажується…" : ready ? esc(engine ?? "") : "Вибрати модель або хмарний сервіс"}</small></span>${icon("chevron-right")}
          </button>
          <button class="ready-row ${device ? "done" : ""}" id="home-mic">
            <span class="ready-icon">${icon(device ? "check" : "mic")}</span>
            <span><b>${device ? "Вимкнути мікрофон" : "Мікрофон"}</b><small>${device ? esc(device) : "Увімкнути й перевірити звук"}</small></span>${icon("chevron-right")}
          </button>
          <div id="home-level" class="home-level" ${device ? "" : "hidden"}><i></i></div>
        </section>
      </div>
    </div>`;
    void load();
  }
  return render;
}
