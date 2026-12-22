# Murmuria

A local-first studio for AI agent teams. You talk to one assistant; behind it, a team of agents
plans, builds, reviews and fixes the work until it passes, picking for each job the model that fits
best by quality, cost and what your PC can run.

> Named after starling murmurations: thousands of birds that move as one while each only watches
> its nearest neighbours.

## What it does

- **One voice.** You only talk to your project lead, in your own words. The lead turns that into
  tasks for the team without dropping any detail you gave, and tells you in plain language when
  something is ready, stuck or waiting for you.
- **Any provider, local or remote.** Claude (through the Claude Code CLI), OpenAI, Grok, Gemini,
  OpenRouter, DeepSeek, Mistral, Groq, and local models through llama.cpp, Ollama or LM Studio.
- **Skills that work for every model.** Claude Code plugins and skill libraries are indexed once
  and handed to any model, trimmed to what fits in its context window.
- **Failure detection.** Refusals, half-done work, loops, repeated answers and stuck calls are
  caught and rerouted instead of burning review rounds.
- **Images and video** through ComfyUI.
- **Resource aware.** Pauses local models when you are gaming or the PC is busy, and frees VRAM. A panic
  button freezes everything Murmuria started.
- **Usage caps** per project and globally, so agents never spend more of a subscription than you allow.
- **Repositories per project,** with a different account per project if you need it.

## Stack

Murmuria is written in **Rust** (core, guardian on Tauri 2, media service, secrets lookout) and **TypeScript** (React
interface), for Windows, macOS and Linux (Debian stable first).

## Build from source

Requires [rustup](https://rustup.rs) (the Rust version is pinned in `rust-toolchain.toml`) and Node 26 with pnpm.

```sh
cargo build --workspace --release
pnpm -C ui install
pnpm -C ui build
```

Install the secrets lookout as Git hooks, so no commit or push can leak a credential or local data:

```sh
cargo run --release -p murmuria-lookout -- --install .
```

| Piece | Folder | Check it with |
|---|---|---|
| Core, guardian, platform, API types, lookout, media | `crates/` (Cargo) | `cargo fmt --all --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` |
| Interface | `ui/` (pnpm) | `pnpm install`, `pnpm lint`, `pnpm test` |

## Privacy

Nothing local is ever committed: settings, paths, sessions, keys and user data live in the user's data folder or in
environment variables. The secrets lookout (`murmuria-lookout`) installs pre-commit and pre-push hooks that block any
commit or push containing credentials, personal paths, e-mail addresses or local data files. Every project with a
remote repository gets the same hooks automatically, and Murmuria never pushes: you do.

## Languages

The interface comes in Spanish and English. Other languages can be added with a file in the user's data folder.

## Status

Early development: it builds and passes its checks, but it does not run as Murmuria yet.
