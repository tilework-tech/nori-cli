# Nori CLI

Nori gives Claude Code, Codex, and other coding agents the same terminal
interface for chat, approvals, and saved sessions.

<!-- Launch banner (temporary): remove about two weeks after it lands. -->
<p align="center">
  <a href="https://www.youtube.com/watch?v=tzGt535tEGQ"><img src="https://i.ytimg.com/vi/tzGt535tEGQ/maxresdefault.jpg" width="480" alt="Launch film poster: three retro monitors running Nori above a glowing npm i -g @noriagentic/cli"><br>▶ Watch the Nori CLI 1.0 launch film (1 min, YouTube)</a>
</p>
<!-- End launch banner -->

```sh
npm i -g @noriagentic/cli
```

Run `nori` in your project folder. On first launch, choose an agent, sign in,
and decide how much it can do without asking.

<img src="https://raw.githubusercontent.com/tilework-tech/nori-cli/dcdbb70add9862f5f562e90d8bd0a446ca9833d6/assets/nori-chat.gif"
  alt="In a sample Nori chat in a nori-cli checkout, a developer asks a demo agent to rewrite the project in Rust. The agent reads nori-rs/Cargo.toml and declines because the project is already a workspace of 36 Rust crates. While it works, the developer queues a follow-up asking what the JavaScript is for. Nori sends it next, and the agent reads nori-cli/bin/nori.js and explains that it is the npm launcher that starts the prebuilt binary.">

## Supported agents

Nori starts Claude Code, Codex, Antigravity, Grok Build, OpenCode, Cursor
Agent, Hermes Agent, Pi, or any agent that speaks the
[Agent Client Protocol](https://agentclientprotocol.com) (ACP). Each agent
keeps its own tools, models, and sign-in.
[See which parts of ACP Nori supports](https://github.com/tilework-tech/nori-cli/blob/main/docs/acp-support.md).

## Requirements

Nori runs on macOS and Linux with Node.js 16 or later, or Bun.

For a preview, run `npm i -g @noriagentic/cli@next`.

The in-app updater keeps your package name and package manager. If you
installed `@noriagentic/cli@0.31.0`, run `npm i -g @noriagentic/cli@latest`
once (or `bun install -g @noriagentic/cli@latest` with Bun) to get the new updater.

The legacy package `nori-ai-cli` still works. Both packages provide the same
`nori` command, so uninstall one before switching to the other.

## Learn more

- [Commands and flags](https://github.com/tilework-tech/nori-cli/blob/main/docs/commands.md)
- [Roadmap](https://github.com/tilework-tech/nori-cli/blob/main/ROADMAP.md) – what has shipped and what comes next
- [Contributing](https://github.com/tilework-tech/nori-cli/blob/main/CONTRIBUTING.md) – how to request features and report bugs
- [Repository guide](https://github.com/tilework-tech/nori-cli/blob/main/AGENTS.md) – how this repo works, for people and coding agents

Nori is licensed under [Apache-2.0](https://github.com/tilework-tech/nori-cli/blob/main/LICENSE).

[![CI](https://github.com/tilework-tech/nori-cli/actions/workflows/rust-ci.yml/badge.svg?branch=main)](https://github.com/tilework-tech/nori-cli/actions/workflows/rust-ci.yml)
[![npm version](https://img.shields.io/npm/v/@noriagentic/cli)](https://www.npmjs.com/package/@noriagentic/cli)
[![License](https://img.shields.io/npm/l/@noriagentic/cli)](https://github.com/tilework-tech/nori-cli/blob/main/LICENSE)
