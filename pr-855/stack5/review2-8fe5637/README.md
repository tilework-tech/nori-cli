# #855 restack check: head `8fe5637` on #854 `b8a656f`

Restack only. `git range-diff 90ac254..6d88e35 b8a656f..fc96d84`:

```
1:  d4df678af = 1:  5b676d598 fix(acp): show why an agent refused a model or option change
2:  1f12765e2 = 2:  8fe5637f4 fix(acp): keep a refusal reason to one readable line
```

Both patches are unchanged, signed by Clifford Ressel (verified). CI 5/5 passed on `8fe5637`. `config_refusal.rs` and the harness refusal tests pass at the stack head. Visual proof is unchanged from `pr-855/stack5-independent/`.

```mermaid
flowchart LR
  A["#853 2b4a034"] --> B["#854 b8a656f"] --> C["#855 8fe5637<br/>patches unchanged"] --> D["#856 fc96d84"]
```
