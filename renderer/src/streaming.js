import { messages, sourceByMessage, emptyState, S } from "./state.js";
import { activateOrb, deactivateOrb, refreshOrbStates } from "./orbs.js";
import { addMessage } from "./messages.js";
import { addAssistantActions, updateRedoButtons } from "./actions.js";
import { renderInto } from "./markdown.js";
import { isNearBottom, scrollToBottom } from "./scroll.js";
import { ensureThinking, finishThinking } from "./thinking.js";

export function beginAssistant(index) {
  if (S.assistant) finishAssistant();
  const { article, body, column, orb } = addMessage("assistant");
  const resolved = Number.isFinite(index) ? index : S.nextIndex;
  S.nextIndex = Math.max(S.nextIndex, resolved + 1);
  article.dataset.index = resolved;
  article.classList.add("streaming");
  addAssistantActions(article, article.dataset.index);
  S.assistant = {
    article,
    body,
    column,
    orb,
    orbState: "connecting",
    source: "",
    thinkingEl: null,
    thinkingBody: null,
    thinkingSummary: null,
    thinkingSource: "",
    thinkingStartedAt: 0,
    thinkingDone: false,
    thinkingFollow: true,
    pendingFinishThinking: false,
    finishRequested: false,
  };
  activateOrb(orb);
  refreshOrbStates();
  updateRedoButtons();
  scrollToBottom();
}

// The orb mirrors the assistant lifecycle: connecting while the request opens,
// thinking while reasoning tokens arrive, speaking while text streams, then
// idle once the answer is complete.
function setAssistantOrbState(state) {
  if (!S.assistant || S.assistant.orbState === state) return;
  S.assistant.orbState = state;
  S.assistant.orb.setState(state);
}

export function appendThinking(text) {
  if (!S.assistant) beginAssistant();
  setAssistantOrbState("thinking");
  ensureThinking();
  S.assistant.thinkingSource += text;
  scheduleRender();
}

export function renderAssistant() {
  if (!S.assistant) return;
  if (S.selectionPointerDown) {
    S.deferredRender = true;
    return;
  }
  const atBottom = isNearBottom();
  // The thinking block is its own scroll container, so it sticks to its
  // bottom independently of the main viewport: scrolling up inside the
  // block pauses follow, scrolling back down to the bottom resumes it.
  const thinking =
    S.assistant.thinkingEl && !S.assistant.thinkingDone
      ? S.assistant.thinkingBody
      : null;
  // Stickiness only applies while open (a closed block measures 0x0);
  // the body is still re-rendered while closed so opening shows it fresh.
  const thinkingFollow =
    thinking && S.assistant.thinkingEl.open && S.assistant.thinkingFollow;
  renderInto(S.assistant.body, S.assistant.source);
  if (thinking) {
    renderInto(thinking, S.assistant.thinkingSource);
    if (thinkingFollow) scrollToBottom(thinking);
  }
  sourceByMessage.set(S.assistant.article, S.assistant.source);
  if (atBottom) scrollToBottom();
}

function scheduleRender() {
  if (S.selectionPointerDown) {
    S.deferredRender = true;
    return;
  }
  if (S.renderTimer) return;
  const now = performance.now();
  const wait = Math.max(0, 50 - (now - S.lastRenderAt));
  S.renderTimer = window.setTimeout(() => {
    S.renderTimer = 0;
    S.lastRenderAt = performance.now();
    renderAssistant();
  }, wait);
}

export function flushRender() {
  if (S.renderTimer) {
    window.clearTimeout(S.renderTimer);
    S.renderTimer = 0;
  }
  S.lastRenderAt = performance.now();
  renderAssistant();
}

export function appendDelta(text) {
  if (!S.assistant) beginAssistant();
  if (S.assistant.thinkingEl && !S.assistant.thinkingDone) finishThinking();
  setAssistantOrbState("speaking");
  S.assistant.source += text;
  scheduleRender();
}

export function setAssistant(text) {
  if (!S.assistant) beginAssistant();
  S.assistant.source = text;
  scheduleRender();
}

export function finishAssistant() {
  if (!S.assistant) return;
  if (S.selectionPointerDown) {
    S.assistant.finishRequested = true;
    return;
  }
  if (S.assistant.thinkingEl && !S.assistant.thinkingDone) finishThinking();
  flushRender();
  S.assistant.article.classList.remove("streaming");
  const empty =
    S.assistant.source.trim() === "" && S.assistant.thinkingSource.trim() === "";
  const article = S.assistant.article;
  const orb = S.assistant.orb;
  S.assistant = null;
  if (empty) {
    article.remove();
    if (S.activeOrb === orb) deactivateOrb();
  } else if (S.activeOrb === orb) {
    // Let the orb settle back to idle, then release the WebGL context; the
    // static CSS sphere looks the same at rest.
    window.setTimeout(() => {
      if (S.activeOrb === orb) deactivateOrb();
    }, 1600);
  }
  refreshOrbStates();
  updateRedoButtons();
}

export function reset() {
  if (S.renderTimer) {
    window.clearTimeout(S.renderTimer);
    S.renderTimer = 0;
  }
  S.deferredRender = false;
  deactivateOrb();
  S.assistant = null;
  S.editing = false;
  S.nextIndex = 0;
  messages.replaceChildren(emptyState);
  // A fresh chat shows the empty state's orb again, in whatever state the
  // composer is currently in. If history filled in right after this, the
  // first message deactivates it before its scene ever attaches.
  if (S.emptyOrb) {
    S.emptyOrb.setState(S.composerState);
    activateOrb(S.emptyOrb);
  }
}
