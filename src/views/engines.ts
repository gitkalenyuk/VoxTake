// Recognition: hardware and GPU set-up, the engine that judges takes, local models, cloud providers.
import { openUrl } from "@tauri-apps/plugin-opener";
import { ask } from "../dialogs";
import { api, isTauri, on, type HardwareReport, type ModelInfo, type ProviderInfo } from "../api";
import { $, esc, guard, icon, toast } from "../ui";
import { S, acceptsChanges, listen, refresh, saveSettings } from "../store";

export function initEngines() {
  let report: HardwareReport | null = null;
  let busy = false;
  let active = false;
  let modelsRequest = 0;
  let providersRequest = 0;
  let hardwareRequest = 0;
  let loading = false;
  let selecting = false;
  function enableControls() {
    const locked = !acceptsChanges() || !!S.state?.loading_model || busy || selecting;
    for (const button of document.querySelectorAll<HTMLButtonElement>("#models-local [data-use], #models-local [data-del], #gpu-install, #gpu-off, #gpu-remove, #eng-select, #models-cloud [data-save], #models-cloud [data-forget]")) {
      button.disabled = locked || button.hasAttribute("data-current") || (!isTauri && button.hasAttribute("data-save"));
    }
  }
  listen("state", () => {
    if (!active) return;
    if (loading && !S.state?.loading_model) void drawModels();
    const changed = loading !== !!S.state?.loading_model;
    loading = !!S.state?.loading_model;
    if (report && (changed || (S.state?.recognizer_device != null && report.device !== S.state.recognizer_device))) {
      report.device = S.state?.recognizer_device ?? report.device;
      drawAccel();
    }
    enableControls();
  });
  let progress = { stage: "", done: 0, total: 0 };
  const installing = new Map<string, { done: number; total: number }>();
  const STAGES: Record<string, string> = {
    download: "Завантажую бібліотеки CUDA із сервера NVIDIA",
    verify: "Перевіряю контрольну суму",
    unpack: "Розпаковую",
    done: "Запускаю модель на відеокарті",
  };

  async function syncState() {
    S.state = await api.state();
    S.settings = await api.settings();
    refresh("settings");
    refresh("state");
  }

  // ---------- acceleration ----------
  async function loadAccel() {
    if (!report) $("accel").innerHTML = `<div><p><span class="spin"></span> Визначаю процесор і відеокарту…</p></div>`;
    const request = ++hardwareRequest;
    const r = await guard(api.hardware());
    if (request !== hardwareRequest) return;
    if (r) report = r;
    else if (!report) $("accel").innerHTML = "<p>Не вдалося визначити обладнання. Моделі можна обрати нижче.</p>";
    drawAccel();
    drawModels();
  }

  function drawAccel() {
    if (!report) return;
    const { hardware: hw, plan } = report;
    const device = S.state?.recognizer_device ?? report.device;
    const onGpu = !!device && device !== "CPU";
    const gpus = hw.gpus.length
      ? hw.gpus.map((g) => `${esc(g.name)}${g.vram_mb ? ` · ${Math.round(g.vram_mb / 1024)} ГБ` : ""}${g.driver ? ` · драйвер ${esc(g.driver)}` : ""}`).join("<br>")
      : "не знайдено";
    const pct = progress.total ? (progress.done / progress.total) * 100 : 0;
    const canInstall = (plan.installable || (plan.installed && plan.worker_found)) && !(plan.installed && onGpu);
    const act = busy
      ? `<div class="stage">${STAGES[progress.stage] ?? "Готую"}${progress.total && progress.stage === "download" ? ` · ${(progress.done / 1048576).toFixed(0)} з ${(progress.total / 1048576).toFixed(0)} МБ` : ""}</div><div class="bar"><i style="width:${pct.toFixed(1)}%"></i></div>`
      : `<div class="acts">
          ${canInstall ? `<button class="btn btn-solid" id="gpu-install">${icon("zap")}${plan.installed ? "Увімкнути відеокарту" : `Налаштувати відеокарту${plan.download_mb ? ` · ${plan.download_mb} МБ` : ""}`}</button>` : ""}
          ${plan.action_url ? `<button class="btn btn-solid" id="gpu-url">${icon("external-link")}Оновити драйвер</button>` : ""}
          ${(onGpu || (S.settings.use_gpu && plan.installed)) && plan.backend !== "metal" ? `<button class="btn" id="gpu-off">Перейти на CPU</button>` : ""}
          ${!onGpu && !S.settings.use_gpu && plan.installed && plan.backend === "cuda" ? `<button class="btn btn-ghost btn-danger" id="gpu-remove">Видалити CUDA…</button>` : ""}
          <button class="btn btn-ghost" id="gpu-recheck">${icon("refresh-cw")}Перевірити ще раз</button>
        </div>`;
    $("accel").innerHTML = `
      <div>
        <div class="now"><span class="led ${onGpu ? "on" : ""}"></span>${S.state?.loading_model ? "Завантаження моделі…" : S.state?.model_ready ? `Розпізнавання · ${onGpu ? esc(device) : "CPU"}` : "Модель не активна"}</div>
        <h3>${esc(plan.title)}</h3>
        <p>${esc(plan.detail)} Рекомендована модель для цього пристрою <b>${esc(plan.recommended_model)}</b>.</p>
        ${act}
      </div>
      <dl class="hw">
        <dt>Система</dt><dd>${esc(hw.os)} ${esc(hw.arch)}</dd>
        <dt>Процесор</dt><dd>${esc(hw.cpu || "—")} · ${hw.threads} потоків</dd>
        <dt>Пам'ять</dt><dd>${hw.ram_gb ? `${hw.ram_gb} ГБ` : "—"}</dd>
        <dt>Відеокарта</dt><dd>${gpus}</dd>
        ${hw.gpus[0]?.cuda ? `<dt>CUDA драйвера</dt><dd>до ${esc(hw.gpus[0].cuda)}</dd>` : ""}
      </dl>`;
    document.getElementById("gpu-install")?.addEventListener("click", async () => {
      busy = true;
      progress = { stage: "", done: 0, total: 0 };
      drawAccel();
      const msg = await guard(api.installGpu());
      busy = false;
      if (msg) toast(msg, "ok", 5000);
      await syncState();
      loadAccel();
    });
    async function disableGpu(uninstall: boolean) {
      if (busy) return;
      if (uninstall && !await ask("Видалити локальні бібліотеки CUDA, які встановила VoxTake? Для GPU їх знадобиться завантажити знову.", { title: "Видалити CUDA", okLabel: "Видалити", cancelLabel: "Скасувати", kind: "warning" })) return;
      busy = true;
      enableControls();
      try {
        await api.removeGpu(uninstall);
        toast(uninstall ? "Локальні бібліотеки CUDA видалено" : "Увімкнено CPU. Бібліотеки GPU залишились на диску.", "ok");
        await syncState();
      } catch (e) { toast(String(e)); }
      finally { busy = false; enableControls(); void loadAccel(); }
    }
    document.getElementById("gpu-off")?.addEventListener("click", () => disableGpu(false));
    document.getElementById("gpu-remove")?.addEventListener("click", () => disableGpu(true));
    document.getElementById("gpu-url")?.addEventListener("click", () => {
      if (plan.action_url && isTauri) void guard(openUrl(plan.action_url));
    });
    enableControls();
    document.getElementById("gpu-recheck")?.addEventListener("click", loadAccel);
  }

  on<{ stage: string; done: number; total: number }>("gpu-progress", (p) => {
    progress = p;
    if (busy) drawAccel();
  });

  // ---------- local models ----------
  function progressText(p: {done: number; total: number}) {
    if (!p.total) return "З’єднуюсь…";
    if (p.done === p.total) return "Перевіряю…";
    return `${(p.done / 1048576).toFixed(0)} з ${(p.total / 1048576).toFixed(0)} МБ`;
  }

  on<{ id: string; done: number; total: number }>("model-progress", (p) => {
    if (!installing.has(p.id)) return; // A queued event can arrive after cancellation.
    installing.set(p.id, { done: p.done, total: p.total });
    const row = document.querySelector<HTMLElement>(`[data-prog="${p.id}"]`);
    if (row) {
      const percent = p.total ? 100 * p.done / p.total : 0;
      row.setAttribute("aria-valuenow", String(Math.round(percent)));
      row.querySelector<HTMLElement>("i")!.style.width = `${percent}%`;
      row.querySelector("span")!.textContent = progressText(p);
    }
  });

  async function drawModels() {
    const request = ++modelsRequest;
    const list: ModelInfo[] = (await guard(api.models())) ?? [];
    if (request !== modelsRequest) return;
    const rec = report?.plan.recommended_model;
    $("models-local").innerHTML = list
      .map((m) => {
        const inUse = m.installed && S.settings.stt_model === m.id && S.state?.model_ready;
        const st = installing.get(m.id);
        const pct = st?.total ? Math.round(st.done / st.total * 100) : 0;
        const acts = st
          ? `<div class="prog" data-prog="${m.id}" role="progressbar" aria-valuenow="${pct}" aria-label="Завантаження ${esc(m.name)}"><div class="bar"><i style="width:${pct}%"></i></div><span>${progressText(st)}</span></div>
             <button class="btn btn-ghost btn-icon" data-stop-install="${m.id}" aria-label="Скасувати завантаження ${esc(m.name)}" title="Скасувати завантаження">${icon("x")}</button>`
          : m.incomplete ? `<button class="btn btn-sm btn-danger" data-del="${m.id}">${icon("trash-2")}Видалити неповний файл</button>`
          : m.installed
            ? `${inUse ? '<span class="tag good">працює</span>' : `<button class="btn btn-sm" data-use="${m.id}">Обрати</button>`}<button class="btn btn-ghost btn-icon btn-danger" data-del="${m.id}" ${inUse ? "data-current disabled" : ""} title="Видалити з диска" aria-label="Видалити ${esc(m.name)}">${icon("trash-2")}</button>`
            : `<button class="btn btn-sm" data-inst="${m.id}">${icon("download")}Встановити</button>`;
        return `<div class="row ${inUse ? "in-use" : ""}"><div><div class="name">${esc(m.name)}${m.id === rec ? '<span class="tag accent">радимо для цього ПК</span>' : ""}</div><div class="note">${esc(m.note)}</div></div><div class="size">${m.size_mb} МБ</div><div class="acts">${acts}</div></div>`;
      })
      .join("");
    const box = $("models-local");
    enableControls();
    box.querySelectorAll<HTMLElement>("[data-inst]").forEach((b) =>
      b.addEventListener("click", async () => {
        const id = b.dataset.inst!;
        if (installing.has(id)) return;
        b.setAttribute("disabled", "");
        installing.set(id, { done: 0, total: 0 });
        drawModels();
        const ok = await guard(api.installModel(id));
        installing.delete(id);
        if (ok === false) toast("Завантаження скасовано", "info");
        if (ok) {
          // the first model becomes the working one right away
          if (!S.state?.model_ready && !S.state?.loading_model && acceptsChanges()) {
            if (await guard(api.useModel(id).then(() => true))) toast("Модель встановлена й працює", "ok");
          } else toast("Модель завантажена та перевірена", "ok");
          await syncState();
        }
        drawModels();
        if (ok) loadAccel();
      }),
    );
    box.querySelectorAll<HTMLButtonElement>("[data-stop-install]").forEach(b =>
      b.addEventListener("click", async () => {
        b.disabled = true;
        if (!await guard(api.cancelModelInstall(b.dataset.stopInstall!))) b.disabled = false;
      }),
    );
    box.querySelectorAll<HTMLElement>("[data-use]").forEach((b) =>
      b.addEventListener("click", async () => {
        if (selecting) return;
        selecting = true;
        enableControls();
        b.innerHTML = `<span class="spin"></span>`;
        try {
          await api.useModel(b.dataset.use!);
          await syncState();
        } catch (e) { toast(String(e)); }
        finally { selecting = false; void drawModels(); void loadAccel(); }
      }),
    );
    box.querySelectorAll<HTMLElement>("[data-del]").forEach((b) =>
      b.addEventListener("click", async () => {
        if (S.settings.stt_model === b.dataset.del && S.state?.model_ready) return toast("Ця модель зараз працює. Спершу обери іншу.");
        if (!await ask(`Видалити Whisper ${b.dataset.del} з диска? Модель можна завантажити знову.`, { title: "Модель", kind: "warning", okLabel: "Видалити", cancelLabel: "Скасувати" })) return;
        await guard(api.deleteModel(b.dataset.del!));
        drawModels();
      }),
    );
  }

  // ---------- engine choice and cloud ----------
  async function drawCloud() {
    const request = ++providersRequest;
    const providers: ProviderInfo[] = (await guard(api.providers())) ?? [];
    if (request !== providersRequest || !active) return;
    const s = S.settings;
    const sel = $("eng-select") as HTMLSelectElement;
    sel.innerHTML = `<option value="local">Локальна модель Whisper</option>` + providers.map((p) => `<option value="${p.id}" ${p.has_key ? "" : "disabled"}>${esc(p.name)}${p.has_key ? "" : " (додай ключ)"}</option>`).join("");
    sel.value = providers.some((p) => p.id === s.stt_engine && p.has_key) ? s.stt_engine : "local";
    $("models-cloud").innerHTML = providers
      .map((p) => {
        const cfg = s.cloud[p.id] ?? { model: p.models[0], region: "" };
        return `<div class="row provider ${s.stt_engine === p.id ? "in-use" : ""}" data-p="${p.id}">
          <div><div class="name">${esc(p.name)}${p.has_key ? '<span class="tag good">ключ збережено</span>' : ""}</div><div class="note">${esc(p.note)}</div></div>
          <div class="fields ${p.needs_region ? "region" : ""}">
            <input type="password" data-k ${isTauri ? "" : "disabled"} placeholder="${!isTauri ? "Лише в програмі" : p.has_key ? "Замінити ключ" : "API-ключ"}" aria-label="Ключ ${esc(p.name)}" autocomplete="off" />
            ${p.needs_region ? `<input type="text" data-r value="${esc(cfg.region)}" placeholder="регіон" aria-label="Регіон" />` : ""}
            <select data-m aria-label="Модель">${p.models.map((m) => `<option ${m === cfg.model ? "selected" : ""}>${m}</option>`).join("")}</select>
          </div>
          <div class="acts" style="min-width:0">
            <button class="btn btn-sm" data-save>Зберегти</button>
            <button class="btn btn-sm btn-ghost" data-test title="Надіслати секунду тиші зі збереженими налаштуваннями" ${p.has_key ? "" : "disabled"}>Перевірити</button>
            ${p.has_key ? `<button class="btn btn-ghost btn-icon btn-danger" data-forget title="Забути ключ" aria-label="Забути ключ">${icon("trash-2")}</button>` : ""}
          </div>
        </div>`;
      })
      .join("");
    enableControls();
    document.querySelectorAll<HTMLElement>(".row.provider").forEach((row) => {
      const id = row.dataset.p!;
      row.querySelector("[data-save]")!.addEventListener("click", async () => {
        const key = (row.querySelector("[data-k]") as HTMLInputElement).value.trim();
        const model = (row.querySelector("[data-m]") as HTMLSelectElement).value;
        const region = (row.querySelector("[data-r]") as HTMLInputElement | null)?.value.trim() ?? "";
        if (id === "azure" && !/^[a-z0-9-]{1,63}$/i.test(region)) return toast("Вкажи регіон Azure, наприклад westeurope");
        if (key && !(await guard(api.setCloudKey(id, key).then(() => true)))) return;
        if (key) row.querySelector<HTMLInputElement>("[data-k]")!.value = "";
        if (!(await guard(saveSettings({ cloud: { ...S.settings.cloud, [id]: { model, region } } }).then(() => true)))) return;
        toast(key ? "Ключ збережено в захищеному сховищі системи" : "Збережено", "ok");
        drawCloud();
      });
      row.querySelector("[data-test]")!.addEventListener("click", async (ev) => {
        const b = ev.currentTarget as HTMLButtonElement;
        b.disabled = true;
        b.innerHTML = `<span class="spin"></span>`;
        const r = await guard(api.testCloud(id));
        b.disabled = false;
        b.textContent = "Перевірити";
        if (r) toast(`${id}: ${r}`, "ok");
      });
      row.querySelector("[data-forget]")?.addEventListener("click", async () => {
        if (!await ask(`Видалити збережений ключ ${id} з системного сховища?`, { title: "Забути ключ", okLabel: "Видалити", cancelLabel: "Скасувати", kind: "warning" })) return;
        if (!(await guard(api.setCloudKey(id, "").then(() => true)))) return;
        if (S.settings.stt_engine === id) await guard(saveSettings({ stt_engine: "local" }));
        await syncState();
        drawCloud();
      });
    });
  }

  ($("eng-select") as HTMLSelectElement).addEventListener("change", async (e) => {
    const sel = e.target as HTMLSelectElement;
    const engine = sel.value;
    if (engine !== "local" && !await ask(`Сервіс ${sel.selectedOptions[0].textContent} отримуватиме аудіо для перевірки дублів. Без активної локальної моделі проміжні фрагменти також надсилатимуться для підсвітки. Провайдер може стягувати плату за кожен запит.`, { title: "Увімкнути хмарне розпізнавання?", okLabel: "Увімкнути", cancelLabel: "Скасувати" })) {
      sel.value = S.settings.stt_engine;
      return;
    }
    await guard(saveSettings({ stt_engine: engine }));
    await syncState();
    drawCloud();
  });

  document.querySelectorAll<HTMLElement>("#view-models .seg-btn").forEach((b) =>
    b.addEventListener("click", () => {
      document.querySelectorAll("#view-models .seg-btn").forEach(x => {
        x.classList.toggle("is-active", x === b);
        x.setAttribute("aria-pressed", String(x === b));
      });
      $("models-local").hidden = b.dataset.seg !== "local";
      $("models-cloud").hidden = b.dataset.seg !== "cloud";
    }),
  );

  function show() {
    active = true;
    loading = !!S.state?.loading_model;
    void drawModels();
    if (report) drawAccel();
    else void loadAccel();
    enableControls();
    drawCloud();
  }

  function leave() {
    active = false;
    ++providersRequest;
    $("models-cloud").replaceChildren();
  }
  on("window-hidden", () => {
    for (const field of document.querySelectorAll<HTMLInputElement>("[data-k]")) field.value = "";
  });
  return { show, leave };
}
