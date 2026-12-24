// Settings: every change is saved at once.
import { open } from "../dialogs";
import { api, LANGS, loudnessTargets, on, type Hotkeys, type Meter, type Settings } from "../api";
import { $, comboFromEvent, esc, guard, icon, kbd, toast } from "../ui";
import * as player from "../player";
import { S, listen, saveSettings } from "../store";

const HK: [keyof Hotkeys, string][] = [
  ["start_stop", "Старт / стоп запису"],
  ["pause", "Пауза"],
  ["rollback", "Відкат на початок фрази"],
  ["next", "Наступна фраза"],
  ["prev", "Попередня фраза"],
  ["good", "Цей дубль хороший"],
];

const sw = (id: string, label: string, hint: string, on: boolean) =>
  `<label class="switch"><span><b style="font-weight:500">${label}</b>${hint ? `<small>${hint}</small>` : ""}</span><input type="checkbox" id="${id}" ${on ? "checked" : ""} /></label>`;

export function initSettings() {
  let timer = 0;
  let generation = 0;
  let active = false;
  let prompterChanged = false;
  let hotkeyQueue = Promise.resolve();
  function suspend(on: boolean) {
    hotkeyQueue = hotkeyQueue.then(() => api.suspendHotkeys(on)).catch(e => { toast(String(e)); });
    return hotkeyQueue;
  }
  let capturing: HTMLElement | null = null;
  let roomTimer: number | null = null;
  let roomRequest = 0;
  let roomSamples: number[] = [];
  let roomPeak = -90;
  const keepPreview = () => !!S.project && (document.querySelector<HTMLInputElement>("#s-preview-mic")?.checked ?? S.settings.preview_mic);
  function cancelRoom() {
    ++roomRequest;
    if (roomTimer != null) clearTimeout(roomTimer);
    roomTimer = null;
    const b = document.querySelector<HTMLButtonElement>("#s-room-check");
    if (b?.disabled) {
      b.disabled = false;
      b.innerHTML = `${icon("activity")}Перевірити кімнату (3 с)`;
      if (!keepPreview()) void guard(api.micOff());
    }
  }
  on("window-hidden", () => {
    if (!active) return;
    cancelRoom();
    capturing?.blur();
  });
  listen("state", () => {
    if (S.state?.device || !document.getElementById("mic-level")) return;
    $("mic-level").style.width = "0";
    $("mic-db-live").textContent = "— дБ";
  });

  on<Meter>("meter", (m) => {
    const bar = document.getElementById("mic-level");
    if (bar) bar.style.width = `${Math.max(0, Math.min(100, ((m.db + 60) / 60) * 100))}%`;
    const dbEl = document.getElementById("mic-db-live");
    if (dbEl) dbEl.textContent = m.db > -90 ? `${m.db.toFixed(0)} дБ` : "— дБ";
    if (roomTimer != null && isFinite(m.db)) {
      roomSamples.push(m.db);
      roomPeak = Math.max(roomPeak, m.peak_db);
    }
  });

  on<Settings>("settings-changed", settings => {
    if (!active || prompterChanged || !document.getElementById("p-font")) return;
    for (const [id, fraction] of [["p-font", settings.prompter.font_scale], ["p-opacity", settings.prompter.opacity]] as const) {
      const field = $<HTMLInputElement>(id);
      field.value = String(Math.round(fraction * 100));
      $(id + "-o").textContent = field.value + "%";
      field.style.setProperty("--fill", ((Number(field.value) - Number(field.min)) / (Number(field.max) - Number(field.min))) * 100 + "%");
    }
    $<HTMLInputElement>("p-mirror").checked = settings.prompter.mirror;
  });

  const val = (id: string) => ($(id) as HTMLInputElement).value;
  const chk = (id: string) => ($(id) as HTMLInputElement).checked;
  const num = (id: string, fallback: number) => {
    const v = Number(val(id));
    return isFinite(v) && val(id) !== "" ? v : fallback;
  };

  function collect(): Partial<Settings> {
    const s = S.settings;
    return {
      input_device: val("s-device") || null,
      preview_mic: chk("s-preview-mic"),
      language: val("s-lang"),
      keep_raw: chk("s-raw"),
      karaoke_view: val("s-view") as Settings["karaoke_view"],
      tick_sound: chk("s-tick"),
      trash_days: Math.min(3650, Math.max(0, Math.round(num("s-trash", s.trash_days)))),
      rules: {
        ...s.rules,
        words: chk("r-words"), tempo: chk("r-tempo"), intonation: chk("r-inton"), fluency: chk("r-flu"),
        min_word_accuracy: Math.min(100, Math.max(50, num("r-acc", 85))) / 100,
        tempo_tolerance_pct: val("r-tol") ? Math.min(60, Math.max(3, Number(val("r-tol")))) : null,
        max_inside_pause_sec: Math.max(0.2, num("r-pause", 0.7)),
        min_score: Math.round(Math.min(100, Math.max(0, num("r-score", 60)))),
        extra_fillers: val("r-fillers").split(",").map((x) => x.trim()).filter(Boolean),
      },
      monitor: {
        ...s.monitor,
        mode: (document.querySelector<HTMLElement>("#m-mode .is-active")?.dataset.v ?? "off") as Settings["monitor"]["mode"],
        voice_volume: Number(val("m-voice")) / 100,
        music_volume: Number(val("m-music")) / 100,
      },
      export: {
        cut_pauses: chk("x-pauses"), debreath: chk("x-breath"), denoise: chk("x-noise"),
        eq: chk("x-eq"), compress: chk("x-comp"), normalize: chk("x-norm"),
        highpass: chk("x-hp"), write_srt: chk("x-srt"),
        target_lufs_override: val("x-lufs") ? Number(val("x-lufs")) : null,
      },
      ...(prompterChanged ? { prompter: {
        font_scale: Number(val("p-font")) / 100,
        opacity: Number(val("p-opacity")) / 100,
        mirror: chk("p-mirror"),
      } } : {}),
      assistant: {
        ...s.assistant,
        enabled: chk("a-enabled"),
        voice: chk("a-voice"),
      },
      countdown_sec: Number(val("s-countdown")) || 0,
      tts: { engine: val("t-engine") as Settings["tts"]["engine"], system_voice: val("t-sys"), openai_voice: val("t-openai"), elevenlabs_voice: val("t-eleven").trim() },
    };
  }

  function save(now = false) {
    clearTimeout(timer);
    timer = window.setTimeout(() => {
      timer = 0;
      const patch = collect();
      prompterChanged = false;
      void guard(saveSettings(patch));
    }, now ? 0 : 350);
  }

  async function show() {
    cancelRoom();
    const current = ++generation;
    active = true;
    const devices = (await guard(api.devices())) ?? [];
    if (!active || generation !== current) return;
    const s = S.settings;
    prompterChanged = false;
    const hasCurDevice = !s.input_device || devices.includes(s.input_device);
    const voices = player.systemVoices();
    const opt = (v: string, l: string, cur: string) => `<option value="${esc(v)}" ${v === cur ? "selected" : ""}>${esc(l)}</option>`;
    const h = s.hotkeys;
    const lufsCur = s.export.target_lufs_override != null ? String(s.export.target_lufs_override) : "";
    $("settings").innerHTML = `
      <div class="settings-col">
        <section class="group">
          <h3>${icon("mic")}Запис</h3>
          <label class="field"><span>Мікрофон</span><select id="s-device">${opt("", "Системний за замовчуванням", s.input_device ?? "")}${!hasCurDevice && s.input_device ? opt(s.input_device, `${s.input_device} (не підключено)`, s.input_device) : ""}${devices.map((d) => opt(d, d, s.input_device ?? "")).join("")}</select></label>
          <div class="mic-meter" title="Рівень мікрофона"><i id="mic-level"></i></div>
          <div class="room-row">
            <button class="btn btn-sm" id="s-room-check">${icon("activity")}Перевірити кімнату (3 с)</button>
            <span class="room-db" id="mic-db-live">— дБ</span>
          </div>
          <div class="room-check" id="s-room-res" hidden></div>
          ${sw("s-preview-mic", "Показувати рівень до запису", "Вмикає мікрофон під час відкриття проєкту. Інакше він потрібен лише для запису й перевірки звуку.", s.preview_mic)}
          <div class="row2">
            <label class="field"><span>Мова за замовчуванням</span><select id="s-lang">${LANGS.map(([v, l]) => opt(v, l, s.language)).join("")}</select></label>
            <label class="field"><span>Відлік перед стартом</span><select id="s-countdown">${opt("0", "Вимкнено", String(s.countdown_sec))}${opt("2", "2 секунди", String(s.countdown_sec))}${opt("3", "3 секунди", String(s.countdown_sec))}${opt("5", "5 секунд", String(s.countdown_sec))}</select></label>
          </div>
          ${sw("s-raw", "Зберігати запис усього сеансу", "Резервна копія у папці raw. Строк зберігання можна змінити нижче.", s.keep_raw)}
        </section>

        <section class="group">
          <h3>${icon("circle-alert")}Коли фразу треба перечитати</h3>
          ${sw("r-words", "Неправильне або пропущене слово", "", s.rules.words)}
          ${sw("r-tempo", "Темп поза межами стилю", "", s.rules.tempo)}
          ${sw("r-inton", "Не та інтонація", "Монотонно або кінець речення йде вгору", s.rules.intonation)}
          ${sw("r-flu", "Запинка, «еее», довга пауза", "", s.rules.fluency)}
          <div class="row2" style="margin-top:8px">
            <label class="field"><span>Точність слів, не менше %</span><input type="number" id="r-acc" min="50" max="100" value="${Math.round(s.rules.min_word_accuracy * 100)}" /></label>
            <label class="field"><span>Оцінка, не менше</span><input type="number" id="r-score" min="0" max="100" value="${s.rules.min_score}" /></label>
          </div>
          <div class="row2">
            <label class="field"><span>Допуск темпу, % (порожньо: зі стилю)</span><input type="number" id="r-tol" min="3" max="60" value="${s.rules.tempo_tolerance_pct ?? ""}" /></label>
            <label class="field"><span>Довга пауза у фразі, с</span><input type="number" id="r-pause" step="0.1" min="0.2" max="3" value="${s.rules.max_inside_pause_sec}" /></label>
          </div>
          <label class="field"><span>Свої слова-паразити, через кому</span><input type="text" id="r-fillers" placeholder="типу, короче" value="${esc(s.rules.extra_fillers.join(", "))}" /></label>
        </section>

        <section class="group">
          <h3>${icon("headphones")}Навушники</h3>
          <p class="hint">Тільки в навушниках: з колонок звук потрапить назад у мікрофон. Діє з наступного запису.</p>
          <div class="field"><span>Чути себе під час запису</span>
            <div class="seg" id="m-mode" role="group">
              <button data-v="off" class="${s.monitor.mode === "off" ? "is-active" : ""}">Ні</button>
              <button data-v="dry" class="${s.monitor.mode === "dry" ? "is-active" : ""}">Як є</button>
              <button data-v="style" class="${s.monitor.mode === "style" ? "is-active" : ""}">З компресією стилю</button>
            </div>
          </div>
          <div class="field"><span id="m-voice-label">Гучність голосу</span><div class="vol"><input type="range" id="m-voice" aria-labelledby="m-voice-label" min="0" max="200" value="${Math.round(s.monitor.voice_volume * 100)}" /><output id="m-voice-o"></output></div></div>
          <div class="field"><span>Фонова музика під час запису (у файл не потрапляє)</span>
            <div class="file-row" style="margin:0"><div class="path ${s.monitor.music ? "" : "none"}" id="m-file">${s.monitor.music ? esc(s.monitor.music.split(/[\\/]/).pop()!) : "не обрано"}</div><button class="btn" id="m-pick">${icon("music")}Обрати</button><button class="btn btn-ghost btn-icon" id="m-clear" aria-label="Прибрати музику" ${s.monitor.music ? "" : "disabled"}>${icon("x")}</button></div>
          </div>
          <div class="field"><span id="m-music-label">Гучність музики</span><div class="vol"><input type="range" id="m-music" aria-labelledby="m-music-label" min="0" max="100" value="${Math.round(s.monitor.music_volume * 100)}" /><output id="m-music-o"></output></div></div>
        </section>
      </div>

      <div class="settings-col">
        <section class="group">
          <h3>${icon("keyboard")}Гарячі клавіші</h3>
          <p class="hint">Працюють у будь-якій програмі, навіть коли VoxTake згорнуто. Клацни поле й натисни нову комбінацію, Esc скасовує.</p>
          ${HK.map(([k, label]) => `<div class="hk"><span id="hk-label-${k}">${label}</span><div class="hk-input" tabindex="0" role="button" id="hk-bind-${k}" data-hk="${k}" aria-labelledby="hk-label-${k} hk-bind-${k}" title="Змінити клавіші">${kbd(h[k]) || '<span style="color:var(--faint)">не задано</span>'}</div></div>`).join("")}
          <div style="height:10px"></div>
        </section>

        <section class="group">
          <h3>${icon("captions")}Суфлер</h3>
          <label class="field"><span>Вигляд тексту</span><select id="s-view">${opt("teleprompter", "Телесуфлер: поточна фраза і сусідні", s.karaoke_view)}${opt("line", "Один рядок, що їде за голосом", s.karaoke_view)}${opt("full", "Весь текст", s.karaoke_view)}</select></label>
          <div class="field"><span id="p-font-label">Розмір шрифту суфлера</span><div class="vol"><input type="range" id="p-font" aria-labelledby="p-font-label" min="60" max="180" step="5" value="${Math.round(s.prompter.font_scale * 100)}" /><output id="p-font-o"></output></div></div>
          <div class="field"><span id="p-opacity-label">Непрозорість фону вікна</span><div class="vol"><input type="range" id="p-opacity" aria-labelledby="p-opacity-label" min="35" max="100" step="5" value="${Math.round(s.prompter.opacity * 100)}" /><output id="p-opacity-o"></output></div></div>
          ${sw("p-mirror", "Дзеркальний режим", "Для зйомки через напівпрозоре скло телесуфлера", s.prompter.mirror)}
          ${sw("s-tick", "Тихий «тік» при відкаті", "Чути в навушниках, у запис не потрапляє", s.tick_sound)}
        </section>

        <section class="group">
          <h3>${icon("wand-sparkles")}Обробка фінального файлу</h3>
          ${sw("x-pauses", "Підрізати паузи під стиль", "", s.export.cut_pauses)}
          ${sw("x-breath", "Прибирати вдихи", "", s.export.debreath)}
          ${sw("x-hp", "Фільтр низьких частот (80 Гц)", "Прибирає гул кімнати й удари повітря", s.export.highpass)}
          ${sw("x-noise", "Шумодав", "М'який, до 12 дБ", s.export.denoise)}
          ${sw("x-eq", "Тембр ближче до референсу", "Одна полиця на верхах, до 5 дБ", s.export.eq)}
          ${sw("x-comp", "Компресія під стиль", "", s.export.compress)}
          ${sw("x-norm", "Гучність за LUFS", "", s.export.normalize)}
          <label class="field" id="x-lufs-f"><span>Цільова гучність (LUFS)</span><select id="x-lufs">${opt("", "За стилем", lufsCur)}${loudnessTargets(s.export.target_lufs_override).map(n => opt(String(n), `${n} LUFS`, lufsCur)).join("")}</select></label>
          ${sw("x-srt", "Створювати субтитри final.srt", "Таймкоди кожної фрази поруч із final.wav", s.export.write_srt)}
          <div style="height:8px"></div>
        </section>

        <section class="group">
          <h3>${icon("speech")}Голос для зразків</h3>
          <label class="field"><span>Хто читає зразок фрази</span><select id="t-engine">${opt("system", "Системний голос", s.tts.engine)}${opt("openai", "OpenAI (потрібен ключ у «Розпізнавання» → «Хмара»)", s.tts.engine)}${opt("elevenlabs", "ElevenLabs (потрібен ключ)", s.tts.engine)}</select></label>
          <p class="hint" id="t-cloud-note">Кнопка «Зразок» надсилає текст поточної фрази обраному сервісу синтезу. Запит може бути платним.</p>
          ${voices.length ? "" : `<p class="hint" id="t-none">У цій системі немає голосів синтезу, тому кнопка «Зразок» на сцені схована. Обери хмарний голос або слухай зразки з референсу (кнопка «Референс»).</p>`}
          <label class="field" id="t-sys-f"><span>Системний голос</span><select id="t-sys">${opt("", "Автоматично за мовою тексту", s.tts.system_voice)}${voices.map((v) => opt(v.name, `${v.name} · ${v.lang}`, s.tts.system_voice)).join("")}</select></label>
          <label class="field" id="t-openai-f"><span>Голос OpenAI</span><select id="t-openai">${["alloy", "ash", "ballad", "coral", "echo", "fable", "nova", "onyx", "sage", "shimmer"].map((v) => opt(v, v, s.tts.openai_voice)).join("")}</select></label>
          <label class="field" id="t-eleven-f"><span>ID голосу ElevenLabs</span><input type="text" id="t-eleven" value="${esc(s.tts.elevenlabs_voice)}" /></label>
        </section>

        <section class="group">
          <h3>${icon("folder")}Збереження</h3>
          <div class="field"><span>Папка проєктів</span><div class="file-row" style="margin:0"><div class="path" id="s-dir">${esc(s.projects_dir)}</div><button class="btn" id="s-dir-pick">Змінити</button><button class="btn btn-ghost btn-icon" id="s-dir-open" aria-label="Відкрити папку">${icon("folder-open")}</button></div></div>
          <label class="field"><span>Зберігати кошик і резервні записи, днів</span><input type="number" id="s-trash" min="0" max="3650" value="${s.trash_days}" aria-describedby="trash-hint" /></label>
          <p class="hint" id="trash-hint">Під час запуску старі файли з trash і raw видаляються. Вкажи 0, щоб вимкнути автоочищення.</p>
        </section>

        <section class="group">
          <h3>${icon("bot")}Помічник Воксі</h3>
          ${sw("a-enabled", "Показувати помічника Воксі", "Анімований гід, який підказує налаштування і кроки запуску", s.assistant.enabled)}
          ${sw("a-voice", "Озвучувати підказки голосом", "Використовує системний голос вибраною мовою", s.assistant.voice)}
          <div class="row-actions" style="padding: 6px 0 12px">
            <button class="btn btn-sm" id="a-restart-tour">${icon("sparkles")}Запустити навчання заново</button>
          </div>
        </section>
      </div>`;

    const vols = () => {
      for (const id of ["m-voice", "m-music", "p-font", "p-opacity"]) {
        const el = $(id) as HTMLInputElement;
        $(`${id}-o`).textContent = `${el.value}%`;
        el.style.setProperty("--fill", `${((Number(el.value) - Number(el.min || 0)) / (Number(el.max) - Number(el.min || 0))) * 100}%`);
      }
      $("x-lufs-f").hidden = !chk("x-norm");
    };
    const ttsFields = () => {
      const e = val("t-engine");
      $("t-sys-f").hidden = e !== "system" || !voices.length;
      $("t-cloud-note").hidden = e === "system";
      const none = document.getElementById("t-none");
      if (none) none.hidden = e !== "system";
      $("t-openai-f").hidden = e !== "openai";
      $("t-eleven-f").hidden = e !== "elevenlabs";
    };
    vols();
    ttsFields();

    $("settings").querySelectorAll<HTMLElement>("input, select").forEach((el) =>
      el.addEventListener(el instanceof HTMLInputElement && (el.type === "range" || el.type === "number" || el.type === "text") ? "input" : "change", () => {
        if (el.id.startsWith("p-")) prompterChanged = true;
        vols();
        ttsFields();
        save(el.id === "s-preview-mic" || el.id === "s-device");
      }),
    );
    $("m-mode").querySelectorAll<HTMLElement>("button").forEach((b) =>
      b.addEventListener("click", () => {
        $("m-mode").querySelectorAll("button").forEach((x) => x.classList.toggle("is-active", x === b));
        save(true);
      }),
    );
    $("m-pick").addEventListener("click", async () => {
      const path = await open({ multiple: false, filters: [{ name: "Музика", extensions: ["mp3", "wav", "flac", "ogg", "m4a", "aac"] }] });
      if (typeof path !== "string") return;
      await guard(saveSettings({ ...collect(), monitor: { ...(collect().monitor as Settings["monitor"]), music: path } }));
      if (active && generation === current) void show();
    });
    $("m-clear").addEventListener("click", async () => {
      await guard(saveSettings({ ...collect(), monitor: { ...(collect().monitor as Settings["monitor"]), music: null } }));
      if (active && generation === current) void show();
    });
    $("s-dir-pick").addEventListener("click", async () => {
      const dir = await open({ directory: true, defaultPath: S.settings.projects_dir });
      if (typeof dir !== "string") return;
      await guard(saveSettings({ ...collect(), projects_dir: dir }));
      if (active && generation === current) void show();
    });
    $("s-dir-open").addEventListener("click", () => guard(api.reveal(S.settings.projects_dir)));
    $("a-restart-tour").addEventListener("click", async () => {
      await guard(saveSettings({ assistant: { ...S.settings.assistant, enabled: true, minimized: false, onboarding_done: false } }));
      window.dispatchEvent(new CustomEvent("voxie:tour"));
      if (active && generation === current) void show();
    });
    $("s-room-check").addEventListener("click", async () => {
      if (roomTimer != null) return;
      const request = ++roomRequest;
      const b = $("s-room-check") as HTMLButtonElement;
      const res = $("s-room-res");
      roomSamples = [];
      roomPeak = -90;
      b.disabled = true;
      if (!S.state?.device) {
        const device = await guard(api.micOn());
        if (!device || !active || current !== generation || request !== roomRequest) {
          if (device && !keepPreview() && roomTimer == null) void guard(api.micOff());
          b.disabled = false;
          return;
        }
      }
      b.innerHTML = `<span class="spin"></span>Мовчи 3 с…`;
      res.hidden = true;
      roomTimer = window.setTimeout(() => {
        roomTimer = null;
        if (!keepPreview()) void guard(api.micOff());
        b.disabled = false;
        b.innerHTML = `${icon("activity")}Перевірити кімнату (3 с)`;
        if (!roomSamples.length) {
          res.className = "room-check warn";
          res.textContent = "Сигнал мікрофона не надійшов.";
          res.hidden = false;
          return;
        }
        const sorted = [...roomSamples].sort((a, c) => a - c);
        const med = sorted[sorted.length >> 1];
        const cls = roomPeak > -1 ? "bad" : med < -55 ? "good" : med < -42 ? "warn" : "bad";
        const msg = roomPeak > -1
          ? `Шум ${med.toFixed(0)} дБ, але є кліпінг (пік ${roomPeak.toFixed(0)} дБ) — зменш підсилення мікрофона.`
          : med < -55
            ? `Тиха студія (${med.toFixed(0)} дБ) — чудові умови для запису.`
            : med < -42
              ? `Помірний фон (${med.toFixed(0)} дБ) — підійде, залиш шумодав увімкненим.`
              : `Гучний фон (${med.toFixed(0)} дБ) — прикрий вікно або відсунь мікрофон від кулерів.`;
        res.className = `room-check ${cls}`;
        res.textContent = msg;
        res.hidden = false;
      }, 3000);
    });

    // hotkey capture
    document.querySelectorAll<HTMLElement>(".hk-input").forEach((el) => {
      const key = el.dataset.hk as keyof Hotkeys;
      const stop = async (combo?: string) => {
        capturing = null;
        el.classList.remove("rec");
        const hk = { ...S.settings.hotkeys };
        if (combo !== undefined) {
          const clash = HK.find(([k]) => k !== key && combo && hk[k] === combo);
          if (clash) {
            toast(`Ця комбінація вже стоїть на «${clash[1]}»`);
            combo = undefined;
          } else hk[key] = combo;
        }
        el.innerHTML = kbd(hk[key]) || '<span style="color:var(--faint)">не задано</span>';
        // Always resume, including Escape, blur, duplicates and failed saves.
        try {
          if (combo !== undefined && combo !== S.settings.hotkeys[key]) await saveSettings({ hotkeys: hk });
        } catch (e) {
          el.innerHTML = kbd(S.settings.hotkeys[key]) || "не задано";
          toast(String(e));
        } finally {
          if (!capturing) await suspend(false);
        }
      };
      const start = async () => {
        if (capturing) return;
        capturing = el;
        el.classList.add("rec");
        el.textContent = "натисни комбінацію…";
        await suspend(true);
      };
      el.addEventListener("click", start);
      el.addEventListener("keydown", (e) => {
        if (capturing !== el) {
          if (e.key === "Enter" || e.key === " ") { e.preventDefault(); start(); }
          return;
        }
        e.preventDefault();
        e.stopPropagation();
        if (e.key === "Escape") return void stop();
        if ((e.key === "Backspace" || e.key === "Delete") && !e.ctrlKey && !e.altKey && !e.shiftKey) return void stop("");
        const combo = comboFromEvent(e);
        if (combo) stop(combo);
      });
      el.addEventListener("blur", () => { if (capturing === el) stop(); });
    });
  }

  function leave() {
    active = false;
    ++generation;
    if (timer) {
      clearTimeout(timer);
      timer = 0;
      if (document.getElementById("s-device")) guard(saveSettings(collect()));
    }
    if (capturing) {
      capturing.classList.remove("rec");
      capturing = null;
      void suspend(false);
    }
    cancelRoom();
  }

  return { show, leave };
}
