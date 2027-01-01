<p align="center">
  <img src="data/io.github.chi1180.Maimakterion.svg" alt="Maimakterion icon" />
</p>

# Maimakterion

A local GNOME chat client for [Ollama](https://ollama.com/), built with GTK4/libadwaita and Rust.

Maimakterion keeps conversations on your machine: nothing is sent anywhere except your local Ollama instance. It renders Markdown, math and code in a WebKitGTK view, supports image and text attachments, and can search the full history of your conversations semantically.

## Screenshots

| | |
|---|---|
| ![Main chat](docs/screenshots/chat-rich.png) | ![Sidebar](docs/screenshots/sidebar.png) |
| _Rich message rendering: tables, task lists, KaTeX math, highlighted code_ | _Sidebar: pinned-first ordering, unread badge, title search, row menu_ |
| ![Attachments](docs/screenshots/attachments.png) | ![Search](docs/screenshots/search.png) |
| _Image and text attachments with previews_ | _Semantic search over all conversations (`Ctrl+Shift+F`)_ |
| ![Settings](docs/screenshots/settings.png) | |
| _Settings (`Ctrl+,`): Ollama URL, default model, `num_ctx`_ | |

## Features

**Chat**

- Talk to any model served by your local Ollama instance (`/api/tags`, `/api/chat`, `/api/show`, `/api/embed`)
- Streaming responses with stop and regenerate; per-message redo, copy, edit prompt, and performance details
- Per-conversation model selection and thinking on/off (gated by the model's capabilities)
- Context usage meter in the status bar

**Rendering**

- Markdown with GFM tables, task lists and footnotes
- KaTeX math (inline and display)
- Syntax-highlighted code with copy buttons

**Conversations**

- History stored as plain JSON on disk — easy to back up or diff
- Sidebar with rename, delete, pin, title search and pinned-first ordering
- `Ctrl+N` for a new conversation; unread badges for answers that finish in the background

**Attachments**

- Paste (`Ctrl+V`), drag & drop, or pick image and UTF-8 text files
- Image attachments require a model with the `vision` capability; text files are inlined into the prompt
- Attachments are stored per conversation and replayed with the history

**Semantic search**

- Hybrid search over every conversation: vector similarity (`sqlite-vec`) combined with full-text search (FTS5)
- Embeddings from `nomic-embed-text`; background indexing; `Ctrl+Shift+F` to search

**GNOME-native UI**

- GTK4/libadwaita throughout; settings in `Ctrl+,` (Ollama URL, default model, `num_ctx`)

## Requirements

- Linux with GTK4/libadwaita and WebKitGTK 6 development libraries
- Rust toolchain
- A running Ollama instance (default: `http://127.0.0.1:11434`)
- Node.js only if you want to rebuild the renderer bundle (`assets/` is committed)

For semantic search, install the embedding model:

```sh
ollama pull nomic-embed-text
```

## Build and run

```sh
cargo run
```

Release build:

```sh
cargo build --release
```

### Flatpak

The Flatpak manifest is in
[`flatpak/io.github.chi1180.Maimakterion.yml`](flatpak/io.github.chi1180.Maimakterion.yml).
It uses the GNOME runtime and SDK and vendors the Rust crates for offline
builds.

Install the builder and the Rust SDK extension matching the GNOME SDK's
Freedesktop base (GNOME 51 uses Freedesktop 26.08):

```sh
flatpak install flathub org.flatpak.Builder org.freedesktop.Sdk.Extension.rust-stable//26.08
flatpak run org.flatpak.Builder --user --install --force-clean build-dir \
  flatpak/io.github.chi1180.Maimakterion.yml
flatpak run io.github.chi1180.Maimakterion
```

If `flatpak-builder` is installed on the host, it can be invoked directly with
the same `--user --install --force-clean` options.

Pushing a version tag (for example `v0.1.0`) runs the Flatpak workflow and
attaches the built `.flatpak` bundle to a GitHub release. Install a downloaded
bundle with:

```sh
flatpak install --user ./Maimakterion-0.1.0-x86_64.flatpak
```

## Renderer bundle

The message log is rendered by a small JS bundle in `renderer/`. Generated assets are committed to `assets/`, so normal Rust builds do not need Node.

To rebuild the bundle:

```sh
cd renderer
npm install
npm run build
```

To preview the renderer corpus:

```sh
MAIMAKTERION_DEMO=1 cargo run
```

## Data locations

- Settings: `$XDG_CONFIG_HOME/maimakterion/settings.json`
- Conversations: `$XDG_DATA_HOME/maimakterion/conversations/`
- Attachments: `$XDG_DATA_HOME/maimakterion/conversations/attachments/<conversation-id>/`
- Search index: `$XDG_DATA_HOME/maimakterion/search.db`

## Architecture (for developers)

The app is a single Rust binary. The message log is the only non-native part:

```
src/
  main.rs        entry point, tokio runtime
  app.rs         wiring: Ollama client, store, search index, window
  ollama.rs      HTTP client for the Ollama API (streaming chat, embed)
  store.rs       conversation model + JSON on-disk storage
  search.rs      sqlite-vec + FTS5 hybrid index, background indexing
  attachments.rs image/text attachment storage and replay
  settings.rs    settings persistence ($XDG_CONFIG_HOME)
  metrics.rs     token counts and timings per answer
  formatting.rs  helpers for display text
  renderer.rs    WebKit view hosting the message log
  assets.rs      embedded renderer bundle (app:// assets)
  ui/            GTK4/libadwaita widgets: window, sidebar, chat,
                 composer, dialogs, context menu, styling
renderer/        JS bundle (marked, KaTeX, highlight.js, DOMPurify)
                 built by build.mjs; output committed to assets/
```

- **Streaming path**: `reqwest` streams NDJSON from Ollama on a tokio task and
  forwards deltas over an `async-channel` into the GTK main loop.
- **Renderer**: the message log is HTML generated on the Rust side and rendered
  in WebKitGTK from embedded `app://` assets under a strict CSP; model output is
  sanitized with DOMPurify in the page. Generated assets are committed, so
  `cargo build` does not need Node.
- **Storage**: one JSON file per conversation; attachments live next to them in
  `attachments/<conversation-id>/`. Thinking text is deliberately never stored.
- **Search pipeline**: text-splitter chunks prompts and answers → Ollama
  `/api/embed` → rows in `search.db` (sqlite-vec vectors + FTS5); queries run
  both halves and merge results.
- Run tests with `cargo test` (store, settings, search).

## License

GPL-3.0-or-later. See [LICENSE](LICENSE).

## Status

Active personal project. See `PLAN.md` for implementation status and remaining work.
