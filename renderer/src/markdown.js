import MarkdownIt from "markdown-it";
import footnote from "markdown-it-footnote";
import taskLists from "markdown-it-task-lists";
import texmath from "markdown-it-texmath";
import katex from "katex";
import hljs from "highlight.js/lib/common";
import DOMPurify from "dompurify";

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

export function renderInto(body, source) {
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
