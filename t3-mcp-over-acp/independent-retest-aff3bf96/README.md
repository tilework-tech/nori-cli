# Nori Cloud · Notification delivery during a handoff

| PR | Reviewed commit | GitHub checks | Verdict |
|---|---|---|---|
| Sessions #3717 | `aff3bf96f5d476f10ad3a11e998e8709f34d5a7e` | 18/18 | Approve the notification guard and cleanup clarification |
| Extension registry #321 | `47b6c90702bbe1c924b1d607d93828b90be2fa63` | 1/1 | Approve the revised contract |

**81 tests passed, 372 assertions.** No blocker observed in this follow-up. The [CI snapshot](ci.json) matches both PR heads. The [run record](verification.json) includes file hashes and separate suite results.

## What reached each attachment

```mermaid
sequenceDiagram
    participant H as Harness
    participant N as Nori broker
    participant A as Attachment A
    participant B as Attachment B
    H->>N: Notification for A
    N->>A: Open and replay handshake
    B->>N: Take over the same server
    Note over N: Recheck ownership before sending
    Note over N: Drop the unsent notification
    H->>N: Fresh notification for B
    N->>B: Deliver once after setup
```

- **Hub, 17/17 in each of three standalone runs.** The [eight handoff timings and one control](https://github.com/tilework-tech/nori-sessions/blob/aff3bf96f5d476f10ad3a11e998e8709f34d5a7e/broker/server/test/features/acp-middleman/mcp-over-acp-hub.test.ts#L205-L247) allowed a single delivery to A before takeover. A received no old marker afterward. B received zero old markers and one fresh marker. Redeclaring on A preserved one delivery. The [last check](https://github.com/tilework-tech/nori-sessions/blob/aff3bf96f5d476f10ad3a11e998e8709f34d5a7e/broker/server/src/nori-acp-middleman/proxy/mcp-over-acp.ts#L849-L881) compares the captured generation and attachment with the current route and opened client immediately before calling `notify`.
- **Broker, 59/59.** The [ordinary reconnect case](https://github.com/tilework-tech/nori-sessions/blob/aff3bf96f5d476f10ad3a11e998e8709f34d5a7e/broker/server/test/features/acp-middleman/mcp-over-acp.test.ts#L1225-L1273) observed connect, initialize, initialized, roots change with supplied attribution, then discovery on the new attachment.
- **Bridge, 5/5.** The [scripted harness](https://github.com/tilework-tech/nori-sessions/blob/aff3bf96f5d476f10ad3a11e998e8709f34d5a7e/broker/server/test/fleet/acp-bridge-mcp-over-acp.test.ts#L346-L406) covered handshake recovery on a new link after `-32002` without repeating the old call.

## Initialization and cleanup

**Unverified timing.** The first `notifications/initialized` itself may overlap takeover. The [hub fixture](https://github.com/tilework-tech/nori-sessions/blob/aff3bf96f5d476f10ad3a11e998e8709f34d5a7e/broker/server/test/features/acp-middleman/mcp-over-acp-hub.test.ts#L38-L41) counts only synthetic markers and [starts the handoff cases after initialization](https://github.com/tilework-tech/nori-sessions/blob/aff3bf96f5d476f10ad3a11e998e8709f34d5a7e/broker/server/test/features/acp-middleman/mcp-over-acp-hub.test.ts#L105-L110). The broker records initialization when no holder is present or after a successful open, before the final ownership check. An earlier return or rejected open can bypass that update. A [recursive open](https://github.com/tilework-tech/nori-sessions/blob/aff3bf96f5d476f10ad3a11e998e8709f34d5a7e/broker/server/src/nori-acp-middleman/proxy/mcp-over-acp.ts#L915-L935) can also retain `replayInitialized: false` for this message. The link flag alone does not establish that B received the handshake completion before fresh work. No missing handshake was observed. A focused future check should count B’s handshake messages in that interval.

The [registry](https://github.com/tilework-tech/nori-monorepo/blob/47b6c90702bbe1c924b1d607d93828b90be2fa63/docs/acp-extensions.md#L399-L407) and [proxy guide](https://github.com/tilework-tech/nori-sessions/blob/aff3bf96f5d476f10ad3a11e998e8709f34d5a7e/broker/server/src/nori-acp-middleman/proxy/docs.md#L158) accurately describe an interrupted open. The [broker](https://github.com/tilework-tech/nori-sessions/blob/aff3bf96f5d476f10ad3a11e998e8709f34d5a7e/broker/server/src/nori-acp-middleman/proxy/mcp-over-acp.ts#L948-L1010) attempts one best-effort disconnect per learned ID within that opening. Handshake traffic can precede retirement. Tool work requires installation. The [four interruption tests](https://github.com/tilework-tech/nori-sessions/blob/aff3bf96f5d476f10ad3a11e998e8709f34d5a7e/broker/server/test/features/acp-middleman/mcp-over-acp-hub.test.ts#L167-L203) counted a disconnect request each. Remote closure remains unconfirmed despite the stronger wording in the internal comment at lines 948–949 and the test title.

## Repeat locally

Use an archive of the Sessions commit above with current broker dependencies, Bun 1.4.2 and ACP SDK 1.5.0. From `broker/server`, use empty absolute directories for `TEST_HOME` and `TEST_TMP` and no dotenv files.

```bash
env -i PATH="$PATH" HOME="$TEST_HOME" TMPDIR="$TEST_TMP" NORI_ORG=local NO_COLOR=1 \
  bun test --max-concurrency 1 \
  ./test/features/acp-middleman/mcp-over-acp-hub.test.ts \
  ./test/features/acp-middleman/mcp-over-acp.test.ts \
  ./test/fleet/acp-bridge-mcp-over-acp.test.ts
```

Only current, unmodified suites and synthetic local peers were used. This covers components of the T3 Code v0.1.16 connection dialect. Hosted acceptance and real client scheduling remain untested here. Cliff owns the shared-participant consent decision.
