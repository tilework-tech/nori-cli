# Independent follow-up on duplicate notices

**Pass for both original failures and the socket control.** The revised registry accurately distinguishes a saved T3 row from a new broker delivery. No further correction is needed for these cases.

| Open PR | Reviewed head | GitHub CI at review |
|---|---|---|
| Sessions #3722 | `3a480316fbcf91b42ba7b9fac65b96abe5a520ae` | [Empty rollup, 0 checks and 0 Actions runs](ci-3722.json). CI unverified. |
| Monorepo registry #324 | `ebecd0fa0a8600ad6dbf2fcd45d5d41abc47c92c` | [Monorepo Sanity passed 1/1](ci-324.json). |

Git PR refs and GitHub head SHAs agreed. Both scoped diffs passed `git diff --check`. Sessions targets `feat/mcp-unsupported-only-refusal`, outside the CI workflow's pull request filter (`main` and `self-host/**`). Empty queued app suites have no check runs. The separate legacy status endpoint returned 403 for both heads.

## Fresh synthetic runs

I ran the [original SDK fixture](../independent-notice-b1c89300/lifecycle.ts.txt) against both broker revisions, using the same principal, transcript and minimized mixed list. Each first attachment received exactly one notice. The second saw zero at downstream load in every case. Both turns completed. The numbers below count notices on the second attachment after its turn.

| Sequence | [Earlier head, rerun](b1c89300.txt) | [Revised head](3a480316.txt) |
|---|---:|---:|
| Drop the connection without ACP close, then load | 0 | 0 |
| Send ACP `session/close`, disconnect, then load | 1 | 0 |
| Load both attachments before either prompts, then prompt each in turn | 1 | 0 |

[128/128 focused tests passed](stock-excerpt.txt), including all 17 notice tests. The revised suite also exercises tool calls through both attachments, count-only wording, default-off, unsupported-only refusal, supplier-only delivery and exclusion from broker storage and replay.

## Wording and limits

- **Reused observations.** [Stock T3 Code v0.1.16 and unmodified Handroll #39](../independent-notice-b1c89300/README.md) showed an expandable info row on the supplier's next turn. Handroll removed skipped names, so T3 showed “1 tool server skipped”. T3 kept the row in its own [reopened history](../independent-notice-b1c89300/restart.png). The [broker trace](../independent-notice-b1c89300/broker.jsonl) shows successful T3 `tool_search` results before and after reconnect and a stored and replayed reply without the notice. These paths and the text are unchanged. The revised close and overlap results above are local SDK observations. I did not rerun T3.
- **Source inspection.** Registry `docs/acp-extensions.md:378–389` and Sessions `broker/server/src/nori-acp-middleman/proxy/docs.md:140` match the observed cases. In that directory, `mcp-over-acp.ts:670–681` now preserves the record through live route teardown. `skipped-mcp-notice.ts:128–175` checks at offer and delivery. It remembers only the last delivered order-independent set for each principal and broker transcript ID, up to 4,096 pairs in delivery order. An opted-in setup with no skips clears the pair. A different delivered set replaces the previous one. Restarting the broker or evicting a pair can allow another notice. Restart and eviction were assessed from source.
- **Hosted acceptance remains open.** It needs the Sessions stack through #3722 on Dev, refreshed machines with the matching bridge, and a released Handroll including #39 and its prerequisites. With stock T3, ACP transport and forwarding enabled, verify a real supported tool call and a single supplier row through reopen on a forwarding-capable host. No live testing, releases or deployments here.

## Reproduce

Follow the [earlier reproduction steps](../independent-notice-b1c89300/REPRODUCE.md) through the supplemental SDK check only. Skip the Handroll transport command. Use a fresh scratch directory per revision and the earlier folder as PROOF. I extracted `broker/server`, `broker/ui`, `broker/persistence.sql` and `onboarding-ui` from each Sessions revision with `git archive`, preserving their relative paths for Bun's imports and build macros. I reused the existing dependencies with Bun 1.4.2 and ACP SDK 1.5.0.

The earlier revision is `b1c893000c34a73c65bbc9f57b04bf61f411bcc7`. The assembled test files compared byte-for-byte equal, SHA-256 `4b972f70b56beea0c36f65a5fac5e735499f9c859ee6e25f6022d27561519876`. The lifecycle command exited 1 on the earlier revision and 0 on the revised one. Logs omit the scratch directory prefix. The stock excerpt retains the three file names, notice cases and totals from the revised run.
