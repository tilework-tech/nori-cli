# Releasing the Nori CLI

This runbook cuts stable and snapshot releases, tests the build without
publishing, and recovers a failed publish. Version numbers, tags, dist-tags,
and assets are defined in [../release-artifacts.md](../release-artifacts.md).

Install the stable CLI with `npm i -g @noriagentic/cli`. Existing
`nori-ai-cli` installs can stay on that package.

## One-time npm setup before merging the workflow

Merging the workflow triggers a snapshot. A maintainer must check the
following first. Public registry reads cannot establish account access or
trusted publisher settings.

1. Confirm control of the `@noriagentic` scope, permission to publish public
   packages there, write access to both packages and account 2FA.
   [npm trust requires an existing package](https://docs.npmjs.com/cli/v12/commands/npm-trust/#prerequisites).
   If the scoped package is absent, have an authorized maintainer bootstrap
   it separately. To make the unqualified install work immediately, use an
   approved copy of the **current** stable package with only its name changed,
   verify the payload, then publish it interactively with
   `npm publish --access public --tag latest`. Never consume an upcoming
   version. See [npm's scoped publishing guide](https://docs.npmjs.com/creating-and-publishing-an-organization-scoped-package/).
   [Staging a new package](https://docs.npmjs.com/staged-publishing/) creates
   a public `0.0.0-stage` placeholder. The placeholder alone does not give
   users a working stable CLI.
2. In **each** package's settings on npmjs.com, check Trusted publishing →
   GitHub Actions. Use owner `tilework-tech`, repository `nori-cli`, workflow
   filename `nori-release.yml` and environment `npm-publish`. Enable both
   **Allow npm publish** and **Allow npm dist-tag**. Tag permission is
   independent and off by default. Replace incorrect or expired configurations.
   Complete the first trusted publish within 48 hours of creating each one.
3. Keep the repository and packages public, with the matching GitHub
   `repository.url` in both manifests. The publish job uses a GitHub-hosted
   runner, `id-token: write`, Node 24 and npm 11.21.0 for OIDC publishing,
   provenance and tag writes. No npm token is needed.
   See [npm trusted publishing](https://docs.npmjs.com/trusted-publishers/)
   and [OIDC tag permissions](https://docs.npmjs.com/trusted-publishers/#managing-dist-tags-with-trusted-publishing).

## How a release runs

The workflow `.github/workflows/nori-release.yml` runs these jobs in order:

```text
validate -> test -> build-native (4 targets) -> stage-npm
  -> create-next-tag (snapshots only) -> publish-npm -> create-release
                                      \-> dry-run-summary (dry runs only)
```

| Job | What it does |
|---|---|
| `validate` | Picks the version and tag, and the mode: release, snapshot, or dry run. |
| `test` | `cargo check --profile ci-test --target x86_64-unknown-linux-musl --all-targets`. Skipped when a dispatch sets `skip_tests`. |
| `build-native` | Builds `nori` for each target. |
| `stage-npm` | Packs both names from one staging directory and uploads both tarballs as `npm-package`. |
| `create-next-tag` | Snapshots only: creates the synthetic commit and the `nori-v<version>` tag. |
| `publish-npm` | Checks both packages, publishes missing versions and advances the applicable channels. |
| `create-release` | Creates the GitHub release with the archives and both npm tarballs after publication succeeds. |

Triggers:

| Trigger | Mode |
|---|---|
| Push of a `nori-v*.*.*` tag | Release of that version |
| Push to `main` that touches `nori-rs/`, `nori-cli/`, `scripts/`, or the workflow | Snapshot (`@next`) |
| Manual dispatch with `publish_next=true` | Snapshot; a dry run unless `dry_run=false` |
| Manual dispatch with `version=X.Y.Z` | Dry run only |

An active run finishes before another run on the same ref starts. The
publish job also queues across refs. Avoid manual tag changes during a
release. npm does not lock the tags between a registry read and a write.

## Before you start

- Install `gh` and sign in with write access to `tilework-tech/nori-cli`.
- Run the script from a clone whose `origin` is `tilework-tech/nori-cli`.
  The script lists tags with `git ls-remote` against `origin`.
- Python 3 runs the script. It has no other dependencies.
- The script tags the **current head of `main` on GitHub**, not your local
  checkout. Make sure the commit you want is on `main` and its CI is green.

## Cut a stable release

1. Preview the version:

   ```bash
   ./scripts/create_nori_release --dry-run --publish-release
   ```

   It prints the version and tag and changes nothing. `--publish-release`
   bumps the minor version of the latest stable tag (`0.30.0` becomes
   `0.31.0`).

2. Create the tag:

   ```bash
   ./scripts/create_nori_release --publish-release
   ```

   For any other version, use `--version 0.30.1`. The script refuses a tag
   that already exists.

3. Watch the run:

   ```bash
   gh run list -R tilework-tech/nori-cli --workflow nori-release.yml --limit 3
   gh run watch -R tilework-tech/nori-cli <run-id>
   ```

4. Check the result:

   ```bash
   npm view @noriagentic/cli dist-tags
   npm view nori-ai-cli dist-tags
   gh release view nori-v<version> -R tilework-tech/nori-cli
   ```

   The release must list four `nori-<version>-<platform>.tar.gz` archives and
   both `noriagentic-cli-<version>.tgz` and `nori-ai-cli-<version>.tgz`.
   Check both packages for provenance and matching channels. A newer
   snapshot can already have advanced `next`.

## Cut a snapshot (`@next`)

Merging to `main` publishes a snapshot by itself. To publish one without a new
commit:

```bash
gh workflow run nori-release.yml -R tilework-tech/nori-cli \
  -f publish_next=true -f dry_run=false
```

Or run `./scripts/create_nori_release --publish-next`. It creates the tag
`nori-vX.Y.Z-next.N`, and the tag push runs the release.

Print the next snapshot version without creating anything:

```bash
./scripts/create_nori_release --get-next-version
```

## Cut an alpha

```bash
./scripts/create_nori_release --dry-run --publish-alpha
./scripts/create_nori_release --publish-alpha
```

An alpha is a prerelease. It is published to the `next` dist-tag, like a
snapshot.

## Dry runs

A dry run builds every target and packs both npm packages. It creates no tag,
publishes nothing, and creates no release. It ends with a summary of what a
real run would create.

```bash
# Build a given version from main
gh workflow run nori-release.yml -R tilework-tech/nori-cli -f version=0.31.0

# Faster: skip the test job
gh workflow run nori-release.yml -R tilework-tech/nori-cli \
  -f version=0.31.0 -f skip_tests=true

# Dry-run a snapshot
gh workflow run nori-release.yml -R tilework-tech/nori-cli -f publish_next=true
```

`dry_run` defaults to `true` for manual dispatch. A tag push or a push to
`main` always publishes.

Test the release scripts locally with Python 3.11+, Node and npm:

```bash
python3 scripts/test_create_nori_release.py
python3 scripts/test_create_nori_release_compatibility.py
python3 scripts/test_npm_release.py
```

Run `bun test ./scripts/snapshot-release.test.js` from the repository root
with Bun, Bash, Git, `gh`, `jq`, Perl and Python 3.11+ on PATH. This offline
test sends the real `gh` request to a local server and checks the tagged
`Cargo.toml` bytes and workspace version in a temporary Git repository.

## Recover a failed publish

First find the failed job with `gh run view <run-id> -R tilework-tech/nori-cli`.
Never delete or move a tag, release, or npm version that was published. See
[What never changes](../release-artifacts.md#what-never-changes).

| Failed job | State | Action |
|---|---|---|
| `validate`, `test`, `build-native`, or `stage-npm` on a tag push | Tag exists. Nothing published. | Re-run the failed jobs: `gh run rerun <run-id> --failed`. If the source is broken, fix it on `main` and cut a new version with `--version`. The failed tag still counts as the latest stable for numbering. |
| Before `create-next-tag` on an automatic snapshot | No tag or package created. | Re-run the failed jobs or let the next qualifying push to `main` build a snapshot. |
| `create-next-tag` | No npm publish. The tag may already exist. | The job creates a tag only after HTTP 404 and stops before any writes on other lookup errors. A retry reuses the tag only if its tree matches the versioned checkout and its sole parent is the pinned commit. On a mismatch, leave the tag intact and cut a fresh snapshot. |
| `publish-npm` | Either package or a channel update may be missing. | Check both packages and correct access or registry failures. Re-run the failed jobs with the original artifacts. |
| `create-release` | Both packages passed publication. GitHub assets may be missing. | Re-run only the failed jobs. Confirm the six assets before announcing the release. |

Use `gh run rerun <run-id> --failed` within the seven-day artifact window.
A fresh snapshot run picks a new version. A rebuild can produce different
bytes. If the artifacts have expired or integrity differs, stop and
investigate. Never replace a published version.

The retry checks both tarballs before writing. An existing version must
match its own tarball's SHA-512 integrity and have provenance. A registry
error stops the job. A retry can repair missing channel updates without
republishing. When a newer version owns the channel, the missing package
publishes under a temporary `backfill-<version>` tag. The job removes that
tag and can resume cleanup after interruption.

## After a release

Consumers pin versions by hand. Bump them when needed:
`nori-sessions: docs/runbooks/bumping-pinned-runtimes.md`.
