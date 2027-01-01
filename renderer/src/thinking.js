import { S } from "./state.js";
import { renderInto } from "./markdown.js";
import { isAtBottom, scrollToBottom } from "./scroll.js";

export function ensureThinking() {
  if (!S.assistant || S.assistant.thinkingEl) return;
  const details = document.createElement("details");
  details.className = "thinking";
  details.open = false;

  const summary = document.createElement("summary");
  summary.textContent = "Thinking…";

  const body = document.createElement("div");
  body.className = "thinking-body markdown-body";

  details.append(summary, body);
  S.assistant.column.insertBefore(details, S.assistant.body);

  S.assistant.thinkingEl = details;
  S.assistant.thinkingBody = body;
  S.assistant.thinkingSummary = summary;
  S.assistant.thinkingStartedAt = performance.now();
  S.assistant.thinkingFollow = true;

  // Follow the live tail only while the reader stays at the bottom. Scrolling
  // up turns follow off; scrolling back to the very bottom turns it on again.
  body.addEventListener(
    "scroll",
    () => {
      if (
        !S.assistant ||
        S.assistant.thinkingBody !== body ||
        !S.assistant.thinkingEl ||
        !S.assistant.thinkingEl.open
      ) {
        return;
      }
      S.assistant.thinkingFollow = isAtBottom(body);
    },
    { passive: true },
  );
  body.addEventListener(
    "wheel",
    (event) => {
      if (!S.assistant || S.assistant.thinkingBody !== body) return;
      if (event.deltaY < 0 && body.scrollHeight > body.clientHeight + 1) {
        S.assistant.thinkingFollow = false;
      }
    },
    { passive: true },
  );

  // Opening the block mid-stream jumps to the live tail; renderAssistant
  // then keeps it stuck there until the reader scrolls up. A finished
  // block reopens at its remembered position instead.
  details.addEventListener("toggle", () => {
    if (
      !details.open ||
      !S.assistant ||
      S.assistant.thinkingEl !== details ||
      S.assistant.thinkingDone
    ) {
      return;
    }
    S.assistant.thinkingFollow = true;
    scrollToBottom(body);
  });
}

export function finishThinking() {
  if (!S.assistant || !S.assistant.thinkingEl || S.assistant.thinkingDone) return;
  if (S.selectionPointerDown) {
    S.assistant.pendingFinishThinking = true;
    return;
  }
  S.assistant.pendingFinishThinking = false;
  S.assistant.thinkingDone = true;
  renderInto(S.assistant.thinkingBody, S.assistant.thinkingSource);
  const seconds = Math.max(
    1,
    Math.round((performance.now() - S.assistant.thinkingStartedAt) / 1000),
  );
  S.assistant.thinkingSummary.textContent = `Thought for ${seconds}s`;
  S.assistant.thinkingEl.open = false;
}
