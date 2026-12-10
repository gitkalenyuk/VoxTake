// Projects: open, rename, search, reveal in the file manager, delete.
import { ask } from "@tauri-apps/plugin-dialog";
import { api, langName, type ProjectSummary } from "../api";
import { $, esc, guard, guessLang, icon, toast } from "../ui";
import { S, healLanguage, refresh, styleOf, syncStyle } from "../store";

export function initProjects(nav: (view: string) => void) {
  let list: ProjectSummary[] = [];
  let query = "";
  let renamingDir: string | null = null;

  $("b-new-project").addEventListener("click", () => nav("script"));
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
          return `<div class="card link ${open ? "is-sel" : ""}" data-dir="${esc(p.dir)}" tabindex="0" role="button" aria-label="Відкрити ${esc(p.name)}">
            <div class="card-acts">
              <button class="btn btn-ghost btn-icon" data-rename title="Перейменувати" aria-label="Перейменувати проєкт">${icon("pencil")}</button>
              <button class="btn btn-ghost btn-icon" data-reveal title="Показати в папці" aria-label="Показати в папці">${icon("folder-open")}</button>
              <button class="btn btn-ghost btn-icon btn-danger" data-del title="Видалити проєкт" aria-label="Видалити проєкт">${icon("trash-2")}</button>
            </div>
            ${
              isRenaming
                ? `<input class="card-rename-input" type="text" value="${esc(p.name)}" aria-label="Нова назва проєкту" />`
                : `<h3>${esc(p.name)}</h3>`
            }
            <div class="sub">${new Date(p.created).toLocaleString("uk-UA", { day: "numeric", month: "long", hour: "2-digit", minute: "2-digit" })}${open ? " · відкритий" : ""}</div>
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
        .join("") + `<button class="card card-new" id="card-new">${icon("plus")}<span>Новий проєкт</span></button>`;

    $("card-new").addEventListener("click", () => nav("script"));
    document.querySelectorAll<HTMLElement>("#project-cards .card[data-dir]").forEach((card) => {
      const dir = card.dataset.dir!;
      const open = async () => {
        if (renamingDir === dir) return;
        if (S.state && S.state.mode !== "idle") return toast("Спершу зупини запис");
        const p = await guard(api.openProject(dir));
        if (!p) return;
        S.project = p;
        S.state = await api.state();
        syncStyle();
        const fixed = await healLanguage(guessLang);
        if (fixed) toast(`Мову проєкту виправлено за текстом: ${langName(fixed).toLowerCase()}`, "info");
        refresh("project");
        refresh("state");
        nav("stage");
      };
      card.addEventListener("click", open);
      card.addEventListener("keydown", (e) => { if (e.key === "Enter" && renamingDir !== dir) open(); });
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
      card.querySelector("[data-rename]")!.addEventListener("click", (e) => {
        e.stopPropagation();
        renamingDir = dir;
        renderCards();
      });
      card.querySelector("[data-reveal]")!.addEventListener("click", (e) => {
        e.stopPropagation();
        guard(api.reveal(dir));
      });
      card.querySelector("[data-del]")!.addEventListener("click", async (e) => {
        e.stopPropagation();
        const name = list.find((x) => x.dir === dir)?.name ?? "";
        if (!(await ask(`Видалити проєкт «${name}» з усіма дублями й final.wav? Це назавжди.`, { title: "VoxTake", kind: "warning", okLabel: "Видалити", cancelLabel: "Скасувати" }))) return;
        if ((await guard(api.deleteProject(dir).then(() => true))) !== true) return;
        if (S.project?.dir === dir) {
          S.project = null;
          S.state = await api.state();
          syncStyle();
          refresh("project");
          refresh("state");
        }
        show();
      });
    });
  }

  async function show() {
    $("projects-dir").textContent = S.settings.projects_dir;
    list = (await guard(api.projects())) ?? [];
    renderCards();
  }

  return { show };
}
