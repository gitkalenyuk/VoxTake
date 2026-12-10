// Styles: cards with a small "signature", a slider editor in a drawer, a style from audio.
import { open, save } from "@tauri-apps/plugin-dialog";
import { api, LANGS, type Style } from "../api";
import { $, esc, guard, icon, toast } from "../ui";
import * as player from "../player";
import { S, refresh, syncStyle } from "../store";

type Slider = { path: string; label: string; min: number; max: number; step: number; unit: string; group: string };

const SLIDERS: Slider[] = [
  { group: "Темп", path: "tempo.syllables_per_sec", label: "Швидкість", min: 2.5, max: 10, step: 0.05, unit: "скл/с" },
  { group: "Темп", path: "tempo.tolerance_pct", label: "Допуск", min: 5, max: 50, step: 1, unit: "%" },
  { group: "Паузи", path: "pauses.between_phrases_max_sec", label: "Між фразами, не довше", min: 0.05, max: 1.5, step: 0.01, unit: "с" },
  { group: "Паузи", path: "pauses.inside_phrase_max_sec", label: "Усередині фрази, не довше", min: 0.05, max: 1, step: 0.01, unit: "с" },
  { group: "Інтонація", path: "pitch.range_semitones", label: "Розмах", min: 2, max: 20, step: 0.1, unit: "пт" },
  { group: "Інтонація", path: "pitch.min_range_semitones", label: "Менше цього вже монотонно", min: 1, max: 12, step: 0.1, unit: "пт" },
  { group: "Інтонація", path: "pitch.phrase_end_fall_semitones", label: "Спад у кінці фрази", min: -15, max: 0, step: 0.1, unit: "пт" },
  { group: "Інтонація", path: "pitch.max_end_rise_semitones", label: "Допустимий підйом у кінці", min: 0, max: 12, step: 0.1, unit: "пт" },
  { group: "Звук фіналу", path: "loudness.dynamic_range_db", label: "Динаміка (менше = щільніше)", min: 3, max: 20, step: 0.1, unit: "дБ" },
  { group: "Звук фіналу", path: "loudness.target_lufs", label: "Гучність", min: -24, max: -9, step: 0.5, unit: "LUFS" },
  { group: "Фрази", path: "phrasing.phrase_len_sec_min", label: "Найкоротша", min: 0.8, max: 5, step: 0.1, unit: "с" },
  { group: "Фрази", path: "phrasing.phrase_len_sec_max", label: "Найдовша", min: 3, max: 16, step: 0.1, unit: "с" },
];

const get = (o: any, p: string) => p.split(".").reduce((a, k) => a[k], o) as number;
const set = (o: any, p: string, v: number) => {
  const ks = p.split(".");
  ks.slice(0, -1).reduce((a, k) => a[k], o)[ks[ks.length - 1]] = v;
};

export function initStyles(onChange: () => void) {
  let editing: Style | null = null;
  let query = "";
  const langSel = $("imp-lang") as HTMLSelectElement;
  langSel.innerHTML = LANGS.map(([v, l]) => `<option value="${v}">${l}</option>`).join("");

  function card(s: Style) {
    const tempo = Math.min(100, ((s.tempo.syllables_per_sec - 2.5) / 7) * 100);
    const pitch = Math.min(100, (s.pitch.range_semitones / 18) * 100);
    const pause = Math.min(100, (s.pauses.between_phrases_max_sec / 1.4) * 100);
    return `<button class="card link ${editing?.id === s.id ? "is-sel" : ""}" data-id="${esc(s.id)}">
      <h3>${esc(s.name)}</h3>
      <div class="sub">${s.has_reference ? "є аудіо-зразки · " : ""}${esc(s.source || (s.builtin ? "вбудований" : "свій"))}</div>
      <div class="sig">
        <div class="sig-row"><span>Темп</span><div class="sig-bar"><i style="width:${tempo.toFixed(0)}%"></i></div><b>${s.tempo.syllables_per_sec.toFixed(1)}</b></div>
        <div class="sig-row"><span>Інтонація</span><div class="sig-bar pitch"><i style="width:${pitch.toFixed(0)}%"></i></div><b>${s.pitch.range_semitones.toFixed(0)} пт</b></div>
        <div class="sig-row"><span>Паузи</span><div class="sig-bar"><i style="width:${pause.toFixed(0)}%"></i></div><b>${s.pauses.between_phrases_max_sec.toFixed(2)} с</b></div>
      </div>
    </button>`;
  }

  function draw() {
    const q = query.trim().toLowerCase();
    const hit = (s: Style) => !q || s.name.toLowerCase().includes(q);
    const user = S.styles.filter((s) => !s.builtin && hit(s));
    $("styles-user-title").hidden = !user.length;
    $("style-cards-user").innerHTML = user.map(card).join("");
    const built = S.styles.filter((s) => s.builtin && hit(s));
    $("style-cards").innerHTML = built.length ? built.map(card).join("") : `<p class="empty">Нічого не знайдено.</p>`;
    document.querySelectorAll<HTMLElement>("#view-styles .card[data-id]").forEach((c) => c.addEventListener("click", () => edit(S.styles.find((s) => s.id === c.dataset.id)!)));
    document.querySelector(".styles-layout")!.classList.toggle("has-drawer", !!editing);
  }

  function close() {
    editing = null;
    $("style-editor").hidden = true;
    draw();
  }

  function edit(s: Style) {
    editing = structuredClone(s);
    const ratio = s.tempo.words_per_min > 0 ? s.tempo.words_per_min / s.tempo.syllables_per_sec : 60 / 2.3;
    const box = $("style-editor");
    box.hidden = false;
    let group = "";
    box.innerHTML = `
      <div class="drawer-h"><input type="text" id="ed-name" value="${esc(editing.name)}" aria-label="Назва стилю" /><button class="btn btn-ghost btn-icon" id="ed-close" aria-label="Закрити">${icon("x")}</button></div>
      <div class="sub">${s.builtin ? "Вбудований: зміни збережуться як твоя копія" : "Твій стиль"} · <span id="ed-wpm"></span></div>
      <div class="ref-box">${icon("ear")}<span>${s.has_reference ? "Аудіо-зразки прив'язані: на сцені працює кнопка «Референс»." : "Прив'яжи аудіо в цьому стилі, щоб слухати зразки фраз на сцені."}</span>
        ${s.has_reference ? `<button class="btn btn-sm" id="ed-ref-play">${icon("play")}Зразок</button>` : ""}
        <button class="btn btn-sm" id="ed-ref">${icon("upload")}${s.has_reference ? "Замінити" : "Аудіо"}</button></div>
      ${SLIDERS.map((sl, i) => {
        const h = sl.group !== group ? `<h4>${sl.group}</h4>` : "";
        group = sl.group;
        return `${h}<div class="sl"><label for="sl-${i}">${sl.label}</label><output id="out-${i}"></output><input type="range" id="sl-${i}" min="${sl.min}" max="${sl.max}" step="${sl.step}" value="${get(editing, sl.path)}" /></div>`;
      }).join("")}
      <div class="drawer-foot">
        ${s.builtin ? "" : `<button class="btn btn-ghost btn-icon btn-danger" id="ed-del" title="Видалити стиль" aria-label="Видалити стиль">${icon("trash-2")}</button>`}
        <button class="btn btn-ghost btn-icon" id="ed-export" title="Експорт у JSON" aria-label="Експорт стилю у JSON">${icon("share")}</button>
        <button class="btn" id="ed-reset">Скинути</button>
        <button class="btn btn-solid" id="ed-save">${s.builtin ? "Зберегти як мій" : "Зберегти"}</button>
      </div>`;
    const show = () => {
      SLIDERS.forEach((sl, i) => {
        const v = get(editing, sl.path);
        $(`out-${i}`).textContent = `${sl.step < 1 ? v.toFixed(sl.step < 0.1 ? 2 : 1) : v} ${sl.unit}`;
        ($(`sl-${i}`) as HTMLInputElement).style.setProperty("--fill", `${((v - sl.min) / (sl.max - sl.min)) * 100}%`);
      });
      $("ed-wpm").textContent = `≈ ${Math.round(editing!.tempo.syllables_per_sec * ratio)} слів/хв`;
    };
    SLIDERS.forEach((sl, i) =>
      $(`sl-${i}`).addEventListener("input", (e) => {
        set(editing, sl.path, Number((e.target as HTMLInputElement).value));
        show();
      }),
    );
    show();
    $("ed-close").addEventListener("click", close);
    $("ed-reset").addEventListener("click", () => edit(s));
    $("ed-ref-play")?.addEventListener("click", () => player.sampleRef(s, 4));
    $("ed-ref").addEventListener("click", async () => {
      const path = await pickAudio();
      if (!path) return;
      const b = $("ed-ref") as HTMLButtonElement;
      b.disabled = true;
      const n = await guard(api.attachReference(s.id, path, s.language || "auto"));
      b.disabled = false;
      if (n == null) return;
      toast(`Аудіо прив'язано: ${n} фраз-зразків`, "ok");
      await reload();
      const again = S.styles.find((x) => x.id === s.id);
      if (again) edit(again);
    });
    $("ed-save").addEventListener("click", async () => {
      const out = structuredClone(editing!);
      out.name = ($("ed-name") as HTMLInputElement).value.trim() || out.name;
      out.tempo.words_per_min = Math.round(out.tempo.syllables_per_sec * ratio);
      const half = out.pitch.range_semitones / 24;
      out.pitch.f0_p10_hz = Math.round(out.pitch.f0_median_hz * 2 ** -half);
      out.pitch.f0_p90_hz = Math.round(out.pitch.f0_median_hz * 2 ** half);
      if (s.builtin) {
        out.id = `${s.id}-my-${Date.now().toString(36).slice(-4)}`;
        if (out.name === s.name) out.name = `${s.name} (мій)`;
        out.source = `копія «${s.name}»`;
        out.builtin = false;
        out.has_reference = false;
      }
      if (!(await guard(api.saveStyle(out)))) return;
      await reload();
      const saved = S.styles.find((x) => x.id === out.id);
      if (saved) edit(saved);
      toast("Стиль збережено", "ok");
    });
    $("ed-export").addEventListener("click", async () => {
      const dest = await save({ defaultPath: `${s.id}.json`, filters: [{ name: "JSON стиль", extensions: ["json"] }] });
      if (typeof dest === "string" && (await guard(api.exportStyleFile(s.id, dest).then(() => true)))) toast("Стиль експортовано у JSON", "ok");
    });
    $("ed-del")?.addEventListener("click", async () => {
      if (S.project?.style_id === s.id) return toast("Цей стиль використовує відкритий проєкт");
      await guard(api.deleteStyle(s.id));
      editing = null;
      box.hidden = true;
      await reload();
      toast("Стиль видалено", "ok");
    });
    draw();
  }

  async function pickAudio(): Promise<string | null> {
    const path = await open({ multiple: false, filters: [{ name: "Аудіо", extensions: ["mp3", "wav", "flac", "ogg", "m4a", "aac"] }] });
    return typeof path === "string" ? path : null;
  }

  $("style-search").addEventListener("input", (e) => {
    query = (e.target as HTMLInputElement).value;
    draw();
  });

  $("b-style-import-json").addEventListener("click", async () => {
    const path = await open({ multiple: false, filters: [{ name: "JSON стиль", extensions: ["json"] }] });
    if (typeof path !== "string") return;
    const st = await guard(api.importStyleFile(path));
    if (!st) return;
    await reload();
    edit(S.styles.find((x) => x.id === st.id) ?? st);
    toast(`Стиль «${st.name}» імпортовано`, "ok");
  });

  $("b-import").addEventListener("click", async () => {
    const path = await pickAudio();
    if (!path) return;
    const b = $("b-import") as HTMLButtonElement;
    const html = b.innerHTML;
    b.disabled = true;
    b.innerHTML = `<span class="spin"></span>Аналізую аудіо…`;
    const st = await guard(api.extractStyle(path, ($("imp-name") as HTMLInputElement).value, langSel.value));
    b.disabled = false;
    b.innerHTML = html;
    if (!st) return;
    ($("imp-name") as HTMLInputElement).value = "";
    await reload();
    edit(S.styles.find((x) => x.id === st.id) ?? st);
    toast(`Стиль «${st.name}» готовий: ${st.tempo.syllables_per_sec} скл/с, інтонація ${st.pitch.range_semitones} пт`, "ok", 5000);
  });

  async function reload() {
    S.styles = (await guard(api.styles())) ?? S.styles;
    syncStyle();
    refresh("styles");
    onChange();
    draw();
  }

  return { show: draw, reload };
}
