import MarkdownIt from "markdown-it";
import footnote from "markdown-it-footnote";
import taskLists from "markdown-it-task-lists";
import texmath from "markdown-it-texmath";
import katex from "katex";
import hljs from "highlight.js/lib/common";
import DOMPurify from "dompurify";
import { createOrb } from "./nebula-orb.js";

const messages = document.getElementById("messages");
const viewport = document.getElementById("viewport");
const emptyState = document.getElementById("empty");

const sourceByMessage = new WeakMap();
let assistant = null;
let renderTimer = 0;
let lastRenderAt = 0;
// Fallback index for streamed messages the host did not number explicitly.
let nextIndex = 0;

// Only one orb owns a WebGL context at a time. Detached orbs fall back to the
// cheap CSS sphere, so long conversations stay light.
let activeOrb = null;
let orbAttachTimer = 0;

// Every remaining answer keeps an orb, but only the last one shows the live
// assistant state; the rest are dimmed to `disabled`.
const orbByArticle = new WeakMap();
// Mirrors the composer: "listening" while the user has typed something, "idle"
// once the field is empty. The latest answer's orb reflects it.
let composerState = "idle";
// While the latest prompt is being edited in the host composer, the log shows
// the earlier history only and offers no edit or redo actions.
let editing = false;

// The empty state carries its own orb, shown under the heading on a new chat.
// While no conversation is on screen it owns the WebGL context, and it
// mirrors the composer exactly like the latest answer does.
let emptyOrb = null;

// Metrics the host measured for each answer, and which of them the user wants
// to see under the answer. The numbers are kept so the footer can be rebuilt
// when Preferences change.
const metricsByArticle = new WeakMap();
const responseDisplay = {
  generation: true,
  firstToken: true,
  speed: true,
};

function activateOrb(orb) {
  if (!orb || activeOrb === orb) return;
  if (orbAttachTimer) {
    window.clearTimeout(orbAttachTimer);
    orbAttachTimer = 0;
  }
  activeOrb?.detachScene();
  activeOrb = orb;
  // Wait for streamed bursts (history replay, fast tokens) to settle before
  // paying for a GPU context and shader compile.
  orbAttachTimer = window.setTimeout(() => {
    orbAttachTimer = 0;
    if (activeOrb === orb && orb.el.isConnected) orb.attachScene();
  }, 240);
}

function deactivateOrb() {
  if (orbAttachTimer) {
    window.clearTimeout(orbAttachTimer);
    orbAttachTimer = 0;
  }
  activeOrb?.detachScene();
  activeOrb = null;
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
function refreshOrbStates() {
  const articles = orbArticles();
  const last = articles[articles.length - 1];
  for (const article of articles) {
    const orb = orbByArticle.get(article);
    if (!orb) continue;
    if (article !== last) {
      orb.setState("disabled");
      continue;
    }
    if (assistant && assistant.article === article) continue;
    if (article.classList.contains("error")) {
      orb.setState("error");
    } else {
      orb.setState(composerState === "listening" ? "listening" : "idle");
    }
  }
}

// The composer reports whether the user has typed anything. While an answer
// streams, the stream owns the orb, so the composer state is remembered and
// applied when it finishes.
function setComposerState(state) {
  composerState = state === "listening" ? "listening" : "idle";
  if (assistant) return;
  // On a new chat there is no answer to mirror yet, so the empty state's
  // orb takes the listening state while the user types.
  if (emptyOrb && emptyOrb.el.isConnected) {
    emptyOrb.setState(composerState);
    return;
  }
  const entry = latestOrbEntry();
  if (!entry || !entry.orb) return;
  if (entry.article.classList.contains("error")) return;
  entry.orb.setState(composerState);
}

// Builds the empty state's orb into its slot under the heading and gives it
// the WebGL context until the first message takes the log over.
function initEmptyOrb() {
  const slot = document.getElementById("empty-orb");
  if (!slot) return;
  emptyOrb = createOrb({
    size: 96,
    colorFrom: "#818cf8",
    colorTo: "#22d3ee",
    state: composerState,
    label: "Assistant",
  });
  slot.appendChild(emptyOrb.el);
  activateOrb(emptyOrb);
}

initEmptyOrb();

/* ------------------------------------------------------------------ */
/* Icons                                                               */
/* ------------------------------------------------------------------ */

const ICONS = {
  redo:
    '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M13 3v4H9"/><path d="M12.6 7A5 5 0 1 1 8 3"/></svg>',
  copy:
    '<svg viewBox="0 0 16 16" aria-hidden="true"><rect x="5.25" y="5.25" width="8.25" height="9" rx="1.5"/><path d="M10.75 5.25V4A1.5 1.5 0 0 0 9.25 2.5h-5A1.5 1.5 0 0 0 2.75 4v7a1.5 1.5 0 0 0 1.5 1.5h1"/></svg>',
  details:
    '<svg viewBox="0 0 16 16" aria-hidden="true"><circle cx="8" cy="8" r="5.75"/><path d="M8 7.2v3.8"/><circle cx="8" cy="5.2" r="0.85" fill="currentColor" stroke="none"/></svg>',
  edit:
    '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M10.9 2.8l2.3 2.3L5 13.3l-3 .7.7-3 8.2-8.2z"/><path d="M9.7 4l2.3 2.3"/></svg>',
  check:
    '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3.5 8.5l3 3 6-7"/></svg>',
  file:
    '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M4 1.75h5l3 3v9.5H4z"/><path d="M9 1.75v3.25h3"/></svg>',
};

/* ------------------------------------------------------------------ */
/* Markdown pipeline                                                   */
/* ------------------------------------------------------------------ */

const md = new MarkdownIt({
  html: false,
  linkify: true,
  breaks: true,
  typographer: false,
});

md.use(footnote);
md.use(taskLists, { enabled: false });
md.use(texmath, {
  engine: katex,
  delimiters: ["dollars", "brackets"],
  katexOptions: {
    throwOnError: true,
    strict: "ignore",
    trust: false,
    output: "html",
  },
});

// On a LaTeX error, show the source instead of a red KaTeX error box.
const katexRender = texmath.render;
texmath.render = (tex, displayMode, options) => {
  try {
    return katexRender(tex, displayMode, options);
  } catch (_err) {
    return `<code class="math-error">${escapeHtml(tex)}</code>`;
  }
};

md.renderer.rules.table_open = () => '<div class="table-wrap"><table>';
md.renderer.rules.table_close = () => "</table></div>";

md.renderer.rules.link_open = (tokens, idx, options, _env, self) => {
  tokens[idx].attrSet("rel", "noopener noreferrer");
  return self.renderToken(tokens, idx, options);
};

md.renderer.rules.fence = (tokens, idx) => {
  const token = tokens[idx];
  const info = (token.info || "").trim();
  const lang = info.split(/\s+/)[0].toLowerCase();
  let highlighted;

  if (lang && hljs.getLanguage(lang)) {
    try {
      highlighted = hljs.highlight(token.content, {
        language: lang,
        ignoreIllegals: true,
      }).value;
    } catch (_err) {
      highlighted = escapeHtml(token.content);
    }
  } else {
    highlighted = escapeHtml(token.content);
  }

  const label = lang ? escapeHtml(lang) : "text";
  return (
    '<div class="code-block">' +
    '<div class="code-head">' +
    `<span class="code-lang">${label}</span>` +
    '<button class="copy-code" type="button">Copy</button>' +
    "</div>" +
    `<pre class="hljs"><code>${highlighted}</code></pre>` +
    "</div>"
  );
};

function escapeHtml(text) {
  return String(text)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#039;");
}

function renderInto(body, source) {
  const selection = captureSelection(body);
  const scrollTop = body.scrollTop;
  body.innerHTML = DOMPurify.sanitize(md.render(source));
  if (body.scrollTop !== scrollTop) body.scrollTop = scrollTop;
  restoreSelection(selection, body);
}

// Streaming replaces a body's innerHTML on every animation tick. Keep any
// active selection inside that body alive by recording its endpoints as text
// offsets from the start of the container, then mapping them back afterwards.
function textOffsetAt(container, node, offset) {
  const range = document.createRange();
  range.setStart(container, 0);
  range.setEnd(node, offset);
  return range.toString().length;
}

function locateTextOffset(container, target) {
  const walker = document.createTreeWalker(container, NodeFilter.SHOW_TEXT);
  let remaining = Math.max(0, target);
  let last = null;
  let node = walker.nextNode();
  while (node) {
    const length = node.nodeValue ? node.nodeValue.length : 0;
    if (remaining <= length) return { node, offset: remaining };
    remaining -= length;
    last = node;
    node = walker.nextNode();
  }
  if (last) return { node: last, offset: last.nodeValue.length };
  return { node: container, offset: container.childNodes.length };
}

function captureSelection(container) {
  const selection = window.getSelection();
  if (!selection || selection.rangeCount === 0 || selection.isCollapsed) {
    return null;
  }
  const { anchorNode, anchorOffset, focusNode, focusOffset } = selection;
  if (!anchorNode || !focusNode) return null;

  const capturePoint = (node, offset) => {
    if (node === container || container.contains(node)) {
      return { local: true, offset: textOffsetAt(container, node, offset) };
    }
    return { local: false, node, offset };
  };
  const anchor = capturePoint(anchorNode, anchorOffset);
  const focus = capturePoint(focusNode, focusOffset);
  if (!anchor.local && !focus.local) return null;
  return { anchor, focus };
}

function restoreSelection(saved, container) {
  if (!saved) return;
  const resolve = (point) =>
    point.local
      ? locateTextOffset(container, point.offset)
      : { node: point.node, offset: point.offset };
  const anchor = resolve(saved.anchor);
  const focus = resolve(saved.focus);
  if (!anchor.node.isConnected || !focus.node.isConnected) return;
  const selection = window.getSelection();
  if (!selection) return;
  try {
    selection.setBaseAndExtent(
      anchor.node,
      anchor.offset,
      focus.node,
      focus.offset,
    );
  } catch (_err) {
    // A structure change (for example an unfinished code fence) can move an
    // endpoint out of range; dropping the selection is preferable to throwing.
  }
}

/* ------------------------------------------------------------------ */
/* Scrolling                                                           */
/* ------------------------------------------------------------------ */

function isNearBottom(el = viewport) {
  return el.scrollHeight - el.scrollTop - el.clientHeight < 140;
}

function isAtBottom(el, tolerance = 2) {
  return el.scrollHeight - el.scrollTop - el.clientHeight <= tolerance;
}

function scrollToBottom(el = viewport) {
  el.scrollTop = el.scrollHeight;
}

// Jump to one message by its conversation index and briefly highlight it.
function scrollToMessage(index) {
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

function ensureLog() {
  const empty = document.getElementById("empty");
  if (empty) empty.remove();
  // The empty state's orb leaves with the heading; hand the WebGL context
  // back so the streaming answer (or nothing) takes over.
  if (emptyOrb && activeOrb === emptyOrb) deactivateOrb();
}

function addMessage(role, className) {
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

function iconButton(name, label, onClick) {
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

function addUserActions(article) {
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
function updateEditButtons() {
  const users = [...messages.querySelectorAll(".msg.user")];
  const latest = users[users.length - 1] || null;
  for (const article of users) {
    const actions = article.querySelector(".msg-actions");
    if (!actions) continue;
    const existing = actions.querySelector(".action-edit");
    const canEdit = !editing && article === latest;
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

function addAssistantActions(article, index) {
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
function updateDetailsAction(article) {
  const column = article.querySelector(".msg-column") || article;
  const actions = column.querySelector(":scope > .msg-actions");
  if (!actions) return;
  const existing = actions.querySelector(".action-details");
  const metrics = metricsByArticle.get(article);
  if (!metrics) {
    if (existing) existing.remove();
    return;
  }
  const button = existing || document.createElement("button");
  if (!existing) {
    button.type = "button";
    button.className = "msg-action action-details";
    button.dataset.feedback = "info";
    button.innerHTML = ICONS.details;
    button.addEventListener("click", (event) => event.preventDefault());
    actions.appendChild(button);
  }
  const tooltip = metricsTooltip(metrics);
  button.title = tooltip;
  button.setAttribute("aria-label", tooltip);
}

/* ------------------------------------------------------------------ */
/* Response footer                                                     */
/* ------------------------------------------------------------------ */

function formatCount(value) {
  const number = Number(value);
  if (value == null || !Number.isFinite(number)) return "—";
  return number.toLocaleString("en-US");
}

function formatSeconds(value) {
  const number = Number(value);
  if (value == null || !Number.isFinite(number)) return "—";
  return `${number.toFixed(2)} s`;
}

function formatSpeed(value) {
  const number = Number(value);
  if (value == null || !Number.isFinite(number)) return "—";
  return `${Math.round(number)} tokens/s`;
}

function metricsSummary(metrics) {
  const parts = [];
  if (responseDisplay.generation && metrics.generation != null) {
    parts.push(`Generated in ${formatSeconds(metrics.generation)}`);
  }
  if (responseDisplay.firstToken && metrics.firstToken != null) {
    parts.push(`First token ${formatSeconds(metrics.firstToken)}`);
  }
  if (responseDisplay.speed && metrics.speed != null) {
    parts.push(formatSpeed(metrics.speed));
  }
  return parts.join(" · ");
}

function metricsTooltip(metrics) {
  return [
    `Input tokens: ${formatCount(metrics.input)}`,
    `Output tokens: ${formatCount(metrics.output)}`,
    `Total tokens: ${formatCount(metrics.total)}`,
    `Generation time: ${formatSeconds(metrics.generation)}`,
    `Time to first token: ${formatSeconds(metrics.firstToken)}`,
    `Generation speed: ${formatSpeed(metrics.speed)}`,
    `Prompt speed: ${formatSpeed(metrics.promptSpeed)}`,
    `Model load: ${formatSeconds(metrics.load)}`,
  ].join("\n");
}

// The footer under an answer holds the optional timing line, aligned to the
// trailing edge. The full details live on the icon beside Copy.
function renderResponseFooter(article) {
  const column = article.querySelector(".msg-column") || article;
  const existing = column.querySelector(":scope > .msg-foot");
  if (existing) existing.remove();
  updateDetailsAction(article);
  const metrics = metricsByArticle.get(article);
  if (!metrics) return;

  const summary = metricsSummary(metrics);
  if (!summary) return;

  const foot = document.createElement("div");
  foot.className = "msg-foot";

  const meta = document.createElement("span");
  meta.className = "msg-meta";
  meta.textContent = summary;

  foot.append(meta);
  column.appendChild(foot);
}

function setResponseMetrics(payload) {
  if (!payload || !Number.isFinite(Number(payload.index))) return;
  const index = Number(payload.index);
  const article = [...messages.querySelectorAll(".msg.assistant")].find(
    (candidate) => Number(candidate.dataset.index) === index,
  );
  if (!article) return;
  metricsByArticle.set(article, {
    input: payload.input,
    output: payload.output,
    total: payload.total,
    generation: payload.generation,
    firstToken: payload.firstToken,
    speed: payload.speed,
    promptSpeed: payload.promptSpeed,
    load: payload.load,
  });
  renderResponseFooter(article);
}

function setResponseDisplay(payload) {
  if (!payload) return;
  responseDisplay.generation = payload.generation !== false;
  responseDisplay.firstToken = payload.firstToken !== false;
  responseDisplay.speed = payload.speed !== false;
  for (const article of messages.querySelectorAll(".msg.assistant")) {
    if (metricsByArticle.has(article)) renderResponseFooter(article);
  }
}

function redoButton() {
  return iconButton("redo", "Regenerate response", () => {
    sendToHost({ type: "action", action: "redo" });
  });
}

// Redo is only offered under the last message in the log, and never while the
// answer is still streaming.
function updateRedoButtons() {
  const articles = [...messages.querySelectorAll(".msg")];
  const last = articles[articles.length - 1];
  for (const article of articles) {
    if (!article.classList.contains("assistant")) continue;
    const actions = article.querySelector(".msg-actions");
    if (!actions) continue;
    const existing = actions.querySelector(".action-redo");
    const canRedo =
      article === last && !article.classList.contains("streaming") && !editing;
    if (canRedo && !existing) {
      actions.prepend(redoButton());
    } else if (!canRedo && existing) {
      existing.remove();
    }
  }
}

function addUser(text, images, files, index) {
  const { article, body, bubble } = addMessage("user");
  const resolved = Number.isFinite(index) ? index : nextIndex;
  nextIndex = Math.max(nextIndex, resolved + 1);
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

function addError(text) {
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

function beginAssistant(index) {
  if (assistant) finishAssistant();
  const { article, body, column, orb } = addMessage("assistant");
  const resolved = Number.isFinite(index) ? index : nextIndex;
  nextIndex = Math.max(nextIndex, resolved + 1);
  article.dataset.index = resolved;
  article.classList.add("streaming");
  addAssistantActions(article, article.dataset.index);
  assistant = {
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
  if (!assistant || assistant.orbState === state) return;
  assistant.orbState = state;
  assistant.orb.setState(state);
}

function ensureThinking() {
  if (!assistant || assistant.thinkingEl) return;
  const details = document.createElement("details");
  details.className = "thinking";
  details.open = false;

  const summary = document.createElement("summary");
  summary.textContent = "Thinking…";

  const body = document.createElement("div");
  body.className = "thinking-body markdown-body";

  details.append(summary, body);
  assistant.column.insertBefore(details, assistant.body);

  assistant.thinkingEl = details;
  assistant.thinkingBody = body;
  assistant.thinkingSummary = summary;
  assistant.thinkingStartedAt = performance.now();
  assistant.thinkingFollow = true;

  // Follow the live tail only while the reader stays at the bottom. Scrolling
  // up turns follow off; scrolling back to the very bottom turns it on again.
  body.addEventListener(
    "scroll",
    () => {
      if (
        !assistant ||
        assistant.thinkingBody !== body ||
        !assistant.thinkingEl ||
        !assistant.thinkingEl.open
      ) {
        return;
      }
      assistant.thinkingFollow = isAtBottom(body);
    },
    { passive: true },
  );
  body.addEventListener(
    "wheel",
    (event) => {
      if (!assistant || assistant.thinkingBody !== body) return;
      if (event.deltaY < 0 && body.scrollHeight > body.clientHeight + 1) {
        assistant.thinkingFollow = false;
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
      !assistant ||
      assistant.thinkingEl !== details ||
      assistant.thinkingDone
    ) {
      return;
    }
    assistant.thinkingFollow = true;
    scrollToBottom(body);
  });
}

function appendThinking(text) {
  if (!assistant) beginAssistant();
  setAssistantOrbState("thinking");
  ensureThinking();
  assistant.thinkingSource += text;
  scheduleRender();
}

function finishThinking() {
  if (!assistant || !assistant.thinkingEl || assistant.thinkingDone) return;
  if (selectionPointerDown) {
    assistant.pendingFinishThinking = true;
    return;
  }
  assistant.pendingFinishThinking = false;
  assistant.thinkingDone = true;
  renderInto(assistant.thinkingBody, assistant.thinkingSource);
  const seconds = Math.max(
    1,
    Math.round((performance.now() - assistant.thinkingStartedAt) / 1000),
  );
  assistant.thinkingSummary.textContent = `Thought for ${seconds}s`;
  assistant.thinkingEl.open = false;
}

function renderAssistant() {
  if (!assistant) return;
  if (selectionPointerDown) {
    deferredRender = true;
    return;
  }
  const atBottom = isNearBottom();
  // The thinking block is its own scroll container, so it sticks to its
  // bottom independently of the main viewport: scrolling up inside the
  // block pauses follow, scrolling back down to the bottom resumes it.
  const thinking =
    assistant.thinkingEl && !assistant.thinkingDone
      ? assistant.thinkingBody
      : null;
  // Stickiness only applies while open (a closed block measures 0x0);
  // the body is still re-rendered while closed so opening shows it fresh.
  const thinkingFollow =
    thinking && assistant.thinkingEl.open && assistant.thinkingFollow;
  renderInto(assistant.body, assistant.source);
  if (thinking) {
    renderInto(thinking, assistant.thinkingSource);
    if (thinkingFollow) scrollToBottom(thinking);
  }
  sourceByMessage.set(assistant.article, assistant.source);
  if (atBottom) scrollToBottom();
}

function scheduleRender() {
  if (selectionPointerDown) {
    deferredRender = true;
    return;
  }
  if (renderTimer) return;
  const now = performance.now();
  const wait = Math.max(0, 50 - (now - lastRenderAt));
  renderTimer = window.setTimeout(() => {
    renderTimer = 0;
    lastRenderAt = performance.now();
    renderAssistant();
  }, wait);
}

function flushRender() {
  if (renderTimer) {
    window.clearTimeout(renderTimer);
    renderTimer = 0;
  }
  lastRenderAt = performance.now();
  renderAssistant();
}

function appendDelta(text) {
  if (!assistant) beginAssistant();
  if (assistant.thinkingEl && !assistant.thinkingDone) finishThinking();
  setAssistantOrbState("speaking");
  assistant.source += text;
  scheduleRender();
}

function setAssistant(text) {
  if (!assistant) beginAssistant();
  assistant.source = text;
  scheduleRender();
}

function finishAssistant() {
  if (!assistant) return;
  if (selectionPointerDown) {
    assistant.finishRequested = true;
    return;
  }
  if (assistant.thinkingEl && !assistant.thinkingDone) finishThinking();
  flushRender();
  assistant.article.classList.remove("streaming");
  const empty =
    assistant.source.trim() === "" && assistant.thinkingSource.trim() === "";
  const article = assistant.article;
  const orb = assistant.orb;
  assistant = null;
  if (empty) {
    article.remove();
    if (activeOrb === orb) deactivateOrb();
  } else if (activeOrb === orb) {
    // Let the orb settle back to idle, then release the WebGL context; the
    // static CSS sphere looks the same at rest.
    window.setTimeout(() => {
      if (activeOrb === orb) deactivateOrb();
    }, 1600);
  }
  refreshOrbStates();
  updateRedoButtons();
}

function reset() {
  if (renderTimer) {
    window.clearTimeout(renderTimer);
    renderTimer = 0;
  }
  deferredRender = false;
  deactivateOrb();
  assistant = null;
  editing = false;
  nextIndex = 0;
  messages.replaceChildren(emptyState);
  // A fresh chat shows the empty state's orb again, in whatever state the
  // composer is currently in. If history filled in right after this, the
  // first message deactivates it before its scene ever attaches.
  if (emptyOrb) {
    emptyOrb.setState(composerState);
    activateOrb(emptyOrb);
  }
}

/* ------------------------------------------------------------------ */
/* Selection during streaming                                          */
/* ------------------------------------------------------------------ */

// Replacing a markdown body while the reader is dragging a selection upsets
// the browser's drag anchor. Hold streamed re-renders until the pointer is
// released, then render once and restore the finished selection.
let selectionPointerDown = false;
let deferredRender = false;
let deferredTimer = 0;

function releaseSelectionPointer() {
  if (!selectionPointerDown) return;
  selectionPointerDown = false;
  if (deferredTimer) window.clearTimeout(deferredTimer);
  // Let WebKit finish applying the final selection from the pointer release
  // before rebuilding the DOM and restoring it.
  deferredTimer = window.setTimeout(() => {
    deferredTimer = 0;
    if (selectionPointerDown) return;
    if (!assistant) {
      deferredRender = false;
      return;
    }
    if (assistant.finishRequested) {
      deferredRender = false;
      finishAssistant();
      return;
    }
    if (assistant.pendingFinishThinking) finishThinking();
    if (deferredRender) {
      deferredRender = false;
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
    selectionPointerDown = true;
  },
  true,
);
document.addEventListener("pointerup", releaseSelectionPointer, true);
document.addEventListener("pointercancel", releaseSelectionPointer, true);
window.addEventListener("blur", releaseSelectionPointer);

/* ------------------------------------------------------------------ */
/* Clipboard                                                           */
/* ------------------------------------------------------------------ */

function sendToHost(payload) {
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

function copyText(text, button) {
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

function setEditing(value) {
  editing = Boolean(value);
  updateEditButtons();
  updateRedoButtons();
}

function setTheme(theme) {
  if (theme === "dark" || theme === "light") {
    document.documentElement.dataset.theme = theme;
  } else {
    delete document.documentElement.dataset.theme;
  }
}

function setFont(family, size) {
  if (family) document.documentElement.style.setProperty("--font-ui", family);
  if (size && Number.isFinite(size) && size > 0) {
    document.documentElement.style.setProperty("--font-size", `${size}px`);
  }
}

window.maimakterion = {
  reset,
  addUser,
  addError,
  beginAssistant,
  appendDelta,
  appendThinking,
  finishThinking,
  setAssistant,
  finishAssistant,
  setResponseMetrics,
  setResponseDisplay,
  setComposerState,
  setEditing,
  scrollToMessage,
  setTheme,
  setFont,
};

window.maimakterion.ready = true;
