import { messages, sourceByMessage, S } from "./state.js";
import { ICONS } from "./icons.js";
import { copyText, sendToHost } from "./clipboard.js";
import { updateDetailsAction } from "./footer.js";

export function iconButton(name, label, onClick) {
  const button = document.createElement("button");
  button.type = "button";
  button.className = `msg-action action-${name}`;
  button.title = label;
  button.setAttribute("aria-label", label);
  button.dataset.feedback = "icon";
  button.innerHTML = ICONS[name];
  button.addEventListener("click", (event) => {
    event.preventDefault();
    onClick(button);
  });
  return button;
}

export function addUserActions(article) {
  const actions = document.createElement("div");
  actions.className = "msg-actions";
  actions.append(
    iconButton("copy", "Copy prompt", (button) => {
      copyText(sourceByMessage.get(article) || "", button);
    }),
  );
  article.appendChild(actions);
  updateEditButtons();
}

// Edit is offered only on the latest user message, and hidden while that
// prompt is already open in the composer.
export function updateEditButtons() {
  const users = [...messages.querySelectorAll(".msg.user")];
  const latest = users[users.length - 1] || null;
  for (const article of users) {
    const actions = article.querySelector(".msg-actions");
    if (!actions) continue;
    const existing = actions.querySelector(".action-edit");
    const canEdit = !S.editing && article === latest;
    if (canEdit && !existing) {
      actions.append(
        iconButton("edit", "Edit prompt", () => {
          sendToHost({
            type: "action",
            action: "edit",
            index: Number(article.dataset.index),
          });
        }),
      );
    } else if (!canEdit && existing) {
      existing.remove();
    }
  }
}

export function addAssistantActions(article, index) {
  const actions = document.createElement("div");
  actions.className = "msg-actions";
  const messageIndex = Number(index);
  actions.append(
    iconButton("copy", "Copy response", (button) => {
      copyText(sourceByMessage.get(article) || "", button);
    }),
  );
  const target = article.querySelector(".msg-column") || article;
  target.appendChild(actions);
  updateDetailsAction(article);
}

// Details is an informational icon next to Copy, shown only once metrics are
// known. Hovering it reveals the full tooltip; clicking does nothing.
function redoButton() {
  return iconButton("redo", "Regenerate response", () => {
    sendToHost({ type: "action", action: "redo" });
  });
}

// Redo is only offered under the last message in the log, and never while the
// answer is still streaming.
export function updateRedoButtons() {
  const articles = [...messages.querySelectorAll(".msg")];
  const last = articles[articles.length - 1];
  for (const article of articles) {
    if (!article.classList.contains("assistant")) continue;
    const actions = article.querySelector(".msg-actions");
    if (!actions) continue;
    const existing = actions.querySelector(".action-redo");
    const canRedo =
      article === last && !article.classList.contains("streaming") && !S.editing;
    if (canRedo && !existing) {
      actions.prepend(redoButton());
    } else if (!canRedo && existing) {
      existing.remove();
    }
  }
}
