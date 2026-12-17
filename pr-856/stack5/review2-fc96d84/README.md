# #856 restack check: head `fc96d84` on #855 `8fe5637`

Restack only. `git range-diff 90ac254..6d88e35 b8a656f..fc96d84`:

```
3:  c72a16cb1 = 3:  23f2a7cd3 feat(hooks): tell lifecycle hooks which session they run for
4:  6d88e3583 = 4:  fc96d84a8 test(hooks): compare the hook's folder as configured and as resolved
```

Both patches are unchanged, signed by Clifford Ressel (verified). CI 5/5 passed on `fc96d84`. `hook_context.rs` passes at this head. Visual proof is unchanged from `pr-856/stack5-independent/`.

```mermaid
flowchart LR
  A["#855 8fe5637"] --> B["#856 fc96d84<br/>patches unchanged"]
  B --> H1["hooks for session A: A's IDs and folder"]
  B --> H2["hooks for session B: B's IDs and folder"]
```
