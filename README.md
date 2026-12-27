# Nori CLI

Nori CLI gives Claude Code, Codex, and other coding agents the same terminal
interface for chat, approvals, and saved sessions.

[Nori](https://noriagentic.com) is a cloud coding agent platform for teams.
Run agents from Slack, on a schedule, or through a webhook. Use `nori cloud`
to manage live sessions from your terminal.

Give [Jiro](https://jiro.bot), Nori’s hosted AI engineer, a bug report in
Slack and it can open a pull request with a fix and a regression test.

<!-- Launch banner (temporary): remove about two weeks after it lands. -->
<p align="center">
  <a href="https://www.youtube.com/watch?v=tzGt535tEGQ"><img src="https://i.ytimg.com/vi/tzGt535tEGQ/maxresdefault.jpg" width="480" alt=""><br>▶ Watch the Nori CLI 1.0 launch film (1 min, YouTube)</a>
</p>
<!-- End launch banner -->

```sh
npm i -g @noriagentic/cli
```

Run `nori` in your project folder. On first launch, choose an agent, sign in,
and decide how much it can do without asking.

<p align="center">
<img src="https://raw.githubusercontent.com/tilework-tech/nori-cli/ee621cd363a25825ea2040a957ba82cd05244671/assets/nori-hero.png"
  alt="Nori CLI 1.0 running Codex with the 6.3 Astra model in a nori-cli checkout. The prompt asks Codex to show the agent's suggested next prompt as gray ghost text in the composer, accepted with Tab and cleared by typing. The work log shows Codex reading two files and searching the TUI source, then a 15-line diff to key_handling.rs that accepts the suggestion on Tab and clears it on typing, three more edited files with line counts, and cargo test running while the status line reads Verifying Tab accept and typing dismissal.">
</p>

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

- [Nori platform documentation](https://docs.noriagentic.com)
- [Commands and flags](https://github.com/tilework-tech/nori-cli/blob/main/docs/commands.md)
- [Roadmap](https://github.com/tilework-tech/nori-cli/blob/main/ROADMAP.md) – what has shipped and what comes next
- [Contributing](https://github.com/tilework-tech/nori-cli/blob/main/CONTRIBUTING.md) – how to request features and report bugs
- [Repository guide](https://github.com/tilework-tech/nori-cli/blob/main/AGENTS.md) – how this repo works, for people and coding agents

Nori is licensed under [Apache-2.0](https://github.com/tilework-tech/nori-cli/blob/main/LICENSE).

[![CI](https://github.com/tilework-tech/nori-cli/actions/workflows/rust-ci.yml/badge.svg?branch=main)](https://github.com/tilework-tech/nori-cli/actions/workflows/rust-ci.yml)
[![npm version](https://img.shields.io/npm/v/@noriagentic/cli)](https://www.npmjs.com/package/@noriagentic/cli)
[![License](https://img.shields.io/npm/l/@noriagentic/cli)](https://github.com/tilework-tech/nori-cli/blob/main/LICENSE)
