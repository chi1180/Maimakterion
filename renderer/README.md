# Renderer

The conversation log is a WebKitGTK WebView. Markdown, math and code are
rendered by a small JavaScript bundle built from this directory:

- `markdown-it` (GFM tables, task lists, footnotes)
- `markdown-it-texmath` + KaTeX (`$…$`, `$$…$$`, `\(…\)`, `\[…\]`)
- `highlight.js` for syntax highlighting
- `DOMPurify` for sanitising model output

The query is bundled with esbuild and emitted to `../assets`, which `build.rs`
embeds into the binary and serves over the `app://` scheme. The page runs with a
CSP that blocks all network access.

## Build

```sh
cd renderer
npm install
npm run build
cargo build
```

`assets/` is committed so `cargo build` works without Node.

## Check the renderer

Run the app with a corpus that exercises the pipeline:

```sh
MAIMAKTERION_DEMO=1 cargo run
```

The corpus lives in `demo.md`.
