# Reproduce the independent retest

Use Sessions `3da221360b92a6b8335d39132bcbc9d973cc508d` with frozen broker dependencies. Compare [the registry](https://github.com/tilework-tech/nori-monorepo/blob/4c49072213a877df6ac6f482c8a701c7af6236ab/docs/acp-extensions.md#L348-L395) at `4c49072213a877df6ac6f482c8a701c7af6236ab`. Keep the sibling proof directories together on `nori/pr-proofs`.

## Original fixtures

Start in [the prior retest directory](../independent-retest-a28d154a/). Follow [Inputs](../independent-retest-a28d154a/REPRODUCE.md#inputs) with the new Sessions pin and the same binary versions. This leaves you in a fresh, short scratch directory `$D`. Run [each original check independently](../independent-retest-a28d154a/REPRODUCE.md#run-each-check-independently), including the unchanged `run.sh`. Capture output and status separately, with shell fail-fast disabled. Keep the synthetic homes and loopback model. No provider credentials, hosted machines, deployed brokers or live T3 clients are needed.

## Fixture correction and controls

From the same scratch directory, use GNU patch and a full archive of the old Sessions commit. The broker imports files outside its own directory.

```bash
out=$(realpath "$R/../independent-retest-3da22136")
mkdir corrected baseline
cp "$R"/{run.sh,cases.ts} corrected/
patch corrected/cases.ts < "$out/null-safe.patch"
bash corrected/run.sh "$B"
bash corrected/run.sh "$B" -t 'pre-worker close-before-dial'

old=a28d154a441013e97e77fcdf449712006f97fbb9
git -C "$B/../.." archive "$old" | tar -xf - -C baseline
ln -s "$B/node_modules" baseline/broker/server/node_modules
bash corrected/run.sh "$D/baseline/broker/server" -t 'pre-worker close-before-dial'
```

The [patch](null-safe.patch) treats a missing server list as empty only when printing names. Both filtered runs execute the same assertion on the closed client's actual traffic. The current pin passes with no traffic. The old pin fails with `mcp/connect` and `tools/list`. A formatter exception or import failure does not establish either outcome.

## Additional cases

```bash
bash "$out/edge.sh" "$B"
bash "$out/adoption-routes.sh" "$B"
bash "$out/deadline.sh" "$B"
```

- [Edge cases](edge.ts) vary peer timing, partial installation, pending reverse calls and queued failure notices.
- [Adoption](adoption-routes.sh) supplies synthetic bridge route reports during a detached turn and checks attachment again after idle. The original adoption fixture omits the report.
- [Deadline](deadline.sh) sets a 450 ms bridge timeout, sends a late answer, then checks a fresh call. This exercises the configured timeout path without waiting for the production default.

Read failures alongside the [verdict and scope](README.md). These checks cover isolated behavior only. Live acceptance and shared-participant consent remain separate.
