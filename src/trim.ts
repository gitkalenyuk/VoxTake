// The original WAV stays untouched. Preview and export share the Rust edit renderer.
import { api, isTauri, type ClipEdit, type Project, type TakeMeta, type Segment } from "./api";
import { S, acceptsChanges } from "./store";
import { $, esc, guard, icon, toast } from "./ui";
import { drawWave } from "./visual";
import { sourceTime } from "./waveforms";
import * as player from "./player";

type Edge = "start" | "end";
const edges: Edge[] = ["start", "end"];
const seconds = (value: number) => value.toLocaleString("uk", { minimumFractionDigits: 2, maximumFractionDigits: 2 }) + " с";
let generation = 0;

export function cancelTrim() {
  ++generation;
  const dialog = $<HTMLDialogElement>("trim-dialog");
  if (dialog.open) { player.stop(); dialog.close(); }
}

export async function openTrim(
  project: Project,
  take: Pick<TakeMeta, "id" | "phrase" | "cuts" | "edit" | "missing">,
  update: (project: Project) => void,
  segment?: Segment,
) {
  if (!acceptsChanges() || take.missing) return;
  const dialog = $<HTMLDialogElement>("trim-dialog");
  if (dialog.open) return;
  const request = ++generation;
  const { dir } = project;
  const { id } = take;
  player.stop();
  const data = await guard(segment ? api.recordingPeaks(dir, segment) : api.takePeaks(dir, id, 740));
  if (!data || request !== generation || dir !== S.project?.dir || !acceptsChanges()) return;
  if (!data.seconds) return toast("У файлі немає звуку");
  const duration = data.seconds;
  const offset = segment?.start ?? 0;
  const originalLabel = segment ? "Весь відрізок" : "Оригінал";
  const min = Math.min(duration, .05);
  let edit: ClipEdit = { ...(take.edit ?? data.automatic) };
  let saving = false;
  let playing = "";
  let frame = 0;
  let audition = 0;
  const title = `Фраза ${take.phrase+1} · ${segment ? "Резервний запис" : "Дубль " + (Number(id.split("-t")[1]) || id)}`;
  const boundary = (key: Edge, name: string) => `<label>${name}, с
    <input type="number" step="0.01" min="${offset}" max="${offset + duration}" id="trim-${key}" inputmode="decimal" />
    </label>`;
  const handle = (key: Edge, name: string) => `<button type="button" class="trim-handle" data-edge="${key}" role="slider" aria-label="${name}" title="${name} · ← → 0,01 с · Shift 0,1 с"></button>`;
  dialog.innerHTML = `<div class="modal-h"><h3 id="trim-heading">${icon("scissors")}${segment ? "Вибір фрагмента" : "Межі дубля"}</h3>
      <button class="icon-btn" data-close aria-label="Закрити">${icon("x")}</button></div>
    <div class="trim-body">
      <div class="trim-heading"><strong>${esc(title)}</strong><span>${originalLabel} · ${seconds(duration)}</span></div>
      <p class="trim-script">${esc(project.phrases[take.phrase].text)}</p>
      <div class="trim-wave" id="trim-wave">
        <div class="trim-keep" id="trim-keep"></div>
        <canvas aria-hidden="true" id="trim-canvas"></canvas>
        ${handle("start", "Початок фрагмента")}${handle("end", "Кінець фрагмента")}
        <i id="trim-cursor" hidden></i>
      </div>
      <div class="trim-ruler" aria-hidden="true">${[0,.25,.5,.75,1].map(r => `<span>${seconds(offset + r*duration)}</span>`).join("")}</div>
      <div class="trim-controls">${boundary("start","Початок")}${boundary("end","Кінець")}
        <output id="trim-length"></output><button class="btn btn-sm" id="trim-reset">${icon("rotate-ccw")}${segment ? "Скинути" : "Автомежі"}</button>
      </div>
      ${take.cuts.length ? `<label class="switch"><span>Вирізати повтори · ${take.cuts.length}</span><input id="trim-cuts" type="checkbox" /></label>` : ""}
      <p class="trim-hint">${segment ? "Виділи потрібні слова. VoxTake збереже їх окремим дублем без автоматичної оцінки. Якщо це перший вдалий дубль, він увійде у фінал." : "Перетягни межі або посунь їх стрілками. Оригінал залишиться в папці проєкту."}</p>
      <p role="alert" id="trim-error" hidden></p>
    </div>
    <div class="modal-actions"><div class="trim-listen">
      <button class="btn" id="trim-original">${icon("play")}${originalLabel}</button><button class="btn" id="trim-preview">${icon("play")}Фрагмент</button>
    </div><button class="btn btn-ghost" data-close>${segment ? "Назад" : "Скасувати"}</button>
    <button class="btn btn-solid" id="trim-save">${icon("check")}${segment ? "Додати дубль" : "Застосувати"}</button></div>`;

  const wave = $("trim-wave");
  const canvas = $<HTMLCanvasElement>("trim-canvas");
  const keep = $("trim-keep");
  const cursor = $("trim-cursor");
  const check = $<HTMLInputElement>("trim-cuts");
  const error = $("trim-error");
  const save = $<HTMLButtonElement>("trim-save");
  const handles = edges.map(key => dialog.querySelector<HTMLElement>(`[data-edge="${key}"]`)!);
  const fields = edges.map(key => $<HTMLInputElement>("trim-" + key));
  const pct = (v: number) => (v * 100 / duration) + "%";
  const cuts = () => edit.cut_repeats ? take.cuts : [];
  const selection = (source: Segment) => ({
    file: source.file, start: offset + edit.start, end: Math.min(source.end, offset + edit.end),
  });

  function draw() {
    keep.style.left = handles[0].style.left = pct(edit.start);
    keep.style.right = pct(duration - edit.end);
    handles[1].style.left = pct(edit.end);
    drawWave(canvas, data!.peaks, duration, [edit.start,edit.end], cuts());
  }

  function render(activeField?: HTMLInputElement) {
    for (const [i,key] of edges.entries()) {
      const position = offset + edit[key];
      if (fields[i] !== activeField) fields[i].value = position.toFixed(2);
      handles[i].setAttribute("aria-valuenow", position.toFixed(3));
      handles[i].setAttribute("aria-valuetext", seconds(position));
      handles[i].setAttribute("aria-valuemin", String(offset + (key === "start" ? 0 : edit.start + min)));
      handles[i].setAttribute("aria-valuemax", String(offset + (key === "start" ? edit.end - min : duration)));
    }
    if (check) check.checked = edit.cut_repeats;
    $("trim-length").textContent = "Між межами · " + seconds(edit.end - edit.start);
    error.hidden = true;
    draw();
  }

  function stop() {
    ++audition;
    player.stop();
    cancelAnimationFrame(frame);
    cursor.hidden = true;
    playing = "";
    if (!isTauri) return;
    for (const [id,label] of [["original",originalLabel], ["preview","Фрагмент"]]) {
      $("trim-" + id).innerHTML = icon("play") + label;
    }
  }

  function move(edge: Edge, time: number, field?: HTMLInputElement) {
    if (!Number.isFinite(time) || saving) return;
    if (playing) stop();
    time = Math.round(time * 1000) / 1000;
    if (edge === "start") edit.start = Math.max(0, Math.min(time, edit.end - min));
    else edit.end = Math.min(duration, Math.max(time, edit.start + min));
    render(field);
  }

  for (const [i,key] of edges.entries()) {
    const field = fields[i];
    field.oninput = () => move(key, field.valueAsNumber - offset, field);
    field.onblur = () => { field.value = (offset + edit[key]).toFixed(2); };
    handles[i].onkeydown = event => {
      const delta = event.shiftKey ? .1 : .01;
      const next = ({ ArrowLeft:edit[key] - delta, ArrowRight:edit[key] + delta, Home:0, End:duration } as Record<string,number>)[event.key];
      if (next === undefined) return;
      event.preventDefault();
      move(key, next);
    };
  }
  let drag: Edge | undefined;
  const at = (e: PointerEvent) => {
    const box = wave.getBoundingClientRect();
    return (e.clientX - box.left) * duration / box.width;
  };
  wave.onpointerdown = e => {
    if (saving || e.button !== 0 || !e.isPrimary) return;
    const edge = (e.target as HTMLElement).dataset.edge as Edge | undefined;
    drag = edge ?? (at(e) < (edit.start + edit.end) / 2 ? "start" : "end");
    wave.setPointerCapture(e.pointerId);
    handles[drag === "start" ? 0 : 1].focus({preventScroll:true});
    if (!edge) move(drag, at(e));
  };
  wave.onpointermove = e => { if (drag && wave.hasPointerCapture(e.pointerId)) move(drag, at(e)); };
  wave.onlostpointercapture = () => { drag = undefined; };
  if (check) check.onchange = () => { stop(); edit.cut_repeats = check.checked; render(); };
  $("trim-reset").onclick = () => { stop(); edit = { ...data.automatic }; render(); };

  async function listen(whole: boolean) {
    if (saving || !acceptsChanges() || dir !== S.project?.dir) return;
    const mode = whole ? "original" : "preview";
    const toggle = playing === mode;
    stop();
    if (toggle) return;
    const token = ++audition;
    playing = mode;
    $("trim-" + mode).innerHTML = icon("square") + "Зупинити";
    const audio = await player.playRequest(
      () => segment ? api.recordingAudio(dir, whole ? segment : selection(segment))
        : api.takeAudio(dir, id, whole, whole ? undefined : { ...edit }),
      "audio/wav", () => { if (audition === token) stop(); },
    );
    if (token !== audition || !dialog.open) return;
    if (!audio) {
      stop();
      error.textContent = "Не вдалося відтворити. Перевір межі фрагмента та доступність WAV.";
      error.hidden = false;
      return;
    }
    const preview = { ...data!, ...edit, cuts: cuts() };
    function tick() {
      if (!audio || token !== audition || !dialog.open) return;
      const t = whole ? audio.currentTime : sourceTime(preview, audio.currentTime);
      cursor.style.left = pct(t);
      cursor.hidden = false;
      frame = requestAnimationFrame(tick);
    }
    tick();
  }
  $("trim-original").onclick = () => void listen(true);
  $("trim-preview").onclick = () => void listen(false);
  if (!isTauri) {
    dialog.querySelector<HTMLElement>(".trim-listen")!.innerHTML = "<small>Звук доступний у застосунку</small>";
  }
  const resize = new ResizeObserver(draw);
  resize.observe(wave);
  dialog.oncancel = e => { if (saving) e.preventDefault(); };
  dialog.onclose = () => {
    resize.disconnect();
    ++audition;
    cancelAnimationFrame(frame);
    player.stop();
  };
  dialog.querySelectorAll<HTMLButtonElement>("[data-close]").forEach(b => b.onclick = () => { if (!saving) dialog.close(); });
  save.onclick = async () => {
    if (saving || !acceptsChanges() || dir !== S.project?.dir) return;
    if (isTauri) stop();
    saving = true;
    const controls = dialog.querySelectorAll<HTMLInputElement | HTMLButtonElement>("input,button");
    controls.forEach(el => { el.disabled = true; });
    const auto = data.automatic;
    const same = Math.abs(edit.start-auto.start) < .0001 && Math.abs(edit.end-auto.end) < .0001 && edit.cut_repeats === auto.cut_repeats;
    try {
      const updated = segment
        ? await api.recoverRecording(dir, selection(segment), take.phrase, project.phrases[take.phrase].text)
        : await api.editTake(dir, id, same ? null : { ...edit });
      if (request === generation && updated.dir === S.state?.project_dir) {
        dialog.close();
        update(updated);
        toast(segment ? "Дубль додано з резервного запису" : same ? "Автоматичні межі відновлено" : "Межі дубля збережено", "ok");
      }
    } catch (reason) {
      error.textContent = String(reason);
      error.hidden = false;
    } finally {
      saving = false;
      controls.forEach(el => { el.disabled = false; });
    }
  };
  dialog.showModal();
  render();
}
