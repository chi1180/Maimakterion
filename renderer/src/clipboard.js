import { ICONS } from "./icons.js";

export function sendToHost(payload) {
  const handlers =
    window.webkit && window.webkit.messageHandlers
      ? window.webkit.messageHandlers
      : null;
  const handler =
    handlers && (handlers.maimakterion || handlers["maimakterion"]);
  if (handler && typeof handler.postMessage === "function") {
    try {
      handler.postMessage(JSON.stringify(payload));
      return true;
    } catch (_err) {
      return false;
    }
  }
  return false;
}

function showCopied(button) {
  if (!button) return;
  if (button.dataset.feedback === "icon") {
    if (!button.dataset.originalIcon) {
      button.dataset.originalIcon = button.innerHTML;
    }
    button.innerHTML = ICONS.check;
    button.classList.add("copied");
    window.setTimeout(() => {
      button.innerHTML = button.dataset.originalIcon;
      button.classList.remove("copied");
      delete button.dataset.originalIcon;
    }, 1200);
    return;
  }
  const original = button.textContent;
  button.textContent = "Copied!";
  window.setTimeout(() => {
    button.textContent = original;
  }, 1200);
}

export function copyText(text, button) {
  if (!text) return;
  const sent = sendToHost({ type: "copy", text });
  if (!sent && navigator.clipboard) {
    navigator.clipboard.writeText(text).catch(() => {});
  }
  showCopied(button);
}

document.addEventListener("click", (event) => {
  const target = event.target;
  if (!(target instanceof Element)) return;

  const codeButton = target.closest("button.copy-code");
  if (codeButton) {
    const code = codeButton.closest(".code-block")?.querySelector("code");
    copyText(code ? code.textContent : "", codeButton);
  }
});

/* ------------------------------------------------------------------ */
/* Host API                                                            */
/* ------------------------------------------------------------------ */
