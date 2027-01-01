import { messages, viewport } from "./state.js";

export function isNearBottom(el = viewport) {
  return el.scrollHeight - el.scrollTop - el.clientHeight < 140;
}

export function isAtBottom(el, tolerance = 2) {
  return el.scrollHeight - el.scrollTop - el.clientHeight <= tolerance;
}

export function scrollToBottom(el = viewport) {
  el.scrollTop = el.scrollHeight;
}

// Jump to one message by its conversation index and briefly highlight it.
export function scrollToMessage(index) {
  const wanted = Number(index);
  if (!Number.isFinite(wanted)) return;
  const target = [...messages.querySelectorAll(".msg")].find(
    (candidate) => Number(candidate.dataset.index) === wanted,
  );
  if (!target) return;
  target.scrollIntoView({ behavior: "smooth", block: "center" });
  target.classList.remove("msg-flash");
  // Restart the animation when the same row is clicked twice.
  void target.offsetWidth;
  target.classList.add("msg-flash");
  window.setTimeout(() => target.classList.remove("msg-flash"), 1600);
}

/* ------------------------------------------------------------------ */
/* Messages                                                            */
/* ------------------------------------------------------------------ */
