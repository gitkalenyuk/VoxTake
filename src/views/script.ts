// New project: text, style, language, and the phrases the text is cut into.
import { open } from "@tauri-apps/plugin-dialog";
import { api, LANGS, type Phrase, type Style } from "../api";
import { $, esc, fmtTime, guard, guessLang, toast } from "../ui";
import { S, refresh, styleOf, syncStyle } from "../store";

export function initScript(nav: (view: string) => void) {
  let draft: Phrase[] = [];
  /** the text the phrase list was made from: a list for an older text is rebuilt on create */
  let draftText = "";
  let phrasesEdited = false;
  const text = $("f-text") as HTMLTextAreaElement;
  const styleSel = $("f-style") as HTMLSelectElement;
  const langSel = $("f-lang") as HTMLSelectElement;

  langSel.innerHTML = LANGS.map(([v, l]) => `<option value="${v}">${l}</option>`).join("");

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
      el.addEventListener("input", () => {
        phrasesEdited = true;
        if (draft[i]) draft[i].text = plain(el.innerText);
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
          const b = plain(el.innerText).slice(a.length).trim();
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
            el.closest("li")!.remove();
            resplit(prev, [joined], i - 1, false, prevText.length);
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
  async function resplit(el: HTMLElement, parts: string[], focusIdx?: number, cursorAtStart = false, cursorOffset?: number) {
    const all = [...document.querySelectorAll<HTMLElement>("#phrase-list .ph-text")].flatMap((x) => (x === el ? parts : [plain(x.innerText)])).filter(Boolean);
    await remark(all, focusIdx, cursorAtStart, cursorOffset);
  }

  /** Stress and pause marks for hand-made phrases in a single batch IPC call. */
  async function remark(texts: string[], focusIdx?: number, cursorAtStart = false, cursorOffset?: number) {
    const out = (await guard(api.markPhrases(texts, styleSel.value))) ?? [];
    draft = out;
    phrasesEdited = true;
    drawDraft();
    if (focusIdx !== undefined) {
      const els = document.querySelectorAll<HTMLElement>("#phrase-list .ph-text");
      if (els.length) {
        const target = els[Math.max(0, Math.min(focusIdx, els.length - 1))];
        placeCaret(target, cursorAtStart, cursorOffset);
      }
    }
  }

  async function split() {
    const t = text.value.trim();
    if (!t) return toast("Спершу встав текст");
    draft = (await guard(api.split(t, styleSel.value))) ?? [];
    draftText = t;
    phrasesEdited = false;
    drawDraft();
  }

  // the language follows the text (not the style) until the user picks one by hand
  let langByHand = false;
  langSel.addEventListener("change", () => { langByHand = true; });
  const autoLang = () => {
    if (!langByHand) langSel.value = guessLang(text.value) ?? S.settings.language;
  };

  $("b-import-text").addEventListener("click", async () => {
    const path = await open({ multiple: false, filters: [{ name: "Текст або субтитри", extensions: ["txt", "md", "srt", "vtt"] }] });
    if (typeof path !== "string") return;
    const content = await guard(api.readScriptFile(path));
    if (content == null) return;
    text.value = content;
    const nameInput = $("f-name") as HTMLInputElement;
    if (!nameInput.value.trim()) {
      const base = path.split(/[\\/]/).pop()?.replace(/\.[^.]+$/, "") ?? "";
      if (base) nameInput.value = base;
    }
    count();
    autoLang();
    await split();
  });
  $("b-split").addEventListener("click", split);
  text.addEventListener("input", () => { count(); autoLang(); });
  styleSel.addEventListener("change", () => {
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
    if (S.state && S.state.mode !== "idle") return toast("Спершу зупини запис");
    // phrases edited by hand are kept; an untouched or stale list is rebuilt from the text
    const edited = draft.length && draftText === t ? phraseTexts() : null;
    const name = ($("f-name") as HTMLInputElement).value.trim() || t.split(/\s+/).slice(0, 4).join(" ");
    const b = $("b-create") as HTMLButtonElement;
    b.disabled = true;
    const p = await guard(api.createProject(name, t, styleSel.value, langSel.value, edited));
    b.disabled = false;
    if (!p) return;
    S.project = p;
    S.state = await api.state();
    syncStyle();
    refresh("project");
    refresh("state");
    ($("f-name") as HTMLInputElement).value = "";
    text.value = "";
    langByHand = false;
    phrasesEdited = false;
    draft = [];
    drawDraft();
    count();
    nav("stage");
    toast(`Проєкт «${p.name}» створено: ${p.phrases.length} фраз`, "ok");
  });

  function show() {
    fillStyles();
    autoLang();
    count();
    drawDraft();
  }

  return { show, fillStyles };
}
