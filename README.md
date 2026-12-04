[![CI](https://github.com/tilework-tech/nori-cli/actions/workflows/rust-ci.yml/badge.svg?branch=main)](https://github.com/tilework-tech/nori-cli/actions/workflows/rust-ci.yml)
[![npm version](https://img.shields.io/npm/v/nori-ai-cli)](https://www.npmjs.com/package/nori-ai-cli)
[![License](https://img.shields.io/npm/l/nori-ai-cli)](https://github.com/tilework-tech/nori-cli/blob/main/LICENSE)

<img src="https://raw.githubusercontent.com/tilework-tech/nori-cli/main/assets/nori-wordmark.png" width="340"
  alt="The nori wordmark as the CLI draws it on first launch: lowercase letters in thin box-drawing lines, with a green square for the dot of the i, on a dark terminal background.">

<img src="https://raw.githubusercontent.com/tilework-tech/nori-cli/main/assets/nori-chat.gif" width="720"
  alt="A Nori chat in a sample Python project called tidepool, with Claude as the agent. The user asks why tidepool crashes on start. Claude reads the project's files, and Nori shows each file it read. Claude answers that load_station in stations.py is a stub that always raises NotImplementedError and that cli.main calls it first.">

One terminal for every coding agent.

```sh
npm install -g nori-ai-cli
```

Run `nori` in any project folder. The first launch helps you choose an agent,
sign in, and decide how much the agent may do without asking.

- [ROADMAP.md](https://github.com/tilework-tech/nori-cli/blob/main/ROADMAP.md): what has shipped and what comes next
- [CONTRIBUTING.md](https://github.com/tilework-tech/nori-cli/blob/main/CONTRIBUTING.md): how to request features and report bugs
- [AGENTS.md](https://github.com/tilework-tech/nori-cli/blob/main/AGENTS.md): how this repo works, for people and coding agents

## What Nori is

Nori starts Claude Code, Codex, Antigravity, Grok Build, OpenCode, Cursor
Agent, Hermes Agent, Pi, or any agent that speaks the
[Agent Client Protocol](https://agentclientprotocol.com) (ACP). Every agent
gets the same interface, approvals, and saved sessions, and keeps its own
tools, models, and sign-in. See which parts of ACP Nori supports in
[docs/acp-support.md](https://github.com/tilework-tech/nori-cli/blob/main/docs/acp-support.md).

Nori runs on macOS and Linux, and needs Node.js 16 or later, or Bun. For a
preview built from `main`, install `nori-ai-cli@next`. Every command and flag
is in [docs/commands.md](https://github.com/tilework-tech/nori-cli/blob/main/docs/commands.md).

Nori is licensed under [Apache-2.0](https://github.com/tilework-tech/nori-cli/blob/main/LICENSE).
