import { api, eligible, loudnessTargets, on, type ExportOpts, type ExportResult } from "../api";
import { S, acceptsChanges } from "../store";
import { $, esc, fmtTime, guard, icon, toast } from "../ui";
import * as player from "../player";

const checks = [
  ["highpass", "Фільтр 80 Гц"], ["denoise", "Шумозаглушення"],
  ["debreath", "Зменшення вдихів"], ["cut_pauses", "Скорочення пауз"],
  ["eq", "Тембр за стилем"], ["compress", "Компресія"],
] as const;

export function openExport(done: (result: ExportResult) => void, goTo = (idx: number) => api.action("goto", idx)) {
  const p = S.project;
  if (!p || !acceptsChanges()) return;
  const covered = new Set(p.takes.filter(eligible).map(t => t.phrase));
  const missing = p.phrases.filter(ph => !covered.has(ph.idx));
  if (!covered.size) return toast("Спершу запиши хоча б одну фразу");
  const modal = $<HTMLDialogElement>("export-dialog");
  const opts = S.settings.export;
  const standard = S.style?.loudness.target_lufs ?? -14;
  const target = opts.target_lufs_override ?? standard;
  const levels = loudnessTargets(standard, target);
  const title = `<div class="modal-h"><h3 id="export-heading">Експорт запису</h3><button class="icon-btn" data-dismiss aria-label="Закрити">${icon("x")}</button></div>`;
  modal.innerHTML = title + `<div class="export-body" id="export-fields">
    <div class="export-meta">${icon("file-volume")}<div><b>${esc(p.name)}</b><small>WAV · 24 біти · моно · ${covered.size} з ${p.phrases.length} фраз</small></div></div>
    ${missing.length ? `<div class="export-warning">${icon("circle-alert")}<span>Без вдалого дубля залишились фрази ${missing.slice(0,8).map(ph => ph.idx + 1).join(", ")}${missing.length > 8 ? "…" : ""}. Їх не буде у файлі.</span><button class="text-link" id="export-return">Дочитати</button></div>` : ""}
    <label class="field"><span>Цільова гучність</span>
      <select id="export-lufs">${levels.map(n => `<option value="${n}" ${opts.normalize && n === target ? "selected" : ""}>${n} LUFS${n === standard ? " · за стилем" : ""}</option>`).join("")}
      <option value="off" ${!opts.normalize ? "selected" : ""}>Без нормалізації</option></select>
    </label>
    <div class="export-checks">${checks.map(([key, label]) => `<label><input type="checkbox" data-export="${key}" ${opts[key] ? "checked" : ""}/>${label}</label>`).join("")}</div>
    <label class="switch"><span>Субтитри SRT<small>Таймкоди враховують обрізання та паузи</small></span><input id="export-srt" type="checkbox" ${opts.write_srt ? "checked" : ""}/></label>
    <div class="export-path"><small>${p.final_file ? "Оновити final.wav у папці проєкту" : "Зберегти final.wav у папці проєкту"}</small><div class="path">${esc(p.dir)}</div></div>
    <p id="export-error" role="alert" hidden></p>
  </div>
  <div class="modal-actions" id="export-actions"><button class="btn" data-dismiss>Скасувати</button><button class="btn btn-solid" id="export-render">${icon("download")}${missing.length ? "Експортувати лише готові" : "Експортувати WAV"}</button></div>
  <div class="export-body export-running" id="export-running" hidden>
    <div class="export-meta">${icon("audio-lines")}<div><b>${esc(p.name)}</b><small>WAV · 24 біти · моно</small></div></div>
    <div class="export-report"><span role="status" id="export-stage"></span><b id="export-percent"></b></div>
    <progress id="export-progress" max="100" value="0" aria-labelledby="export-stage"></progress>
    <small>Зміни відбудуться лише після завершення обробки.</small>
    <button class="btn" id="export-cancel">Скасувати експорт</button>
  </div>`;
  const closeButtons = () => modal.querySelectorAll("[data-dismiss]").forEach(b => b.addEventListener("click", () => modal.close()));
  closeButtons();
  $("export-return")?.addEventListener("click", () => {
    modal.close();
    if (p.dir === S.project?.dir) void guard(goTo(missing[0].idx));
  });
  const button = $<HTMLButtonElement>("export-render");
  const cancel = $<HTMLButtonElement>("export-cancel");
  const dismiss = modal.querySelector<HTMLButtonElement>(".modal-h [data-dismiss]")!;
  const progress = $<HTMLProgressElement>("export-progress");
  let cancelling = false;
  const display = (percent: number, stage: string) => {
    progress.value = percent;
    $("export-percent").textContent = percent + "%";
    if (!cancelling) $("export-stage").textContent = stage;
    cancel.disabled = cancelling || percent >= 99;
  };
  cancel.onclick = async () => {
    if (cancel.disabled || cancelling) return;
    cancel.disabled = cancelling = true;
    $("export-stage").textContent = "Скасування…";
    try {
      if (!await api.cancelExport(p.dir)) {
        cancelling = false;
        if (modal.open && !button.hidden && button.isConnected) display(progress.value, "Завершення експорту…");
      }
    } catch (e) {
      cancelling = false;
      cancel.disabled = false;
      toast(String(e));
    }
  };
  button.addEventListener("click", async () => {
    if (!acceptsChanges() || S.project?.dir !== p.dir) {
      modal.close();
      return toast("Стан запису змінився. Відкрий експорт ще раз.");
    }
    const lufs = $<HTMLSelectElement>("export-lufs").value;
    const value: ExportOpts = {
      ...opts, write_srt: $<HTMLInputElement>("export-srt").checked,
      normalize: lufs !== "off", target_lufs_override: lufs === "off" ? null : Number(lufs),
    };
    for (const [k] of checks) value[k] = modal.querySelector<HTMLInputElement>(`[data-export="${k}"]`)!.checked;
    player.stop();
    cancelling = false;
    dismiss.disabled = button.disabled = true;
    $("export-fields").hidden = $("export-actions").hidden = true;
    $("export-running").hidden = false;
    display(0, "Підготовка дублів");
    cancel.disabled = true;
    modal.oncancel = (e) => { e.preventDefault(); cancel.click(); };
    let result: ExportResult;
    let unlisten: (() => void) | undefined;
    try {
      unlisten = await on<{percent: number; stage: string}>("export-progress", ({percent, stage}) => {
        if (progress.isConnected) display(percent, stage);
      });
      cancel.disabled = false;
      cancel.focus();
      result = await api.exportProject(p.dir, value);
    } catch (error) {
      $("export-fields").hidden = $("export-actions").hidden = false;
      $("export-running").hidden = true;
      dismiss.disabled = button.disabled = false;
      $("export-error").textContent = String(error);
      $("export-error").classList.toggle("cancelled", cancelling);
      $("export-error").hidden = false;
      button.focus();
      return;
    } finally { unlisten?.(); modal.oncancel = null; }
    done(result);
    modal.innerHTML = title + `<div class="export-body export-success">
      ${icon("circle-check")}<h2>Запис готовий</h2>
      <b>final.wav${result.srt_path ? " + final.srt" : ""}</b>
      <p>${fmtTime(result.seconds)} · ${result.lufs == null ? "" : `${result.lufs.toFixed(1)} LUFS · `}пік ${result.peak_db.toFixed(1)} дБ</p>
      <small>${esc(result.steps.join(" · "))}</small><div class="path">${esc(result.path)}</div>
    </div><div class="modal-actions"><button class="btn" data-dismiss>Закрити</button><button class="btn btn-solid" id="export-folder">${icon("folder-open")}Показати в папці</button></div>`;
    closeButtons();
    $("export-folder").addEventListener("click", () => guard(api.reveal(result.path)));
    $("export-folder").focus();
  });
  modal.showModal();
}
