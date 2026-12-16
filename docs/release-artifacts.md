# Release artifacts contract

This spec defines what a Nori CLI release publishes: version numbers, git
tags, npm dist-tags, GitHub release assets, and their layout. Other projects
download and pin these artifacts, so the names and layout are a contract.

The [release workflow](../.github/workflows/nori-release.yml) uses
[create_nori_release](../scripts/create_nori_release) for version selection
and [npm_release.py](../scripts/npm_release.py) to pack and publish the CLI.

Consumers:

| Consumer | What it downloads | How it pins |
|---|---|---|
| Nori Sessions machine bootstrap (`nori-sessions: broker/server/bootstrap/install-base.sh`) | `nori-<version>-linux-x86_64.tar.gz` from the GitHub release | `NORI_CLI_VERSION` plus the archive's SHA-256 |
| Nori Native (`nori-sessions: native/nori.lock.json`) | `nori-ai-cli-<version>.tgz` from the npm registry | npm `integrity` (SHA-512) plus each binary's SHA-256 |
| npm and Bun users | `@noriagentic/cli` or `nori-ai-cli` by dist-tag or version | The package manager |
| The TUI update check (`nori-rs/tui/src/nori/updates.rs`) | GitHub `releases/latest` | Reads the `nori-v` tag name |

How consumers bump their pins:
`nori-sessions: docs/runbooks/bumping-pinned-runtimes.md`. How to cut a
release: [runbooks/releasing.md](runbooks/releasing.md).

## Versions

A version is `X.Y.Z` or `X.Y.Z-<label>.N`, where `X`, `Y`, `Z`, and `N` are
integers and `<label>` is letters only. The workflow and the script reject any
other form.

| Kind | Form | Example | How the number is chosen |
|---|---|---|---|
| Stable | `X.Y.Z` | `0.30.0` | `--publish-release` bumps the minor of the latest stable tag. `--version` sets any version. |
| Snapshot | `X.Y.Z-next.N` | `0.30.0-next.6` | `X.Y.Z` is the latest stable tag. `N` is one more than the highest existing `X.Y.Z-next.*` tag. |
| Alpha | `X.Y.0-alpha.N` | `0.31.0-alpha.1` | `X.Y.0` is the next minor after the latest stable tag. `N` counts up from 1. |

Rules:

- Git tags are the source of truth for numbering. The script lists them with
  `git ls-remote --tags origin 'refs/tags/nori-v*'`. GitHub releases and npm
  are not consulted.
- "Latest stable" is the highest `X.Y.Z` tag without a `-` suffix. A stable
  tag counts even when its release workflow failed.
- A version with a `-` suffix is a prerelease.
- Numbers can have gaps. A snapshot whose run failed after its tag was created
  still uses up its `N`.
- The binary reports its version through `nori --version`. The version is
  written into `nori-rs/Cargo.toml` at release time. On `main` that field is
  the placeholder `0.0.0`.

## Git tags

- The tag name is `nori-v<version>`, for example `nori-v0.30.0` or
  `nori-v0.30.0-next.6`.
- The tag is an annotated tag with the message `Nori release <version>`.
- The tag points to a **synthetic commit** whose parent is the selected commit
  on `main` and whose only change sets the first `version = "..."` line of
  `nori-rs/Cargo.toml`. Its message is `Release <version>`. The commit is on
  no branch.
- For tags created by `scripts/create_nori_release`, the workflow builds the
  pushed commit. This includes snapshots created with `--publish-next`.
- For automatic snapshots, validation pins the pushed SHA. Manual snapshot
  runs pin the SHA of `main` at validation. The build and npm jobs check out
  that SHA, and `create-next-tag` uses it as the synthetic commit's parent.

## Channels and npm dist-tags

Install with `npm i -g @noriagentic/cli`. The legacy name `nori-ai-cli`
remains available. Choose one per global install directory because both own
the `nori` and `nori-ai-cli` commands. The
[TUI updater](../nori-rs/tui/src/nori/update_action.rs) targets `@latest`
for the package that launched the CLI, regardless of the command used.

| Release | Channels advanced for both packages | GitHub release |
|---|---|---|
| Stable | `latest`, then `next` | Normal release |
| Prerelease, including snapshots and alphas | `next` only | Prerelease |

- A push to `main` that touches `nori-rs/`, `nori-cli/`, `scripts/`, or the
  release workflow triggers a snapshot.
- Channel order compares major, minor and patch numerically. Within one
  base version, an alpha precedes stable and a snapshot follows stable.
  For example, retrying `2.3.0` preserves `next` at `2.3.0-next.10`.
  Snapshot counters compare numerically.
- If the target channel has advanced, the workflow publishes a missing
  older version under `backfill-<version>` and removes that temporary tag.
  A retry can finish the cleanup without republishing.
- Dist-tags move. Versions do not. A consumer that needs a fixed build pins a
  version, never a dist-tag.
- The update check reads GitHub `releases/latest`, which skips prereleases.
  It never offers a snapshot.

## GitHub release

The workflow creates the GitHub release only after both npm packages and
their channel updates succeed.

- Name: `Nori <version>`.
- Prerelease flag: set when the version has a `-` suffix.
- Body: a changelog (from `git-cliff --latest` when the runner has it,
  otherwise `git log` since the previous tag), then
  `nori-rs/nori-config/data/harness-compat-release-note.md`, then the
  `npm i -g @noriagentic/cli@<version>` line and the legacy package name.

### Assets

| Asset | Contents |
|---|---|
| `nori-<version>-linux-x86_64.tar.gz` | Linux x86_64 binary |
| `nori-<version>-linux-arm64.tar.gz` | Linux arm64 binary |
| `nori-<version>-darwin-arm64.tar.gz` | macOS Apple silicon binary |
| `nori-<version>-darwin-x86_64.tar.gz` | macOS Intel binary |
| `noriagentic-cli-<version>.tgz` | The tarball published as `@noriagentic/cli` |
| `nori-ai-cli-<version>.tgz` | The tarball published as `nori-ai-cli` |

No other assets are published. There is no checksum file and no signature
file.

### Archive layout

Each `nori-<version>-<platform>.tar.gz` is a gzip tar with exactly one file:

```text
./
./nori/
./nori/nori        the native binary
```

Consumers extract the archive and install `nori/nori` with mode `0755`. The
archive does not guarantee the execute bit.

### npm package layout

Both tarballs come from the same staging directory. Only `name` in
`package.json` differs. The version, launcher, README, native binaries and
file modes match.

```text
package/
  package.json                 "version" set to the release version
  README.md                    the repo root README.md
  bin/nori.js                  launcher; the `nori` and `nori-ai-cli` commands
  bin/platform.js              maps Node's platform and arch to a target triple
  vendor/<target-triple>/nori/nori    one native binary per target (mode 0755)
```

`bin/nori.js` starts as a shell script. It runs itself with `node` when
`node` is on `PATH`, else with `bun`. When neither is on `PATH`, it prints
`nori: node or bun is required on PATH` and exits with code 127.

The [launcher](../nori-cli/bin/nori.js) reads `name` from its own
`package.json` and passes it to the binary as `NORI_NPM_PACKAGE`. It checks
the global install location before using runtime and environment hints to
identify the package manager. It clears inherited manager flags and sets
either `NORI_MANAGED_BY_BUN=1` or `NORI_MANAGED_BY_NPM=1`.

The launcher runs `vendor/<target-triple>/nori/nori` with the same arguments.
It adds `vendor/<target-triple>/path/` to `PATH` when that folder exists.
It forwards `SIGINT`, `SIGTERM`, and `SIGHUP` to the binary and exits with the
binary's exit code or signal.

The launcher tests run with `node --test bin/*.test.js` from `nori-cli/`. CI
runs them on Linux and macOS with Node and Bun installed
(`.github/workflows/npm-launcher.yml`). Prettier skips `bin/nori.js` because
it would break the shell line at the top.

## Platform targets

| Rust target triple | Archive `<platform>` | npm `os` / `cpu` | Build runner |
|---|---|---|---|
| `x86_64-unknown-linux-musl` | `linux-x86_64` | `linux` / `x64` | Ubuntu 24.04 x86_64 |
| `aarch64-unknown-linux-musl` | `linux-arm64` | `linux` / `arm64` | Ubuntu 24.04 arm64 |
| `aarch64-apple-darwin` | `darwin-arm64` | `darwin` / `arm64` | macOS 15 |
| `x86_64-apple-darwin` | `darwin-x86_64` | `darwin` / `x64` | macOS 15 |

- The Linux binaries are statically linked against musl. They run on any
  Linux distribution of that architecture.
- The toolchain is Rust 1.90.0. The build is
  `cargo build --release --target <triple> -p nori-cli`.
- Windows and Android are not built.

## Integrity

- Each public package has its own SHA-512 `integrity` and provenance
  attestation. The workflow uses npm trusted publishing (OIDC) for both
  publication and tag changes.
- Before writing to npm, the workflow checks both tarball identities and
  reads both packages' registry metadata. A retry skips an existing version
  only if its integrity matches that package's staged tarball and npm lists
  provenance. A mismatch or a failed lookup stops the release.
- GitHub reports a SHA-256 `digest` for each release asset through its API.
- Nori publishes no checksum file of its own. A consumer that pins an
  artifact computes or records its own SHA-256 and checks it on download.

## What never changes

Once a version is published (its npm version or its GitHub release exists):

- The tag `nori-v<version>` exists and points to the same commit.
- The GitHub release and every asset listed above stay, with the same bytes.
- The npm version stays, with the same bytes. npm forbids republishing a
  version.
- Asset names, the archive layout, the npm package layout, and the target
  triples keep the forms above. A change to any of them is a breaking change
  for consumers and is made only together with the consumers.

These rules hold for snapshots as well as stable releases.

What can change:

- The `latest` and `next` dist-tags, and GitHub's "latest release".
- The release body text.

## Where `main` differs

- Nothing enforces immutability. The repo has no tag ruleset, so a tag,
  release, or asset can still be deleted or replaced by hand.
- The release archives store `nori/nori` without the execute bit, because
  workflow artifacts drop file modes and only the npm staging step restores
  them.
- The workflow header and `create_nori_release --help` still call snapshots
  "for testing" and "for internal testing".
- `nori-cli/package.json` lists `android` in `os` and `bin/platform.js` maps
  Android and Windows triples, but no Android or Windows binary is shipped. An
  Android install succeeds and then fails to start.
