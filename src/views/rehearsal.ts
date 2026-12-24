import { api } from "../api";
import type { PrompterView } from "../prompterview";
import { S, acceptsChanges } from "../store";
import { $, icon, toast } from "../ui";
import * as player from "../player";

/** Visual pacing only. No sample requests or recording commands during rehearsal. */
export function initRehearsal(view: PrompterView, redraw: () => void) {
  const button = $<HTMLButtonElement>("b-rehearse");
  const speed = $<HTMLButtonElement>("rehearsal-rate");
  const rates = [1, 1.15, 1.3, 0.7, 0.85];
  let multiplier = Number(localStorage.getItem("voxtake.rehearsal"));
  if (!rates.includes(multiplier)) multiplier = 1;
  let running = false;
  let frame = 0;
  let previous = 0;
  let elapsed = 0;
  let idx = -1;
  let expected = -1;
  let deadline = 0;
  let dir = "";

  function render() {
    button.setAttribute("aria-pressed", String(running));
    button.setAttribute("aria-label", running ? "Завершити репетицію" : "Репетиція без запису");
    button.innerHTML = `${icon(running ? "square" : "circle-play")}<b>${running ? "Завершити" : "Репетиція"}</b>`;
    button.title = running ? "Завершити репетицію (Esc)" : "Читати за підсвіткою без запису (R)";
    speed.hidden = !running;
    speed.textContent = multiplier.toLocaleString("uk") + "×";
    document.body.classList.toggle("rehearsing", running);
  }

  function stop() {
    if (!running) return;
    running = false;
    cancelAnimationFrame(frame);
    view.reset();
    render();
    redraw();
  }

  function tick(now: number) {
    if (!running) return;
    if (!S.project || S.project.dir !== dir || !acceptsChanges() || !S.state) return stop();
    if (expected !== -1) {
      if (S.state.phrase === expected) {
        idx = expected;
        expected = -1;
        elapsed = 0;
        previous = now;
      } else if (S.state.phrase !== idx || now > deadline) {
        return stop();
      }
    } else if (idx !== S.state.phrase) {
      // Manually selecting a phrase restarts its pace from the first word.
      idx = S.state.phrase;
      previous = now;
      elapsed = 0;
    }
    const phrase = S.project.phrases[idx];
    if (!phrase) return stop();
    const rate = Math.max(1, S.style?.tempo.syllables_per_sec ?? 5);
    const duration = Math.max(0.65, phrase.syllables / rate);
    const pause = Math.min(1.2, Math.max(0.25, S.style?.pauses.between_phrases_max_sec ?? 0.5));
    elapsed += Math.max(0, Math.min(0.25, (now - previous) / 1000)) * multiplier;
    previous = now;
    view.setRunner(phrase, elapsed, rate);
    if (expected === -1 && elapsed >= duration + pause) {
      if (idx + 1 >= S.project.phrases.length) {
        stop();
        toast("Репетицію завершено. Аудіо не записувалось.", "ok");
        return;
      }
      expected = idx + 1;
      deadline = now + 2500;
      void api.action("goto", expected).catch(error => {
        if (running) { stop(); toast(String(error)); }
      });
    }
    frame = requestAnimationFrame(tick);
  }

  function toggle() {
    if (running) return stop();
    if (button.disabled || !S.project || !S.state || !acceptsChanges()) return;
    dir = S.project.dir;
    idx = S.state.phrase;
    expected = -1;
    elapsed = 0;
    running = true;
    player.stop();
    view.reset();
    render();
    redraw();
    previous = performance.now();
    frame = requestAnimationFrame(tick);
  }

  speed.addEventListener("click", () => {
    multiplier = rates[(rates.indexOf(multiplier) + 1) % rates.length];
    localStorage.setItem("voxtake.rehearsal", String(multiplier));
    render();
  });
  document.addEventListener("visibilitychange", () => { if (document.hidden) stop(); });
  render();
  return { toggle, stop, get running() { return running; } };
}
