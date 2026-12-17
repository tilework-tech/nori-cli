# Repeating the isolated checks

Use clean source archives of the heads and the Sessions parent in [ci.json](ci.json). The broker test fixture comes from the same archive as the code in each run. Use the locked dependencies with Bun 1.4.2, ACP SDK 1.5.0 and Rust 1.93.0. Use empty test homes, no dotenv files, no service credentials and loopback only.

Set absolute paths for `PROOF` (this directory), `BROKER` and `PARENT` (each broker/server), `HANDROLL` (Rust workspace), `STABLE` and `NEXT` (released Linux x86_64 binaries). Binary digests are in [observations.json](observations.json). Run in an empty scratch directory with a working Rust linker. This review used a temporary Zig 0.14.1 C toolchain for linking and compiled with two jobs. No product source was modified.

```bash
set -eu
export CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0
mkdir -p home tmp
scratch="$PWD"
(cd "$BROKER" && env -i PATH="$PATH" HOME="$scratch/home" TMPDIR="$scratch/tmp" NORI_ORG=local NO_COLOR=1 \
  bun test --max-concurrency 1 ./test/features/acp-middleman/mcp-over-acp-hub.test.ts \
  ./test/features/acp-middleman/mcp-over-acp.test.ts ./test/fleet/acp-bridge-mcp-over-acp.test.ts)
cargo test --locked --manifest-path "$HANDROLL/Cargo.toml" -p nori-acp-router \
  --lib --test remote_connector --no-run --target-dir "$scratch/target"
d="$scratch/target/debug/deps"
for f in "$d"/{nori_acp_router,remote_connector}-*; do
  if test -x "$f"; then
    env -i HOME="$scratch/home" TMPDIR="$scratch/tmp" PATH="$PATH" "$f" --test-threads=1
  fi
done
rustc --edition=2024 -L dependency="$d" \
  --extern nori_acp_router="$(ls "$d"/libnori_acp_router-*.rlib)" \
  --extern tokio="$(ls "$d"/libtokio-*.rlib)" "$PROOF/router.rs" -o router
bash "$PROOF/run.sh" "$PARENT" "$NEXT" parent
bash "$PROOF/run.sh" "$BROKER" "$NEXT" next
bash "$PROOF/run.sh" "$BROKER" "$scratch/router" router
env -i PATH="$PATH" HOME="$scratch/home" bun "$PROOF/recovery.ts" "$NEXT" next
env -i PATH="$PATH" HOME="$scratch/home" bun "$PROOF/recovery.ts" "$scratch/router" router
env -i PATH="$PATH" HOME="$scratch/home" bun "$PROOF/../independent-review/handroll.ts" "$STABLE" "$NEXT"
```

- [supplier.ts](supplier.ts) runs against a real local broker transport with a synthetic identity and a scripted worker. The parent control checks a mixed refusal and then continues with ACP alone. The final three unsupported-only cases use the SDK with the broker directly. Successful assertions in those cases document the policy difference. The notice field scans client frames for skip wording. The metadata key lists and handler source provide a separate check.
- [router.rs](router.rs) selects Cloud on the public router entry point with a loopback URL and a synthetic cached login. It does not implement any environment parsing or ACP forwarding. The project tests separately cover authentication-aware startup. The three invalid choices in the output are legacy plus 1, ACP plus yes and an unknown transport plus 0.
- [recovery.ts](recovery.ts) uses a scripted receiver to inspect initial and replacement frames on two conversations. The marker count covers two new requests and two resumes. This receiver measures transmission only. The project privacy tests measure persistence and replay.
- [Original release fixture](../independent-review/handroll.ts) uses a scripted capable peer. Its positive next-release result is transport evidence only. The broker comparisons establish whether tools actually ran.
