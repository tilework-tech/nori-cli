# Nori CLI

Nori gives Claude Code, Codex, and other coding agents the same terminal
interface for chat, approvals, and saved sessions.

```sh
npm i -g nori-ai-cli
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
For a preview built from `main`, install `nori-ai-cli@next`.

## Learn more

- [Commands and flags](https://github.com/tilework-tech/nori-cli/blob/main/docs/commands.md)
- [Roadmap](https://github.com/tilework-tech/nori-cli/blob/main/ROADMAP.md) – what has shipped and what comes next
- [Contributing](https://github.com/tilework-tech/nori-cli/blob/main/CONTRIBUTING.md) – how to request features and report bugs
- [Repository guide](https://github.com/tilework-tech/nori-cli/blob/main/AGENTS.md) – how this repo works, for people and coding agents

Nori is licensed under [Apache-2.0](https://github.com/tilework-tech/nori-cli/blob/main/LICENSE).

[![CI](https://github.com/tilework-tech/nori-cli/actions/workflows/rust-ci.yml/badge.svg?branch=main)](https://github.com/tilework-tech/nori-cli/actions/workflows/rust-ci.yml)
[![npm version](https://img.shields.io/npm/v/nori-ai-cli)](https://www.npmjs.com/package/nori-ai-cli)
[![License](https://img.shields.io/npm/l/nori-ai-cli)](https://github.com/tilework-tech/nori-cli/blob/main/LICENSE)
