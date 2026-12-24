// The archive is separate from auto-cleaned session backups and discarded takes.
import { ask } from "../dialogs";
import { api, type ProjectSummary } from "../api";
import { $, esc, guard, icon, toast } from "../ui";
import { S, acceptsChanges, activateProject, refresh, styleOf } from "../store";

export async function openStudioProject(dir: string, nav: (view: string) => void) {
  if (!acceptsChanges()) return toast("Зупини запис та дочекайся завершення обробки");
  const project = await guard(api.openProject(dir));
  if (!project) return;
  if (await guard(activateProject(project))) nav("stage");
}

export function initProjects(nav: (view: string) => void) {
  let list: ProjectSummary[] = [];
  let query = "";
  let renamingDir: string | null = null;
  let archived = false;
  let generation = 0;
  let moving = false;

  $("b-new-project").addEventListener("click", () => nav("script"));
  function switchList(archive: boolean) {
    archived = archive;
    renamingDir = null;
    query = $<HTMLInputElement>("project-search").value = "";
    list = [];
    $("project-cards").replaceChildren();
    void show();
  }
  $("b-archive").addEventListener("click", () => { if (!moving) switchList(!archived); });
  $("project-search").addEventListener("input", (e) => {
    query = (e.target as HTMLInputElement).value;
    renderCards();
  });

  function renderCards() {
    const q = query.trim().toLowerCase();
    const shown = list.filter((p) => {
      if (!q) return true;
      const stName = styleOf(p.style_id)?.name.toLowerCase() ?? "";
      return p.name.toLowerCase().includes(q) || stName.includes(q);
    });
    const c = 2 * Math.PI * 22;
    $("project-cards").innerHTML =
      shown
        .map((p) => {
          const frac = p.phrases ? p.covered / p.phrases : 0;
          const open = S.project?.dir === p.dir;
          const stName = styleOf(p.style_id)?.name ?? p.style_id;
          const isRenaming = renamingDir === p.dir;
          return `<div class="card ${archived ? "archived" : "link"} ${open ? "is-sel" : ""}" data-dir="${esc(p.dir)}" role="group" aria-label="${esc(p.name)}">
            <div class="card-acts">
              ${archived
                ? `<button class="btn btn-sm" data-move>${icon("archive-restore")}Відновити</button>`
                : `<button class="btn btn-ghost btn-icon" data-rename title="Перейменувати" aria-label="Перейменувати проєкт">${icon("pencil")}</button>`}
              <button class="btn btn-ghost btn-icon" data-reveal title="Показати в папці" aria-label="Показати в папці">${icon("folder-open")}</button>
              ${archived
                ? `<button class="btn btn-ghost btn-icon btn-danger" data-del title="Видалити назавжди" aria-label="Видалити проєкт назавжди">${icon("trash-2")}</button>`
                : `<button class="btn btn-ghost btn-icon" data-move title="До архіву" aria-label="Перемістити проєкт до архіву">${icon("archive")}</button>`}
            </div>
            ${
              archived ? `<h3>${esc(p.name)}</h3>` : isRenaming
                ? `<input class="card-rename-input" type="text" value="${esc(p.name)}" aria-label="Нова назва проєкту" />`
                : `<h3><button class="card-open" aria-label="Відкрити ${esc(p.name)}">${esc(p.name)}</button></h3>`
            }
            <div class="sub">${new Date(p.updated ?? p.created).toLocaleString("uk-UA", { day: "numeric", month: "long", hour: "2-digit", minute: "2-digit" })}${open ? " · відкритий" : ""}</div>
            <div class="p-tags">
              <span class="tag">${esc(stName)}</span>
              <span class="tag">${esc(p.language || "auto")}</span>
              ${p.avg_score != null ? `<span class="tag good">★ ${p.avg_score}</span>` : ""}
            </div>
            <div class="p-row">
              <svg class="ring" viewBox="0 0 52 52" aria-hidden="true"><circle class="t" cx="26" cy="26" r="22"/><circle class="f" cx="26" cy="26" r="22" stroke-dasharray="${c.toFixed(1)}" stroke-dashoffset="${(c * (1 - frac)).toFixed(1)}"/></svg>
              <div class="p-stat"><span><b>${p.covered}</b> з ${p.phrases} фраз готово · дублів: ${p.takes_count}</span><span>${p.has_final ? "final.wav зібрано" : "final.wav ще не зібрано"}</span></div>
            </div>
          </div>`;
        })
        .join("") + (archived ? "" : `<button class="card card-new" id="card-new">${icon("plus")}<span>Новий проєкт</span></button>`);
    if (!shown.length && (archived || q)) {
      $("project-cards").insertAdjacentHTML("afterbegin", `<div class="card library-empty">${icon(archived ? "archive" : "search")}
        <h3>${q ? "Збігів не знайдено" : "Архів порожній"}</h3>
        <p class="sub">${q ? "Спробуй іншу назву проєкту або стилю." : "Тут можна зберігати завершені проєкти разом з усіма записами."}</p></div>`);
    }

    $("card-new")?.addEventListener("click", () => nav("script"));
    document.querySelectorAll<HTMLElement>("#project-cards .card[data-dir]").forEach((card) => {
      const dir = card.dataset.dir!;
      const open = async () => {
        if (archived || moving || renamingDir === dir) return;
        await openStudioProject(dir, nav);
      };
      card.addEventListener("click", open);
      const renameInput = card.querySelector<HTMLInputElement>(".card-rename-input");
      if (renameInput) {
        renameInput.focus();
        renameInput.select();
        let done = false;
        const commit = async (saveName: boolean) => {
          if (done) return;
          done = true;
          const next = renameInput.value.trim();
          renamingDir = null;
          if (saveName && next) {
            if ((await guard(api.renameProject(dir, next).then(() => true))) === true) {
              const target = list.find((x) => x.dir === dir);
              if (target) target.name = next;
              if (S.project?.dir === dir) {
                S.project.name = next;
                refresh("project");
              }
              toast("Проєкт перейменовано", "ok");
            }
          }
          renderCards();
        };
        renameInput.addEventListener("click", (e) => e.stopPropagation());
        renameInput.addEventListener("keydown", (e) => {
          e.stopPropagation();
          if (e.key === "Enter") commit(true);
          else if (e.key === "Escape") commit(false);
        });
        renameInput.addEventListener("blur", () => commit(true));
      }
      card.querySelector("[data-rename]")?.addEventListener("click", (e) => {
        e.stopPropagation();
        renamingDir = dir;
        renderCards();
      });
      card.querySelector("[data-reveal]")!.addEventListener("click", (e) => {
        e.stopPropagation();
        guard(api.reveal(dir));
      });
      card.querySelector("[data-move]")!.addEventListener("click", async (e) => {
        e.stopPropagation();
        if (moving) return;
        if (!acceptsChanges()) return toast("Зупини запис та дочекайся завершення обробки");
        const restore = archived;
        const current = S.project?.dir === dir;
        const name = list.find((x) => x.dir === dir)?.name ?? "";
        moving = true;
        try {
          if (!restore && !(await ask(`Перемістити «${name}» з усіма записами до архіву? Повернути проєкт можна в будь-який час.`, { title: "Архів проєктів", okLabel: "До архіву", cancelLabel: "Скасувати" }))) return;
          if (!await guard(api.moveProject(dir, restore).then(() => true))) return;
          if (current) await activateProject(null);
          toast(restore ? "Проєкт відновлено" : "Проєкт переміщено до архіву", "ok");
          if (restore) switchList(false);
          else await show();
        } finally { moving = false; }
      });
      card.querySelector("[data-del]")?.addEventListener("click", async (e) => {
        e.stopPropagation();
        if (!archived || moving) return;
        const name = list.find((x) => x.dir === dir)?.name ?? "";
        moving = true;
        try {
          if (!(await ask(`Видалити всю папку «${name}», разом з дублями, резервними записами й іншими файлами? Цю дію неможливо скасувати.`, { title: "Остаточне видалення", kind: "warning", okLabel: "Видалити назавжди", cancelLabel: "Скасувати" }))) return;
          if (await guard(api.deleteProject(dir).then(() => true))) await show();
        } finally { moving = false; }
      });
    });
  }

  async function show() {
    const id = ++generation;
    $("projects-heading").textContent = archived ? "Архів" : "Проєкти";
    $("projects-dir").textContent = archived ? "Записи зберігаються без автоочищення" : S.settings.projects_dir;
    $("b-archive").innerHTML = archived ? icon("chevron-left") + "До проєктів" : icon("archive") + "Архів";
    $("b-archive").setAttribute("aria-pressed", String(archived));
    const result = await guard(api.projects(archived));
    if (id !== generation) return;
    list = result ?? [];
    renderCards();
  }

  return { show, leave() { generation++; archived = false; renamingDir = null; } };
}
