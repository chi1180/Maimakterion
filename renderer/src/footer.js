import { messages, metricsByArticle, responseDisplay } from "./state.js";
import { ICONS } from "./icons.js";

export function updateDetailsAction(article) {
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
export function renderResponseFooter(article) {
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

export function setResponseMetrics(payload) {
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

export function setResponseDisplay(payload) {
  if (!payload) return;
  responseDisplay.generation = payload.generation !== false;
  responseDisplay.firstToken = payload.firstToken !== false;
  responseDisplay.speed = payload.speed !== false;
  for (const article of messages.querySelectorAll(".msg.assistant")) {
    if (metricsByArticle.has(article)) renderResponseFooter(article);
  }
}
