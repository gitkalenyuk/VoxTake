// New project: text, style, language, and the phrases the text is cut into.
import { ask, open } from "../dialogs";
import { api, LANGS, on, type Phrase, type Style } from "../api";
import { $, esc, fmtTime, guard, guessLang, toast } from "../ui";
import { S, acceptsChanges, activateProject, styleOf } from "../store";

export function initScript(nav: (view: string) => void, initialDraft?: string | null) {
  let draft: Phrase[] = [];
  /** the text the phrase list was made from: a list for an older text is rebuilt on create */
  let draftText = "";
  let phrasesEdited = false;
  let revision = 0;
  let timer: number | undefined;
  let persistTimer: number | undefined;
  let restored = false;
  let saveRevision = 0;
  let writes = Promise.resolve();
  const nameInput = $<HTMLInputElement>("f-name");
  const text = $("f-text") as HTMLTextAreaElement;
  const styleSel = $("f-style") as HTMLSelectElement;
  const langSel = $("f-lang") as HTMLSelectElement;

  langSel.innerHTML = LANGS.map(([v, l]) => `<option value="${v}">${l}</option>`).join("");

  function persistDraft() {
    clearTimeout(persistTimer);
    persistTimer = undefined;
    const id = ++saveRevision;
    const has = !!(text.value.trim() || nameInput.value.trim());
    S.hasDraft = has;
    $("clear-draft").hidden = !has;
    const raw = has ? JSON.stringify({
      name: nameInput.value, text: text.value, style: styleSel.value, language: langSel.value,
      manual: langByHand, phrases: phrasesEdited ? draft.map(p => p.text) : null,
    }) : null;
    writes = writes.then(async () => {
      if (id !== saveRevision) return;
      try {
        await api.saveDraft(raw);
        if (id === saveRevision) $("draft-status").textContent = has ? "Збережено локально" : "";
      } catch {
        if (id === saveRevision) $("draft-status").textContent = "Не вдалося зберегти чернетку";
      }
    });
  }

  function flush() {
    if (persistTimer !== undefined) persistDraft();
  }

  function scheduleSave() {
    clearTimeout(persistTimer);
    ++saveRevision;
    $("draft-status").textContent = "";
    $("clear-draft").hidden = !(text.value.trim() || nameInput.value.trim());
    persistTimer = window.setTimeout(persistDraft, 280);
  }

  function clearDraft() {
    clearTimeout(timer);
    ++revision;
    draft = [];
    draftText = "";
    text.value = nameInput.value = "";
    langByHand = phrasesEdited = false;
    langSel.value = S.settings.language;
    drawDraft();
    count();
    persistDraft();
  }

  function fillStyles() {
    const cur = styleSel.value || S.settings.style_id;
    const opt = (x: Style) => `<option value="${esc(x.id)}">${esc(x.name)}</option>`;
    const user = S.styles.filter((x) => !x.builtin);
    styleSel.innerHTML = (user.length ? `<optgroup label="Свої">${user.map(opt).join("")}</optgroup>` : "") + `<optgroup label="Вбудовані">${S.styles.filter((x) => x.builtin).map(opt).join("")}</optgroup>`;
    styleSel.value = S.styles.some((x) => x.id === cur) ? cur : S.styles[0]?.id ?? "";
    brief();
  }

  function brief() {
    const st = styleOf(styleSel.value);
    $("style-brief").innerHTML = st
      ? [`${st.tempo.syllables_per_sec.toFixed(1)} скл/с`, `≈ ${st.tempo.words_per_min || Math.round((st.tempo.syllables_per_sec / 2.3) * 60)} слів/хв`, `паузи до ${st.pauses.between_phrases_max_sec} с`, `інтонація ${st.pitch.range_semitones.toFixed(0)} пт`, `фрази ${st.phrasing.phrase_len_sec_min}–${st.phrasing.phrase_len_sec_max} с`]
          .map((t) => `<span class="tag">${t}</span>`)
          .join("")
      : "";
  }

  function count() {
    const words = text.value.trim().split(/\s+/).filter(Boolean).length;
    const st = styleOf(styleSel.value);
    const wpm = st ? st.tempo.words_per_min || (st.tempo.syllables_per_sec / 2.3) * 60 : 150;
    $("f-count").textContent = words ? `${words} слів · ≈ ${fmtTime((words / wpm) * 60)}` : "";
  }

  function drawDraft() {
    const st = styleOf(styleSel.value);
    const max = st?.phrasing.phrase_len_sec_max ?? 8;
    $("phrase-empty").hidden = draft.length > 0;
    $("ph-count").textContent = draft.length ? `${draft.length} · ≈ ${fmtTime(draft.reduce((s, p) => s + p.est_sec, 0))}` : "";
    $("phrase-list").innerHTML = draft
      .map((p) => {
        const html = p.words.map((w) => `<span class="${w.stress ? "b" : ""}">${esc(w.text)}</span>${w.pause_after ? `<i class="pz" contenteditable="false">${w.pause_after === 2 ? "‖" : "|"}</i>` : ""}`).join(" ");
        return `<li><div class="ph-text" contenteditable="true" spellcheck="false">${html}</div><span class="ph-sec ${p.est_sec > max * 1.05 ? "long" : ""}" title="${p.est_sec > max * 1.05 ? "Задовга для одного видиху в цьому стилі" : ""}">${p.est_sec.toFixed(1)} с</span></li>`;
      })
      .join("");
    // Enter splits a phrase, Backspace at its very start joins it with the one above
    $("phrase-list").querySelectorAll<HTMLElement>(".ph-text").forEach((el, i) => {
      el.addEventListener("paste", (e) => {
        e.preventDefault();
        const clip = e.clipboardData?.getData("text/plain") ?? "";
        const clean = clip.replace(/\r?\n+/g, " ").replace(/\s+/g, " ");
        document.execCommand("insertText", false, clean);
      });
      let markTimer: number | undefined;
      el.addEventListener("input", () => {
        phrasesEdited = true;
        if (!draft[i]) return;
        ++revision;
        draft[i].text = plain(el.innerText);
        text.value = draftText = draft.map(p => p.text).join("\n");
        count();
        scheduleSave();
        const value = draft[i].text;
        const row = draft[i];
        // Reopening the tab before the marking request finishes must keep the new words.
        row.words = [{ text: value, norm: "", syl: 0, stress: false, pause_after: 0 }];
        clearTimeout(markTimer);
        markTimer = window.setTimeout(async () => {
          if (draft[i] !== row || row.text !== value) return;
          const [marked] = value ? await api.markPhrases([value], styleSel.value).catch(() => []) : [];
          if (draft[i] !== row || row.text !== value) return;
          if (!marked && value) return;
          draft[i] = marked ? { ...marked, idx: i, text: value } : { ...row, est_sec: 0 };
          const duration = $("phrase-list").children[i]?.querySelector(".ph-sec");
          if (duration) {
            duration.textContent = `${draft[i].est_sec.toFixed(1)} с`;
            duration.classList.toggle("long", draft[i].est_sec > max * 1.05);
          }
          $("ph-count").textContent = `${draft.length} · ≈ ${fmtTime(draft.reduce((sum, ph) => sum + ph.est_sec, 0))}`;
        }, 180);
      });
      el.addEventListener("keydown", (e) => {
        const sel = getSelection();
        if (e.key === "Enter") {
          e.preventDefault();
          if (!sel?.rangeCount) return;
          const r = sel.getRangeAt(0);
          const before = document.createRange();
          before.selectNodeContents(el);
          before.setEnd(r.startContainer, r.startOffset);
          const a = plain(before.toString());
          const after = document.createRange();
          after.selectNodeContents(el);
          after.setStart(r.endContainer, r.endOffset);
          const b = plain(after.toString());
          if (a && b) resplit(el, [a, b], i + 1, true);
        } else if (e.key === "Backspace" && sel?.rangeCount && sel.isCollapsed) {
          const r = sel.getRangeAt(0);
          const before = document.createRange();
          before.selectNodeContents(el);
          before.setEnd(r.startContainer, r.startOffset);
          const prev = el.closest("li")?.previousElementSibling?.querySelector<HTMLElement>(".ph-text");
          if (!before.toString().trim() && prev) {
            e.preventDefault();
            const prevText = plain(prev.innerText);
            const joined = `${prevText} ${plain(el.innerText)}`.trim();
            resplit(prev, [joined], i - 1, false, prevText.length, el);
          }
        }
      });
    });
  }

  const plain = (s: string) => s.replace(/[|‖]/g, " ").replace(/\s+/g, " ").trim();
  const phraseTexts = () => [...document.querySelectorAll<HTMLElement>("#phrase-list .ph-text")].map((el) => plain(el.innerText)).filter(Boolean);

  function placeCaret(el: HTMLElement, atStart: boolean, offset?: number) {
    el.focus();
    const sel = window.getSelection();
    if (!sel) return;
    const range = document.createRange();
    if (atStart) {
      range.selectNodeContents(el);
      range.collapse(true);
    } else if (offset !== undefined) {
      const walker = document.createTreeWalker(el, NodeFilter.SHOW_TEXT, {
        acceptNode: (n) => (n.parentElement?.closest(".pz") ? NodeFilter.FILTER_REJECT : NodeFilter.FILTER_ACCEPT),
      });
      let rem = offset;
      let node: Node | null;
      let placed = false;
      while ((node = walker.nextNode())) {
        const len = node.textContent?.length ?? 0;
        if (rem <= len) {
          range.setStart(node, rem);
          range.collapse(true);
          placed = true;
          break;
        }
        rem -= len;
      }
      if (!placed) {
        range.selectNodeContents(el);
        range.collapse(false);
      }
    } else {
      range.selectNodeContents(el);
      range.collapse(false);
    }
    sel.removeAllRanges();
    sel.addRange(range);
  }

  /** Replace one phrase element by `parts`, then re-mark everything through the backend. */
  async function resplit(el: HTMLElement, parts: string[], focusIdx?: number, cursorAtStart = false, cursorOffset?: number, skip?: HTMLElement) {
    const all = [...document.querySelectorAll<HTMLElement>("#phrase-list .ph-text")].flatMap((x) => (x === skip ? [] : x === el ? parts : [plain(x.innerText)])).filter(Boolean);
    await remark(all, focusIdx, cursorAtStart, cursorOffset);
  }

  /** Stress and pause marks for hand-made phrases in a single batch IPC call. */
  async function remark(texts: string[], focusIdx?: number, cursorAtStart = false, cursorOffset?: number) {
    clearTimeout(timer);
    const current = ++revision;
    const out = await guard(api.markPhrases(texts, styleSel.value));
    if (revision !== current || !out) return;
    draft = out;
    text.value = draftText = texts.join("\n");
    count();
    phrasesEdited = true;
    drawDraft();
    persistDraft();
    if (focusIdx !== undefined) {
      const els = document.querySelectorAll<HTMLElement>("#phrase-list .ph-text");
      if (els.length) {
        const target = els[Math.max(0, Math.min(focusIdx, els.length - 1))];
        placeCaret(target, cursorAtStart, cursorOffset);
      }
    }
  }

  async function split() {
    clearTimeout(timer);
    const current = ++revision;
    const t = text.value.trim();
    if (!t) return toast("Спершу встав текст");
    const result = await guard(api.split(t, styleSel.value));
    if (!result || current !== revision) return;
    draft = result;
    draftText = t;
    phrasesEdited = false;
    drawDraft();
    persistDraft();
  }

  // the language follows the text (not the style) until the user picks one by hand
  let langByHand = false;
  langSel.addEventListener("change", () => { langByHand = true; scheduleSave(); });
  nameInput.addEventListener("input", scheduleSave);
  const autoLang = () => {
    if (!langByHand) langSel.value = guessLang(text.value) ?? S.settings.language;
  };

  $("b-import-text").addEventListener("click", async () => {
    const path = await open({ multiple: false, filters: [{ name: "Текст або субтитри", extensions: ["txt", "md", "srt", "vtt"] }] });
    if (typeof path !== "string") return;
    const content = await guard(api.readScriptFile(path));
    if (content == null) return;
    if (text.value.trim() && !(await ask("Замінити текст поточної чернетки вмістом файлу?", { title: "Імпорт тексту", okLabel: "Замінити", cancelLabel: "Скасувати" }))) return;
    text.value = content;
    phrasesEdited = false;
    scheduleSave();
    if (!nameInput.value.trim()) {
      const base = path.split(/[\\/]/).pop()?.replace(/\.[^.]+$/, "") ?? "";
      if (base) nameInput.value = base;
    }
    count();
    autoLang();
    await split();
  });
  $("b-split").addEventListener("click", async () => {
    if (phrasesEdited && !(await ask("Розбити текст заново? Межі, задані вручну, зміняться.", { title: "Поділ на фрази", okLabel: "Розбити", cancelLabel: "Скасувати" }))) return;
    await split();
  });
  $("clear-draft").addEventListener("click", async () => {
    if (await ask("Очистити текст та назву чернетки?", { title: "Чернетка", okLabel: "Очистити", cancelLabel: "Скасувати" })) clearDraft();
  });
  text.addEventListener("input", () => {
    clearTimeout(timer);
    revision++;
    phrasesEdited = false;
    count();
    autoLang();
    scheduleSave();
    draft = [];
    draftText = "";
    drawDraft();
    if (text.value.trim()) timer = window.setTimeout(split, 360);
  });
  styleSel.addEventListener("change", () => {
    scheduleSave();
    brief();
    count();
    if (draft.length) {
      if (phrasesEdited) remark(phraseTexts());
      else split();
    }
  });

  $("b-create").addEventListener("click", async () => {
    const t = text.value.trim();
    if (!t) return toast("Спершу встав текст");
    if (!acceptsChanges()) return toast("Зупини запис та дочекайся завершення обробки");
    // phrases edited by hand are kept; an untouched or stale list is rebuilt from the text
    const edited = phrasesEdited && draftText.trim() === t ? phraseTexts() : null;
    if (edited && !edited.length) return toast("Потрібна хоча б одна фраза зі словами");
    const source = edited ? edited.join("\n") : t;
    const name = ($("f-name") as HTMLInputElement).value.trim() || t.split(/\s+/).slice(0, 4).join(" ");
    const b = $("b-create") as HTMLButtonElement;
    b.disabled = true;
    flush();
    const submitted = saveRevision;
    try {
      const p = await guard(api.createProject(name, source, styleSel.value, langSel.value, edited));
      if (!p || !await guard(activateProject(p))) return;
      // Input received while native project creation was in progress
      // belongs to the next draft, even if the earlier save succeeded.
      if (submitted === saveRevision) {
        clearDraft();
        nav("stage");
      }
      toast(`Проєкт «${p.name}» створено · фраз у сценарії ${p.phrases.length}`, "ok");
    } finally { b.disabled = false; }
  });

  function show() {
    fillStyles();
    if (!restored) {
      restored = true;
      try {
        const saved = JSON.parse(initialDraft ?? "null");
        initialDraft = null;
        if (saved && typeof saved.text === "string") {
          text.value = saved.text;
          nameInput.value = saved.name ?? "";
          if (styleOf(saved.style)) styleSel.value = saved.style;
          langByHand = !!saved.manual;
          if (langByHand && LANGS.some(([code]) => code === saved.language)) langSel.value = saved.language;
          else langByHand = false;
          brief();
          $("draft-status").textContent = "Чернетку відновлено";
          $("clear-draft").hidden = false;
          if (Array.isArray(saved.phrases) && saved.phrases.length && saved.phrases.every((p: unknown) => typeof p === "string")) void remark(saved.phrases.filter(Boolean));
          else if (text.value.trim()) void split();
        }
      } catch { toast("Не вдалося відкрити чернетку"); }
    }
    autoLang();
    count();
    drawDraft();
  }

  window.addEventListener("voxtake:example", async () => {
    if ((text.value.trim() || nameInput.value.trim()) && !(await ask("Замінити чернетку пробним текстом?", { title: "Текст для проби", okLabel: "Замінити", cancelLabel: "Скасувати" }))) return;
    clearDraft();
    nameInput.value = "Ранок у місті";
    text.value = "Місто прокидається раніше за сонце. Перший трамвай повільно рушає вздовж набережної. У кав’ярні на розі вже пахне свіжою випічкою. Ще мить — і тихі вулиці наповняться голосами.";
    autoLang();
    count();
    await split();
  });
  window.addEventListener("pagehide", flush);
  on("window-hidden", flush);

  return { show, fillStyles, leave: flush };
}
