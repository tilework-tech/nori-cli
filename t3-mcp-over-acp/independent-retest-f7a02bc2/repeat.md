# Repeat the two comparisons

Use separate clean source archives at the base and head commits in [ci.json](ci.json). The previous pair is Handroll #38 and Sessions #3720. The current pair is #39 and #3721. Use locked dependencies, no dotenv files or service credentials, and an empty working directory. This run used Bun 1.4.2, ACP SDK 1.5.0, Rust 1.93.0 and Zig 0.14.1 as the C linker. The previous router binary came from the [original review](../independent-opt-in-27cd3063/repeat.md). Binary hashes identify local builds only.

Set absolute paths for `PROOF` (this directory), `HANDROLL` (the Rust workspace) and `BROKER` (Sessions broker/server). Run once with `mode=previous` on the base pair and once with `mode=router` on the head pair. Use a fresh scratch directory per pair.

```bash
set -eu
scratch="$PWD"
mkdir home tmp
export CARGO_BUILD_JOBS=2 CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0
cargo test --locked --manifest-path "$HANDROLL/Cargo.toml" -p nori-acp-router \
  --lib --test remote_connector --no-run --target-dir "$scratch/target"
d="$scratch/target/debug/deps"
rustc --edition=2024 -L dependency="$d" \
  --extern nori_acp_router="$(ls "$d"/libnori_acp_router-*.rlib)" \
  --extern tokio="$(ls "$d"/libtokio-*.rlib)" "$PROOF/router.rs" -o router
env -i HOME="$scratch/home" PATH="$PATH" bun "$PROOF/recovery.ts" ./router "$mode"
bash "$PROOF/run.sh" "$BROKER" ./router "$mode"
if test "$mode" = router; then
  for f in "$d"/{nori_acp_router,remote_connector}-*; do
    if test -x "$f"; then
      env -i HOME="$scratch/home" TMPDIR="$scratch/tmp" PATH="$PATH" "$f" --test-threads=1
    fi
  done
  (cd "$BROKER" && env -i PATH="$PATH" HOME="$scratch/home" TMPDIR="$scratch/tmp" NORI_ORG=local NO_COLOR=1 \
    bun test --max-concurrency 1 ./test/features/acp-middleman/mcp-over-acp-hub.test.ts \
    ./test/features/acp-middleman/mcp-over-acp.test.ts ./test/fleet/acp-bridge-mcp-over-acp.test.ts)
fi
```

- [router.rs](router.rs) selects Cloud through the public router entry point. The connector reads the setting, handles the protocol and reconnects.
- [recovery.ts](recovery.ts) compares exact receiver frames with the expected full or reduced declarations. It retains unrelated initialization metadata and checks all three conversation IDs after a dropped socket.
- [run.sh](run.sh) appends [supplier.ts](supplier.ts) to the setup portion of the corresponding unmodified project test in scratch space. A loopback listener observes frames before broker parsing. The test closes the socket after acknowledged setup and waits for the connected update before prompting. The shared case uses another authorized principal via the project SDK fixture. Two additional current-head controls send full declarations directly to the WebSocket endpoint.
- The previous mode asserts the old outcomes to establish the comparison. A passing baseline means it observed full entries and silent acceptance. Current checks require minimized entries and actionable refusals. The notice field is a text scan of client frames from successful setup through turn completion.
