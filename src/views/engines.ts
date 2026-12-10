// Recognition: hardware and GPU set-up, the engine that judges takes, local models, cloud providers.
import { openUrl } from "@tauri-apps/plugin-opener";
import { api, on, type HardwareReport, type ModelInfo, type ProviderInfo } from "../api";
import { $, esc, guard, icon, toast } from "../ui";
import { S, refresh, saveSettings } from "../store";

export function initEngines() {
  let report: HardwareReport | null = null;
  let busy = false;
  let progress = { stage: "", done: 0, total: 0 };
  const installing = new Map<string, { done: number; total: number }>();
  const STAGES: Record<string, string> = {
    download: "Качаю бібліотеки CUDA з сервера NVIDIA",
    verify: "Перевіряю контрольну суму",
    unpack: "Розпаковую",
    done: "Запускаю модель на відеокарті",
  };

  async function syncState() {
    S.state = await api.state();
    S.settings = await api.settings();
    refresh("state");
  }

  // ---------- acceleration ----------
  async function loadAccel() {
    if (!report) $("accel").innerHTML = `<div><p><span class="spin"></span> Визначаю процесор і відеокарту…</p></div>`;
    const r = await guard(api.hardware());
    if (r) report = r;
    drawAccel();
    drawModels();
  }

  function drawAccel() {
    if (!report) return;
    const { hardware: hw, plan, device } = report;
    const onGpu = !!device && device !== "CPU";
    const gpus = hw.gpus.length
      ? hw.gpus.map((g) => `${esc(g.name)}${g.vram_mb ? ` · ${Math.round(g.vram_mb / 1024)} ГБ` : ""}${g.driver ? ` · драйвер ${esc(g.driver)}` : ""}`).join("<br>")
      : "не знайдено";
    const pct = progress.total ? (progress.done / progress.total) * 100 : 0;
    const canInstall = plan.installable && !(plan.installed && onGpu);
    const act = busy
      ? `<div class="stage">${STAGES[progress.stage] ?? "Готую"}${progress.total && progress.stage === "download" ? ` · ${(progress.done / 1048576).toFixed(0)} з ${(progress.total / 1048576).toFixed(0)} МБ` : ""}</div><div class="bar"><i style="width:${pct.toFixed(1)}%"></i></div>`
      : `<div class="acts">
          ${canInstall ? `<button class="btn btn-solid" id="gpu-install">${icon("zap")}${plan.installed ? "Увімкнути відеокарту" : `Налаштувати відеокарту${plan.download_mb ? ` · ${plan.download_mb} МБ` : ""}`}</button>` : ""}
          ${plan.action_url ? `<button class="btn btn-solid" id="gpu-url">${icon("external-link")}Оновити драйвер</button>` : ""}
          ${onGpu && plan.backend !== "metal" ? `<button class="btn" id="gpu-off">Вимкнути відеокарту</button>` : ""}
          <button class="btn btn-ghost" id="gpu-recheck">${icon("refresh-cw")}Перевірити ще раз</button>
        </div>`;
    $("accel").innerHTML = `
      <div>
        <div class="now"><span class="led ${onGpu ? "on" : ""}"></span>Зараз рахує ${onGpu ? esc(device) : "процесор"}</div>
        <h3>${esc(plan.title)}</h3>
        <p>${esc(plan.detail)} Для цього заліза підійде модель <b>${esc(plan.recommended_model)}</b>.</p>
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
    document.getElementById("gpu-off")?.addEventListener("click", async () => {
      await guard(api.removeGpu());
      await syncState();
      loadAccel();
    });
    document.getElementById("gpu-url")?.addEventListener("click", () => plan.action_url && openUrl(plan.action_url));
    document.getElementById("gpu-recheck")?.addEventListener("click", loadAccel);
  }

  on<{ stage: string; done: number; total: number }>("gpu-progress", (p) => {
    progress = p;
    if (busy) drawAccel();
  });

  // ---------- local models ----------
  on<{ id: string; done: number; total: number }>("model-progress", (p) => {
    installing.set(p.id, { done: p.done, total: p.total });
    const row = document.querySelector<HTMLElement>(`[data-prog="${p.id}"]`);
    if (row) {
      row.querySelector<HTMLElement>("i")!.style.width = `${p.total ? (p.done / p.total) * 100 : 0}%`;
      row.querySelector("span")!.textContent = `${(p.done / 1048576).toFixed(0)} з ${(p.total / 1048576).toFixed(0)} МБ`;
    }
  });

  async function drawModels() {
    const list: ModelInfo[] = (await guard(api.models())) ?? [];
    const rec = report?.plan.recommended_model;
    $("models-local").innerHTML = list
      .map((m) => {
        const inUse = m.installed && S.settings.stt_model === m.id && S.state?.model_ready;
        const st = installing.get(m.id);
        const acts = st
          ? `<div class="prog" data-prog="${m.id}"><div class="bar"><i style="width:${st.total ? (st.done / st.total) * 100 : 0}%"></i></div><span>качаю…</span></div>`
          : m.installed
            ? `${inUse ? '<span class="tag good">працює</span>' : `<button class="btn btn-sm" data-use="${m.id}">Обрати</button>`}<button class="btn btn-ghost btn-icon btn-danger" data-del="${m.id}" title="Видалити з диска" aria-label="Видалити ${esc(m.name)}">${icon("trash-2")}</button>`
            : `<button class="btn btn-sm" data-inst="${m.id}">${icon("download")}Встановити</button>`;
        return `<div class="row ${inUse ? "in-use" : ""}"><div><div class="name">${esc(m.name)}${m.id === rec ? '<span class="tag accent">радимо для цього ПК</span>' : ""}</div><div class="note">${esc(m.note)}</div></div><div class="size">${m.size_mb} МБ</div><div class="acts">${acts}</div></div>`;
      })
      .join("");
    const box = $("models-local");
    box.querySelectorAll<HTMLElement>("[data-inst]").forEach((b) =>
      b.addEventListener("click", async () => {
        const id = b.dataset.inst!;
        installing.set(id, { done: 0, total: 0 });
        drawModels();
        const ok = await guard(api.installModel(id).then(() => true));
        installing.delete(id);
        if (ok) {
          // the first model becomes the working one right away
          if (!S.state?.model_ready && (await guard(api.useModel(id).then(() => true)))) toast("Модель встановлена й працює", "ok");
          else toast("Модель встановлена", "ok");
          await syncState();
        }
        drawModels();
        loadAccel();
      }),
    );
    box.querySelectorAll<HTMLElement>("[data-use]").forEach((b) =>
      b.addEventListener("click", async () => {
        b.innerHTML = `<span class="spin"></span>`;
        await guard(api.useModel(b.dataset.use!));
        await syncState();
        loadAccel();
      }),
    );
    box.querySelectorAll<HTMLElement>("[data-del]").forEach((b) =>
      b.addEventListener("click", async () => {
        if (S.settings.stt_model === b.dataset.del && S.state?.model_ready) return toast("Ця модель зараз працює. Спершу обери іншу.");
        await guard(api.deleteModel(b.dataset.del!));
        drawModels();
      }),
    );
  }

  // ---------- engine choice and cloud ----------
  async function drawCloud() {
    const providers: ProviderInfo[] = (await guard(api.providers())) ?? [];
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
            <input type="password" data-k placeholder="${p.has_key ? "новий ключ замінить збережений" : "API-ключ"}" aria-label="Ключ ${esc(p.name)}" autocomplete="off" />
            ${p.needs_region ? `<input type="text" data-r value="${esc(cfg.region)}" placeholder="регіон" aria-label="Регіон" />` : ""}
            <select data-m aria-label="Модель">${p.models.map((m) => `<option ${m === cfg.model ? "selected" : ""}>${m}</option>`).join("")}</select>
          </div>
          <div class="acts" style="min-width:0">
            <button class="btn btn-sm" data-save>Зберегти</button>
            <button class="btn btn-sm btn-ghost" data-test ${p.has_key ? "" : "disabled"}>Перевірити</button>
            ${p.has_key ? `<button class="btn btn-ghost btn-icon btn-danger" data-forget title="Забути ключ" aria-label="Забути ключ">${icon("trash-2")}</button>` : ""}
          </div>
        </div>`;
      })
      .join("");
    document.querySelectorAll<HTMLElement>(".row.provider").forEach((row) => {
      const id = row.dataset.p!;
      row.querySelector("[data-save]")!.addEventListener("click", async () => {
        const key = (row.querySelector("[data-k]") as HTMLInputElement).value.trim();
        const model = (row.querySelector("[data-m]") as HTMLSelectElement).value;
        const region = (row.querySelector("[data-r]") as HTMLInputElement | null)?.value.trim() ?? "";
        if (key && !(await guard(api.setCloudKey(id, key).then(() => true)))) return;
        await guard(saveSettings({ cloud: { ...S.settings.cloud, [id]: { model, region } } }));
        toast(key ? "Ключ збережено в захищеному сховищі системи" : "Збережено", "ok");
        drawCloud();
      });
      row.querySelector("[data-test]")!.addEventListener("click", async (ev) => {
        const b = ev.currentTarget as HTMLButtonElement;
        b.innerHTML = `<span class="spin"></span>`;
        const r = await guard(api.testCloud(id));
        b.textContent = "Перевірити";
        if (r) toast(`${id}: ${r}`, "ok");
      });
      row.querySelector("[data-forget]")?.addEventListener("click", async () => {
        await guard(api.setCloudKey(id, ""));
        if (S.settings.stt_engine === id) await guard(saveSettings({ stt_engine: "local" }));
        await syncState();
        drawCloud();
      });
    });
  }

  ($("eng-select") as HTMLSelectElement).addEventListener("change", async (e) => {
    await guard(saveSettings({ stt_engine: (e.target as HTMLSelectElement).value }));
    await syncState();
    drawCloud();
  });

  document.querySelectorAll<HTMLElement>("#view-models .seg-btn").forEach((b) =>
    b.addEventListener("click", () => {
      document.querySelectorAll("#view-models .seg-btn").forEach((x) => x.classList.toggle("is-active", x === b));
      $("models-local").hidden = b.dataset.seg !== "local";
      $("models-cloud").hidden = b.dataset.seg !== "cloud";
    }),
  );

  function show() {
    loadAccel();
    drawCloud();
  }

  return { show };
}
