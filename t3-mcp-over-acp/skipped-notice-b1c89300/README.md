# Skipped tool server notice (Sessions `b1c89300`)

Cliff's mixed-list decision: with forwarding on, keep the `acp` servers working and tell the person who offered the list which servers were skipped. All data here is synthetic.

![Notice and working tool, captured frames](notice-proof.png)

## What the user sees

| Offered list | Notice title | Description |
|---|---|---|
| `acp` + `stdio notes` + `http search` (client sends names) | Tool servers skipped: notes, search | Nori Cloud can only use tool servers your app shares over this connection, so it left out notes and search. Your shared tool servers still work in this conversation. |
| `acp` + `stdio` + `http` (Handroll strips names) | 2 tool servers skipped | … so it left out 1 local command server and 1 web server. … |

- Sent as an ACP `notice` (`severity: "info"`) inside the supplier's next own turn; T3 Code v0.1.16 advertises `session.notices` and renders a notice only inside a turn it runs. Clients without notices (`cli`/`external`) get one text line instead.
- Only plain labels (`[A-Za-z0-9][A-Za-z0-9 ._-]{0,39}`) are shown; anything else is counted by kind.
- Goes to that connection only; never recorded in the stored transcript, logs or replay.
- Once per person, conversation and skipped set (order-independent).

## Files

- `red.txt`: the 14 new tests on parent `a18819fb`: 10 fail, 4 controls pass.
- `green.txt`: the same 14 on `b1c89300`: 14 pass.
- `green-file.txt`: the whole MCP test file: 103 pass, 0 fail.
- `captured.json`: frames a synthetic T3-style supplier received on its first turn (notice, one `tools/call`, `end_turn`). `SYNTHETIC-…-SENTINEL` strings are synthetic test values.
- `notice-proof.html` / `.png`: rendered by `kit/render.py` from `captured.json`. Layout is a Nori illustration, not a T3 screenshot.

```mermaid
sequenceDiagram
  participant C as Supplier client (forwarding on)
  participant B as Broker middleman
  participant H as Harness
  C->>B: session/new [acp, stdio, http]
  B->>H: only the acp server
  B-->>C: sessionId (no notice yet)
  C->>B: session/prompt
  B-->>C: notice "Tool servers skipped: …"
  H->>B: tools/call (acp server)
  B->>C: mcp/message tools/call
  C-->>B: result
  B-->>C: end_turn
```
