# Maimakterion — Remaining Work

This file is the source of truth for what is still to be built. Scope decisions
recorded here override the older notes in `chat.md`.

## Current status

Done:

- WebKit message renderer (GFM tables/task lists/footnotes, KaTeX, highlight.js,
  copy buttons, `app://` assets, strict CSP, DOMPurify, external links)
- Streaming chat, stop, model dropdown, context usage label
- Thinking blocks and the capability-gated Think toggle
- Conversation persistence, sidebar list/load/new/rename/delete, per-conversation
  model and Think state
- Settings: Ollama URL, default model, `num_ctx` (`Ctrl+,`)
- `Ctrl+N` for a new conversation
- Sidebar row menus (download/pin/rename/delete), title search, pinned-first
  ordering
- Compact composer with a `+` menu, model/send controls and a status bar with a
  thinking chip and a clickable context meter
- Per-message actions: Redo, Copy, Edit prompt, Details (hover-only tooltip)
- Attachments: paste/drop/pick images and text files, previews, vision gating,
  per-conversation storage, replay
- Semantic search over every conversation: `sqlite-vec` + FTS5 hybrid index in
  `$XDG_DATA_HOME/maimakterion/search.db`, embedded with Ollama's
  `nomic-embed-text`, a `Ctrl+Shift+F` search dialog, background indexing, and
  a Rebuild action in Preferences
- Tests: `cargo test` (store + settings + search), renderer build checks

## Fixed scope decisions

- UI language is English; no gettext.
- Thinking on/off is per conversation; thinking text is never replayed.
- No system prompt and no `keep_alive` support.
- Out of scope: tools/MCP, web search, other providers, model pull/delete,
  audio, multiple simultaneous models, non-GNOME platforms.
- Search indexes text only: prompts, answers and inlined text-file bodies.
  Images are not embedded (the model is text-only) and thinking text is not
  indexed.
- Packaging comes last.
- Renderer/design performance work comes after feature implementation.

## Remaining milestones, in order

### M3 — Attachments (implemented, awaiting manual verification)

Goal: images and text files can be attached before sending, previewed, removed,
stored with the conversation, and replayed.

#### Images

- Sources: clipboard paste (`Ctrl+V` in the composer), drag & drop onto the
  composer, and a file picker button.
- Preview: thumbnail chips above the composer with a remove button.
- Capability: the model's `/api/show` capabilities report `vision`; images are
  rejected with a clear message when the selected model lacks it.
- Storage: original image bytes are saved under
  `$XDG_DATA_HOME/maimakterion/conversations/attachments/<conversation-id>/`.
  The JSON stores only the generated file name.
- Request: each user message that has images sends them as base64 in Ollama's
  `messages[].images` array.
- Display: images render as thumbnails inside the user's message in the
  WebView, served by the `app://bundle/attachment/<id>/<file>` route.
- Deleting a conversation removes its attachment directory.
- Clipboard textures are re-encoded as PNG; dropped/selected files keep their
  extension when GDK can decode them.
- Limit: 12 attachments per message, images up to 16 MiB.

#### Text files

- Sources: file picker and drag & drop.
- Must be valid UTF-8 and under 1 MiB; anything else is rejected with a message.
- Embedded into the outgoing prompt with the file name and a fenced block; the
  message shows only a chip with the file name, never its contents.
- The prompt body still lives in the stored message content, with the typed text
  and the file names kept alongside it for the log (`display`/`files`).

#### Composer state

- Pending attachments live in memory; New chat and loading another conversation
  clear them.
- Sending with attachments but no typed text is allowed (image-only messages).
- Pending images are saved only after the conversation exists (first send
  creates it).

#### Verification checklist

1. Paste an image with `Ctrl+V` → thumbnail chip appears; send → image shows in
   the log and reaches a vision model.
2. Drag a PNG and a `.txt` onto the composer → both become chips; the text file
   sent together with typed text.
3. Click the paperclip → pick several files → each becomes a chip; the remove
   button drops one.
4. Try a non-vision model with an image → clear error, nothing sent.
5. Restart, reopen the conversation → images and inlined text are restored.
6. Delete the conversation → its attachment directory is gone.

### M4 — Composer, sidebar and message actions (implemented, awaiting manual verification)

Goal: the chat surface behaves like a first-class client: per-conversation
management from the sidebar, a compact composer with a status bar, and per
message actions.

#### Sidebar

- Every row has a 3-dot menu on its trailing edge: Download as Markdown,
  Download as JSON, Pin/Unpin, Rename, Delete. The menu targets the row's
  conversation by id, so it works regardless of the current selection.
- A search button in the sidebar header toggles a search bar that filters rows
  by title only.
- Pinned conversations sort above the rest, then by most recent activity. A pin
  icon marks them and the subtitle reads `Pinned · N messages`.
- Rename and Delete share one dialog implementation with the header menu.
- Download writes the conversation to a user-chosen file: `to_markdown()` for
  Markdown and pretty-printed JSON for the serialized conversation.

#### Composer

- One horizontal row: `+` menu on the left, the growing message field in the
  centre, the model dropdown and the send/stop button on the right.
- The `+` menu holds "Add file…" and a stateful "Thinking mode" toggle.
- Pending attachments preview above the composer, unchanged from M3.
- The composer sits in an `AdwClamp` capped at the same 860px column the
  message log uses.

#### Status bar

- Sits below the composer: a "Thinking" chip that turns thinking off when
  clicked, a context meter (percentage plus a progress bar), and the keyboard
  hint. The chip keeps its slot while hidden so the bar never reflows.
- The context meter colours itself at 80% (warning) and 100% (error) and opens
  the Chat details panel with prompt/response token counts and the free budget.

#### Message actions

- Assistant messages: Redo (only under the last answer, never while streaming),
  Copy response, and a Details icon whose tooltip reports tokens and timings.
- User messages: Copy prompt, Edit prompt.
- Actions are icon buttons rendered by the WebView; clicks are forwarded to the
  host over the existing script-message channel as `RendererEvent`s.
- Edit prompt removes that message and everything after it, restores its images
  as pending attachments, and loads the text back into the composer.

#### Verification checklist

1. Row menu → Pin → the row moves to the top with a pin icon; Unpin restores
   the previous order.
2. Search → type part of a title → only matching rows remain; selecting one
   loads the correct conversation (not the filtered index).
3. Download as Markdown/JSON → the chosen file matches the conversation.
4. `+` → Thinking mode toggles the status chip; the chip turns it off again.
5. Send a message → the context bar fills; clicking it shows the token detail.
6. Hover the last answer → Redo appears; use it → the answer regenerates.
7. Copy prompt on a user message → clipboard matches the sent text.
8. Edit prompt on an earlier message → the log truncates, the text and images
   return to the composer.
9. Hover the Details icon on an answer → the tooltip reports tokens, timings
   and speed; clicking it opens no dialog.

### M4.5 — Semantic search (implemented, awaiting manual verification)

Goal: every conversation is searchable by meaning, not just by title, without
loading the whole corpus into memory.

- Index: `$XDG_DATA_HOME/maimakterion/search.db` (SQLite + `sqlite-vec` `vec0`
  table, 768-dim cosine, plus an FTS5 table for keyword matches).
- Embeddings: Ollama `/api/embed` with `nomic-embed-text:latest`, using the
  `search_document:` / `search_query:` task prefixes. Chunking by
  `text-splitter` at 400–1200 characters with 100 characters of overlap.
- What is indexed: user prompts, assistant answers, and the bodies of inlined
  text attachments. Image-only messages keep their attachment names findable.
- Incremental: only messages whose text changed are re-embedded (per-message
  hash), so appending a turn is cheap. Deleting a conversation drops its rows.
- Trigger: after each message is saved, at startup (reconcile), and on demand
  with Rebuild in Preferences. Indexing runs on a worker thread; a second,
  read-only connection serves searches so a rebuild never blocks them.
- Search UI: `Ctrl+Shift+F`, the header magnifier, or the hamburger menu opens
  a dialog; results are message-level with a snippet and jump to the message.
- Each result shows a 0–100 score: the cosine similarity between the query
  embedding and the stored chunk vector (identical text scores 100). Results
  found only by keyword get the same score, read from their stored vector.
- Errors (for example the model is not installed) are shown in the dialog.

#### Verification checklist

1. Install `nomic-embed-text`, restart, send a message → after a moment the
   Preferences "Search index" row reports the chunk count.
2. `Ctrl+Shift+F` → type a word from an earlier answer → the matching message
   appears with a snippet; activating it opens that conversation at that
   message.
3. Search a word that only appears inside an attached text file → it is found.
4. Without `nomic-embed-text`, searching shows a clear "ollama pull" message.
5. Edit an earlier prompt → the index drops the removed messages (they no
   longer appear in results).
6. Delete a conversation → its messages no longer appear in results.
7. Preferences → Rebuild → the row shows progress and a search still responds
   while it runs.

### M5 — Packaging and measurement (in progress)

Done:

- App name/ID: `Maimakterion` / `io.github.chi1180.Maimakterion`.
- `.desktop` entry and scalable icon in `data/`.
- Release profile: `lto = "thin"`, `codegen-units = 1`, `panic = "abort"`,
  `strip = true`.

Still to do:

- Choose and write the package recipe (PKGBUILD for local/AUR, Flatpak manifest,
  or both). This needs the public source URL, so it waits on that decision.
- Measure startup time and PSS; redefine the old 100 MB idle target because
  WebKitGTK runs a WebProcess.

### Renderer/design improvements (last)

- Re-parse only the trailing markdown block during streaming instead of the
  whole message.
- Skip rendering messages far outside the viewport in long conversations.
- Per-formula LaTeX source copy button (message-level copy already exists).
- Additional automated tests: NDJSON chunk parsing, context calculation.

### UI pass: preferences, details and sidebars

- Preferences: Usage/pricing section removed; new Appearance section toggles
  the timing line under each answer (generation time, first token, speed).
- Response details: the click-to-open dialog is gone; the same numbers live in
  the Details icon's tooltip and the right-panel Performance section.
- Responses: each answer gets a Details icon beside Copy (tooltip only, no
  dialog) plus an optional timing line right-aligned under the answer; metrics
  are pushed from `ChatDone`, stored with the assistant message, and restored
  when the conversation is reopened (answers saved before this have none and
  fall back to estimated token counts).
- Left sidebar: hide/show toggle in the main header, compact rows without
  message counts, square action button, and Pinned/Recent sections (Pinned
  collapsed by default, searchable). No second close button in the sidebar
  header; hovering the left window edge peeks the sidebar.
- Right sidebar: Chat details panel with tokens, performance, a stacked
  context graph, legend and recent-message log; the context chip opens and
  scrolls to it instead of showing a dialog, and clicking a log row scrolls the
  chat to that message. It opens and closes only from its header toggle (no edge
  peek, no close button inside the panel).
