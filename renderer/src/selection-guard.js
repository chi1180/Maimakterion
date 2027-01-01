import { S } from "./state.js";
import { finishAssistant, flushRender } from "./streaming.js";
import { finishThinking } from "./thinking.js";

function releaseSelectionPointer() {
  if (!S.selectionPointerDown) return;
  S.selectionPointerDown = false;
  if (S.deferredTimer) window.clearTimeout(S.deferredTimer);
  // Let WebKit finish applying the final selection from the pointer release
  // before rebuilding the DOM and restoring it.
  S.deferredTimer = window.setTimeout(() => {
    S.deferredTimer = 0;
    if (S.selectionPointerDown) return;
    if (!S.assistant) {
      S.deferredRender = false;
      return;
    }
    if (S.assistant.finishRequested) {
      S.deferredRender = false;
      finishAssistant();
      return;
    }
    if (S.assistant.pendingFinishThinking) finishThinking();
    if (S.deferredRender) {
      S.deferredRender = false;
      flushRender();
    }
  }, 0);
}

document.addEventListener(
  "pointerdown",
  (event) => {
    if (event.button !== 0) return;
    const target = event.target;
    if (!(target instanceof Element)) return;
    if (!target.closest(".msg-body, .thinking-body")) return;
    if (target.closest("button, a, summary")) return;
    S.selectionPointerDown = true;
  },
  true,
);
document.addEventListener("pointerup", releaseSelectionPointer, true);
document.addEventListener("pointercancel", releaseSelectionPointer, true);
window.addEventListener("blur", releaseSelectionPointer);
