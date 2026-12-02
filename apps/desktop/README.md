# Ensoniq File Manager (Tauri 2)

Dual-pane shell over `ensiq-core` — same operations as the `ensiq` CLI.

## Prerequisites

- Rust (`$HOME/.cargo/bin` on `PATH`)
- Node 20+
- macOS: Xcode CLI tools for linking the WebView

## Commands

```bash
cd apps/desktop
npm install
PATH=$HOME/.cargo/bin:$PATH npm run tauri dev   # interactive UI
```

From repo root:

```bash
PATH=$HOME/.cargo/bin:$PATH cargo check -p ensiq-desktop
```

Manual smoke steps: [SMOKE.md](./SMOKE.md).