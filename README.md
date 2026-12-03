<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/tilework-tech/nori-cli/main/assets/nori-wordmark-dark.png">
    <img src="https://raw.githubusercontent.com/tilework-tech/nori-cli/main/assets/nori-wordmark-light.png" width="560"
      alt="The word nori in lowercase, drawn in thin rounded terminal box-drawing lines, with a square green dot over the i. It is the wordmark the Nori CLI shows on first launch.">
  </picture>
</p>

<p align="center">One terminal for every coding agent.</p>

<p align="center">
  <img src="https://raw.githubusercontent.com/tilework-tech/nori-cli/main/assets/nori-chat.gif" width="720"
    alt="A Nori chat in a sample Python project called tidepool, with Claude as the agent. The user asks why tidepool crashes on start. Claude reads the project's files, and Nori shows each file it read. Claude answers that load_station in stations.py is a stub that always raises NotImplementedError and that cli.main calls it first.">
</p>

```sh
npm install -g nori-ai-cli@next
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

Nori runs on macOS and Linux, and needs Node.js 16 or later, or Bun. `@next`
is a preview built from `main`; `@latest` is the stable release. Every command
and flag is in [docs/commands.md](https://github.com/tilework-tech/nori-cli/blob/main/docs/commands.md).

Nori is built on [OpenAI Codex CLI](https://github.com/openai/codex) and
licensed under [Apache-2.0](https://github.com/tilework-tech/nori-cli/blob/main/LICENSE).
