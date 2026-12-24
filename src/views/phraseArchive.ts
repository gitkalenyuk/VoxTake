import { api, on, type Project } from "../api";
import { ask } from "../dialogs";
import { S, acceptsChanges, listen, refresh } from "../store";
import { $, esc, icon, toast } from "../ui";

export function initPhraseArchive(beforeOpen: () => void, reveal: () => void) {
  const modal = $<HTMLDialogElement>("phrase-archive");
  const button = $<HTMLButtonElement>("map-archive");
  const list = $("archive-lines");
  const error = $("archive-error");
  let session = "";
  let pending = false;

  function render(p: Project) {
    list.innerHTML = (p.archived_phrases ?? []).map((line, i) => {
      const n = line.takes.length;
      const after = line.at ? `Після фрази ${line.at}` : "На початку";
      return `<div class="archived-line">
        <div><small>${after} · Дублі ${n}</small><p>${esc(line.text)}</p></div>
        <button class="btn btn-sm" data-restore-line="${i}">${icon("undo-2")}Повернути</button>
        <button class="btn btn-icon btn-ghost btn-danger" data-purge-line="${i}" aria-label="Видалити назавжди, фраза ${i+1}" title="Видалити назавжди">${icon("trash-2")}</button>
      </div>`;
    }).join("");
  }

  function sync() {
    const n = S.project?.archived_phrases?.length ?? 0;
    button.hidden = !n;
    button.title = `Архів фраз (${n})`;
    button.disabled = !acceptsChanges();
    if (!modal.open) return;
    if (!S.project || S.project.dir !== session || !n || button.disabled) modal.close();
    else if (!pending) render(S.project);
  }

  listen("project", sync);
  listen("state", () => {
    button.disabled = !acceptsChanges();
    if (modal.open && button.disabled) modal.close();
  });
  on("window-hidden", () => { if (modal.open) modal.close(); });
  $("archive-close").onclick = () => modal.close();
  button.onclick = () => {
    if (!S.project || !acceptsChanges() || pending) return;
    beforeOpen();
    session = S.project.dir;
    error.hidden = true;
    render(S.project);
    modal.showModal();
  };
  list.onclick = async e => {
    const action = (e.target as Element).closest("button");
    if (!action || pending || !S.project || S.project.dir !== session || !acceptsChanges()) return;
    const restore = action.dataset.restoreLine != null;
    const i = Number(action.dataset.restoreLine ?? action.dataset.purgeLine);
    const line = S.project.archived_phrases?.[i];
    if (!line) return;
    pending = true;
    error.hidden = true;
    action.disabled = true;
    try {
      if (!restore && !await ask(`«${line.text.slice(0,120)}${line.text.length > 120 ? "…" : ""}»\n\nФраза та файли пов’язаних дублів будуть видалені назавжди. Резервні записи сеансів залишаться. Скасувати цю дію неможливо.`, {
        title: "Видалити фразу назавжди?", kind: "warning", okLabel: "Видалити назавжди", cancelLabel: "Скасувати",
      })) return;
      if (!modal.open || session !== S.project?.dir) return;
      const result = await (restore ? api.restorePhrase(session, line.id) : api.purgePhrase(session, line.id));
      if (result.dir !== S.project?.dir) return;
      S.project = result;
      if (restore) {
        S.state = await api.state();
        modal.close();
        reveal();
        refresh("state");
      }
      refresh("project");
      toast(restore ? "Фразу повернуто до сценарію" : "Фразу видалено з архіву", "ok");
    } catch (reason) {
      if (!modal.open) toast(String(reason));
      error.textContent = String(reason);
      error.hidden = false;
    } finally {
      pending = false;
      action.disabled = false;
      sync();
      if (modal.open) {
        const rows = list.querySelectorAll<HTMLButtonElement>("[data-restore-line]");
        rows[Math.min(i, rows.length - 1)]?.focus();
      } else if (button.hidden) $("b-edit-phrase").focus();
    }
  };
  sync();
}
