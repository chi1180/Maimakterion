# Screenshot checklist

Take these screenshots with the demo data installed (`./install.sh`, then
restart the app). Save them into `docs/screenshots/` with exactly these file
names; the README references them.

| # | File name | View | What to show |
|---|---|---|---|
| 1 | `chat-rich.png` | Main chat | The pinned "Markdown, math and code rendering" conversation: GFM table, task list, KaTeX inline + display math, highlighted Rust code block |
| 2 | `sidebar.png` | Left panel | Sidebar with the pinned conversation on top, the unread "Weekly planning" row, title-search box, and the row context menu open on one conversation |
| 3 | `attachments.png` | Composer + log | The "Image and text attachments" conversation: image thumbnail in the message log and attached-file chips in the composer |
| 4 | `search.png` | Search dialog | `Ctrl+Shift+F` semantic search with results (needs `nomic-embed-text` pulled and indexing finished) |
| 5 | `settings.png` | Settings page | `Ctrl+,` — Ollama URL, default model, `num_ctx` |
| 6 | `metrics.png` | Optional | Message Details tooltip showing token counts / timings for the assistant answer |

Notes:

- Install the demo data with the app **closed**, then start the app.
- For screenshot 4, run `ollama pull nomic-embed-text` first and wait for
  background indexing to finish.
- After taking screenshots, clean up with `./remove.sh` (real conversations
  are untouched — demo files are prefixed `demo-`).