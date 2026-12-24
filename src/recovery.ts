// Restore one phrase from a safety recording. Select the minute first, then
// use the same keyboard and waveform controls as the normal take editor.
import { api, type Project, type Recording } from "./api";
import { S, acceptsChanges } from "./store";
import { $, clock, esc, guard, icon } from "./ui";
import { cancelTrim, openTrim } from "./trim";
import * as player from "./player";

let generation = 0;

export function cancelRecovery() {
  generation++;
  const dialog = $<HTMLDialogElement>("recover-dialog");
  if (dialog.open) dialog.close();
}

function labelFor(item: Recording) {
  const match = /^session-(\d{4})(\d{2})(\d{2})-(\d{2})(\d{2})(\d{2})/.exec(item.file);
  const title = match ? `${match[3]}.${match[2]}.${match[1]} · ${match[4]}:${match[5]}:${match[6]}` : item.file;
  return `${title} · ${clock(item.seconds)} · ${item.sample_rate / 1000} кГц`;
}

export async function openRecovery(project: Project, update: (project: Project, phrase: number) => void) {
  if (!acceptsChanges()) return;
  const dialog = $<HTMLDialogElement>("recover-dialog");
  if (dialog.open) return;
  const token = ++generation;
  player.stop();
  const items = await guard(api.recordings(project.dir));
  if (!items || token !== generation || project.dir !== S.state?.project_dir || !acceptsChanges()) return;
  const header = `<div class="modal-h"><h3 id="recover-heading">${icon("history")}Резервні записи</h3>
    <button class="icon-btn" data-close aria-label="Закрити">${icon("x")}</button></div>`;
  const retention = S.settings.trash_days ? `Автоочищення через ${S.settings.trash_days} дн.` : "Автоочищення вимкнено.";
  const selected = Math.min(S.state?.phrase ?? 0, project.phrases.length - 1);
  dialog.innerHTML = header + (items.length ? `<div class="export-body recovery-body">
    <p>Поверни пропущені слова або цілу фразу. Оригінал у папці raw залишиться без змін.</p>
    <label class="field"><span>Запис сеансу</span><select id="raw-session">${items.map((r,i) =>
      `<option value="${i}">${esc(labelFor(r))}</option>`).join("")}</select></label>
    <label class="field" id="raw-section"><span>Частина запису</span><select id="raw-window"></select></label>
    <label class="field"><span>Фраза для нового дубля</span><select id="raw-phrase">${project.phrases.map(p =>
      `<option value="${p.idx}" ${p.idx === selected ? "selected" : ""}>${p.idx+1} · ${esc(p.text.slice(0,100))}</option>`).join("")}</select></label>
    <small>${retention} Відновлені дублі зберігаються окремо.</small>
  </div>
  <div class="modal-actions"><button class="btn" data-close>Скасувати</button>
    <button class="btn btn-solid" id="raw-next">Вибрати фрагмент ${icon("arrow-right")}</button></div>`
    : `<div class="export-body recovery-body"><p>У проєкті ще немає доступних резервних записів.</p>
       <small>У налаштуваннях запису ввімкни «Зберігати запис усього сеансу». ${retention}</small></div>
       <div class="modal-actions"><button class="btn" data-close>Закрити</button></div>`);
  for (const b of dialog.querySelectorAll<HTMLButtonElement>("[data-close]")) b.onclick = () => dialog.close();
  dialog.onclose = () => { if (token === generation) { ++generation; cancelTrim(); } };
  dialog.showModal();
  if (!items.length) return;
  const session = $<HTMLSelectElement>("raw-session");
  const period = $<HTMLSelectElement>("raw-window");
  const phrase = $<HTMLSelectElement>("raw-phrase");
  const next = $<HTMLButtonElement>("raw-next");
  function listWindows() {
    const item = items![session.selectedIndex];
    period.replaceChildren();
    // Adjacent minutes overlap by 15 s so a phrase can straddle the boundary.
    for (let begin = 0; begin < item.seconds; begin += 45) {
      const end = Math.min(begin + 60, item.seconds);
      period.add(new Option(`${clock(begin)} – ${clock(end)}`, String(begin)));
      if (end === item.seconds) break;
    }
    $("raw-section").hidden = period.options.length === 1;
  }
  session.onchange = listWindows;
  listWindows();
  next.onclick = async () => {
    if (next.disabled || !acceptsChanges()) return;
    const target = Number(phrase.value);
    const item = items[session.selectedIndex];
    const start = Number(period.value);
    const end = Math.min(start + 60, item.seconds);
    const controls = [next, session, phrase, period];
    controls.forEach(b => b.disabled = true);
    try {
      await openTrim(project, { phrase:target, id:"", cuts:[] }, p => {
        dialog.close();
        update(p, target);
      }, {file:item.file, start, end});
    } finally { controls.forEach(b => b.disabled = false); }
  };
}
