import { createOrb } from "./nebula-orb.js";
import { messages, sourceByMessage, orbByArticle, S } from "./state.js";
import { ICONS } from "./icons.js";
import { renderInto } from "./markdown.js";
import { addUserActions, updateRedoButtons } from "./actions.js";
import { deactivateOrb, refreshOrbStates } from "./orbs.js";
import { scrollToBottom } from "./scroll.js";
import { sendToHost } from "./clipboard.js";

function ensureLog() {
  const empty = document.getElementById("empty");
  if (empty) empty.remove();
  // The empty state's orb leaves with the heading; hand the WebGL context
  // back so the streaming answer (or nothing) takes over.
  if (S.emptyOrb && S.activeOrb === S.emptyOrb) deactivateOrb();
}

export function addMessage(role, className) {
  ensureLog();
  const article = document.createElement("article");
  article.className = `msg ${className || role}`;

  const body = document.createElement("div");
  body.className = "msg-body markdown-body";

  if ((className || role) === "assistant") {
    const orb = createOrb({
      size: 48,
      colorFrom: "#818cf8",
      colorTo: "#22d3ee",
      label: "Assistant",
    });
    const column = document.createElement("div");
    column.className = "msg-column";
    column.appendChild(body);
    article.append(orb.el, column);
    orbByArticle.set(article, orb);
    messages.appendChild(article);
    return { article, body, column, orb };
  }

  // The bubble owns the coloured box so the actions can sit below it, outside
  // the bubble, aligned to the trailing edge.
  const bubble = document.createElement("div");
  bubble.className = "msg-bubble";
  bubble.appendChild(body);
  article.appendChild(bubble);
  messages.appendChild(article);
  return { article, body, bubble };
}
export function addUser(text, images, files, index) {
  const { article, body, bubble } = addMessage("user");
  const resolved = Number.isFinite(index) ? index : S.nextIndex;
  S.nextIndex = Math.max(S.nextIndex, resolved + 1);
  article.dataset.index = resolved;
  if (Array.isArray(images) && images.length) {
    const gallery = document.createElement("div");
    gallery.className = "msg-images";
    for (const [position, src] of images.entries()) {
      const image = document.createElement("img");
      image.src = src;
      image.alt = "Attached image";
      image.title = "Preview image";
      image.loading = "lazy";
      image.addEventListener("click", () => {
        sendToHost({
          type: "action",
          action: "preview",
          kind: "image",
          index: resolved,
          position,
        });
      });
      gallery.appendChild(image);
    }
    bubble.insertBefore(gallery, body);
  }
  if (Array.isArray(files) && files.length) {
    const list = document.createElement("div");
    list.className = "msg-files";
    for (const [position, name] of files.entries()) {
      const chip = document.createElement("button");
      chip.type = "button";
      chip.className = "msg-file";
      chip.title = name;
      chip.setAttribute("aria-label", `Preview ${name}`);
      chip.innerHTML = ICONS.file;
      const label = document.createElement("span");
      label.textContent = name;
      chip.appendChild(label);
      chip.addEventListener("click", () => {
        sendToHost({
          type: "action",
          action: "preview",
          kind: "text",
          index: resolved,
          position,
        });
      });
      list.appendChild(chip);
    }
    bubble.insertBefore(list, body);
  }
  if (text && text.trim()) {
    renderInto(body, text);
  } else {
    body.remove();
  }
  sourceByMessage.set(article, text || "");
  addUserActions(article);
  updateRedoButtons();
  scrollToBottom();
}

export function addError(text) {
  ensureLog();
  const article = document.createElement("article");
  article.className = "msg error";

  const orb = createOrb({
    size: 40,
    colorFrom: "#818cf8",
    colorTo: "#22d3ee",
    state: "error",
    label: "Assistant",
  });

  const bubble = document.createElement("div");
  bubble.className = "error-text";
  bubble.textContent = text;

  article.append(orb.el, bubble);
  orbByArticle.set(article, orb);
  messages.appendChild(article);
  refreshOrbStates();
  updateRedoButtons();
  scrollToBottom();
}
