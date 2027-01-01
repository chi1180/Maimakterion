import { createOrb } from "./nebula-orb.js";
import { messages, orbByArticle, S } from "./state.js";

export function activateOrb(orb) {
  if (!orb || S.activeOrb === orb) return;
  if (S.orbAttachTimer) {
    window.clearTimeout(S.orbAttachTimer);
    S.orbAttachTimer = 0;
  }
  S.activeOrb?.detachScene();
  S.activeOrb = orb;
  // Wait for streamed bursts (history replay, fast tokens) to settle before
  // paying for a GPU context and shader compile.
  S.orbAttachTimer = window.setTimeout(() => {
    S.orbAttachTimer = 0;
    if (S.activeOrb === orb && orb.el.isConnected) orb.attachScene();
  }, 240);
}

export function deactivateOrb() {
  if (S.orbAttachTimer) {
    window.clearTimeout(S.orbAttachTimer);
    S.orbAttachTimer = 0;
  }
  S.activeOrb?.detachScene();
  S.activeOrb = null;
}

function orbArticles() {
  return [...messages.querySelectorAll(".msg.assistant, .msg.error")];
}

function latestOrbEntry() {
  const articles = orbArticles();
  const article = articles[articles.length - 1];
  return article ? { article, orb: orbByArticle.get(article) } : null;
}

// Only the last answer stays live; earlier answers are dimmed. An error keeps
// its own colour, and the latest answer mirrors the composer while the user
// types.
export function refreshOrbStates() {
  const articles = orbArticles();
  const last = articles[articles.length - 1];
  for (const article of articles) {
    const orb = orbByArticle.get(article);
    if (!orb) continue;
    if (article !== last) {
      orb.setState("disabled");
      continue;
    }
    if (S.assistant && S.assistant.article === article) continue;
    if (article.classList.contains("error")) {
      orb.setState("error");
    } else {
      orb.setState(S.composerState === "listening" ? "listening" : "idle");
    }
  }
}

// The composer reports whether the user has typed anything. While an answer
// streams, the stream owns the orb, so the composer state is remembered and
// applied when it finishes.
export function setComposerState(state) {
  S.composerState = state === "listening" ? "listening" : "idle";
  if (S.assistant) return;
  // On a new chat there is no answer to mirror yet, so the empty state's
  // orb takes the listening state while the user types.
  if (S.emptyOrb && S.emptyOrb.el.isConnected) {
    S.emptyOrb.setState(S.composerState);
    return;
  }
  const entry = latestOrbEntry();
  if (!entry || !entry.orb) return;
  if (entry.article.classList.contains("error")) return;
  entry.orb.setState(S.composerState);
}

// Builds the empty state's orb into its slot under the heading and gives it
// the WebGL context until the first message takes the log over.
export function initEmptyOrb() {
  const slot = document.getElementById("empty-orb");
  if (!slot) return;
  S.emptyOrb = createOrb({
    size: 96,
    colorFrom: "#818cf8",
    colorTo: "#22d3ee",
    state: S.composerState,
    label: "Assistant",
  });
  slot.appendChild(S.emptyOrb.el);
  activateOrb(S.emptyOrb);
}
