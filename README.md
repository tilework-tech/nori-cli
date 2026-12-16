# Nori CLI

Nori gives Claude Code, Codex, and other coding agents the same terminal
interface for chat, approvals, and saved sessions.

```sh
npm i -g @noriagentic/cli
```

Run `nori` in your project folder. On first launch, choose an agent, sign in,
and decide how much it can do without asking.

<img src="https://raw.githubusercontent.com/tilework-tech/nori-cli/beb5d10579c038c87221c4fd83968195923c2113/assets/nori-chat.gif" width="720"
  alt="In a sample Nori chat, a developer asks why tidepool crashes on startup. A demo agent reads cli.py and stations.py and finds that load_station always raises NotImplementedError on line 2 of stations.py.">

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
