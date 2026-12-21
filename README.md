# Maimakterion

A local GNOME chat client for [Ollama](https://ollama.com/), built with GTK4/libadwaita and Rust.

Maimakterion keeps conversations on your machine, renders Markdown/math/code in a WebKitGTK view, and supports image/text attachments, semantic search over chat history, and per-conversation model/thinking settings.

## Features

- Local chat with models served by Ollama (`/api/tags`, `/api/chat`, `/api/show`, `/api/embed`)
- Streaming responses with stop/regenerate
- Conversation history stored as JSON on disk
- Image and UTF-8 text attachments (vision models required for images)
- Markdown, GFM tables/task lists/footnotes, KaTeX math, syntax-highlighted code
- Semantic search over conversations using SQLite + `sqlite-vec` + FTS5 (`nomic-embed-text`)
- GNOME-native UI (GTK4/libadwaita)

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

## Development notes

- Run tests: `cargo test`
- The renderer page is served from embedded `app://` assets and uses a strict CSP.
- UI visual verification should be done manually in the running app.

## Status

Active personal project. See `PLAN.md` for implementation status and remaining work.
