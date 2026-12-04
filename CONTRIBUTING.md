# Contributing

Thank you for helping shape the Nori CLI. Outside contributions start as
writing, not code. You can send three kinds:

- **Bug reports** and **feature requests**, opened as
  [GitHub issues](https://github.com/tilework-tech/nori-cli/issues/new/choose).
- **Prompt requests**: the prompt you would give a coding agent to make a
  change, with how to tell it worked. A maintainer runs it with Nori, reviews
  the result, and lands it. See [Send a prompt request](#send-a-prompt-request).

We do not accept code pull requests from outside the team. If you open one, we
treat its title and description as a written request. Contributors who have
worked with us for a while may be invited to open pull requests directly; that
access is by invitation and we review it case by case.

Before you write a request, check the [roadmap](ROADMAP.md) and
[open issues](https://github.com/tilework-tech/nori-cli/issues) for the same
idea.

## Request a feature

Use the **Feature request** template. Say what you are trying to do, not only
the change you want. We may solve the
problem a different way.

Include:

- **The task.** What you were doing when you needed this.
- **What gets in the way today.** The steps you take now, or why you can't.
- **What would help.** The behavior you would like, from the outside.
- **Which agent.** For example `claude-code` or `codex`, if it matters.

Example:

> **Title:** Show which agent answered in `nori resume`
>
> **The task:** I switch between `claude-code` and `codex` in the same project
> and come back to sessions days later.
>
> **What gets in the way:** `nori resume` lists each session's conversation,
> last update, and branch, but not its agent. Two sessions titled "fix flaky
> upload test" look the same, so I open both to find the Codex one.
>
> **What would help:** The agent's name on each row, or a way to filter the
> list by agent.
>
> **Agent:** both.

## Report a bug

Use the **Bug report** template, with enough for someone else to see the bug
on their own machine:

- **Version.** The output of `nori --version`.
- **Platform.** OS, architecture, and terminal, for example macOS 15 on Apple
  silicon in Ghostty.
- **Agent.** The agent ID and, if you know it, the adapter version.
- **Steps.** Numbered, starting from a fresh terminal.
- **Expected and actual.** What you thought would happen and what did.
- **Evidence.** A screenshot or the relevant lines of the log. Nori writes one
  log a day to `~/.nori/cli/log/nori-acp.<date>.log`; see
  [docs/runbooks/debugging.md](docs/runbooks/debugging.md).

Remove anything private first: names, email addresses, tokens, file paths, and
code from your own projects. Recreate the problem in a small sample project
when you can.

Example:

> **Title:** Queued message is lost after pressing Esc twice
>
> **Version:** `nori-ai-cli 0.30.0`
>
> **Platform:** Ubuntu 24.04, x86_64, GNOME Terminal 3.52
>
> **Agent:** `codex`, adapter 2.8.0
>
> **Steps:**
>
> 1. `mkdir /tmp/sample-app && cd /tmp/sample-app && git init`
> 2. Run `nori --agent codex`.
> 3. Send `write a hello world script in hello.py`.
> 4. While it is working, type `now add a test` and press Enter to queue it.
> 5. Press Esc twice.
>
> **Expected:** The turn stops and `now add a test` stays in the queue.
>
> **Actual:** The turn stops and the queue is empty.
>
> **Evidence:** screenshot attached; log lines:
>
> ```text
> 2026-11-20T10:04:12Z INFO queue: held after interrupt (1 item)
> 2026-11-20T10:04:12Z INFO queue: cleared (0 items)
> ```

The examples on this page are made up; they show the level of detail that
helps.

## Send a prompt request

A prompt request is a change described the way you would ask an agent to make
it. Open one with the **Prompt request** issue template. Include:

- **The prompt.** Exactly what you would type into Nori, written for an agent
  that has this repository checked out.
- **Why.** The problem it solves, as in a feature request.
- **Done when.** How a reviewer can check the result: a command to run, a
  screen to look at, or a test that should pass.
- **What you tried.** If you ran the prompt yourself, which agent and model you
  used and what came out.

Example:

> **Title:** Prompt: show the agent on each `nori resume` row
>
> **The prompt:**
>
> ```text
> In the `nori resume` session list, add the agent's display name to each
> row, after the branch. Keep rows on one line at 80 columns by shortening
> the title first. Add an insta snapshot of a list with a Claude Code
> session and a Codex session.
> ```
>
> **Why:** I switch agents in one project and can't tell sessions apart.
>
> **Done when:** `nori resume` in a folder with sessions from two agents
> shows each agent's name, and `cargo test -p nori-tui` passes.
>
> **What I tried:** Ran it with `claude-code` on a local checkout; the row
> wrapped at 80 columns, so I added the second sentence.

Maintainers may run your prompt as written, change it, or answer in the issue
with what they did instead.

## What happens next

Maintainers may ask questions in the issue, link it to roadmap work, or explain
why we won't do it.
