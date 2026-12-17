# Cloud picker acceptance

The published CLI omitted the synthetic saved transcript from its picker when launched outside the broker’s workspace. The patched CLI displayed the second-page transcript and selected it by ID. Plain `nori` with a configured local agent kept its cwd filter.

| CLI | Observed at the broker | Picker result |
| --- | --- | --- |
| Published 0.30.0-next.3, `nori cloud` | One `session/list` with the local cwd. Both synthetic sessions have a different cwd. | Zero rows. Only the new-session action appears. |
| Patched 7d789d321, `nori cloud` | Two list calls omit cwd. The second carries the first page’s cursor. Selecting the target sends `session/load` with `transcript-synthetic-page-two`. | Searching for the second-page title selects the correct transcript. |
| Patched 7d789d321, plain `nori` | Initial preparation and the live `/resume` picker both send the local cwd. | The two sessions under the foreign cwd stay out of the picker. |

All runs use Handroll 7ec4d281 with `NORI_CLOUD_TRANSPORT=acp`. The local control registers that same adapter under a synthetic agent name to exercise ordinary client scope. Each run starts the CLI in a fresh directory, negotiates a bearer-authenticated WebSocket with a loopback broker, and records the actual wire requests. The captured path `<local-project>` stands for the per-run temporary directory. Each subdirectory includes the broker trace in `wire.json` and the terminal in `picker.txt`.

## Reproduce

Use Linux, Python 3.11 or later, and tmux. Set the three shell variables below to the absolute paths of the published CLI, patched CLI, and Handroll executables. Run from the directory containing `verify.py`. The script checks the observed behavior, writes captures to the chosen output directory, and cleans up its temporary HOME and private tmux server.

```sh
python3 verify.py --cli "$PUBLISHED_NORI" --handroll "$HANDROLL" --expect filtered --output replay/published
python3 verify.py --cli "$PATCHED_NORI" --handroll "$HANDROLL" --expect visible --output replay/patched
python3 verify.py --cli "$PATCHED_NORI" --handroll "$HANDROLL" --expect local-filtered --output replay/local
```

The broker returns one synthetic row per page. It includes a row when the request omits cwd or supplies that row’s cwd. All credentials, titles and transcript IDs in the fixture are synthetic.
