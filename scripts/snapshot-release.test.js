import { expect, test } from "bun:test";
import { execFileSync } from "node:child_process";
import { mkdtempSync, mkdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const workflow = Bun.YAML.parse(
  await Bun.file(".github/workflows/nori-release.yml").text(),
);
const version = "7.4.0-next.2";
const tag = `nori-v${version}`;
const file = "nori-rs/Cargo.toml";
const original =
  '[workspace.package]\nversion = "0.0.0"\n# café\n[dependencies.fixture]\nversion = "1"\n\n';
const expected = original.replace("0.0.0", version);

test("snapshot tag contains the versioned manifest and retries require the same build", async () => {
  const cwd = mkdtempSync(join(tmpdir(), "nori-snapshot-"));
  const env = {
    PATH: process.env.PATH,
    HOME: process.env.HOME,
    GH_CONFIG_DIR: cwd,
    GH_NO_UPDATE_NOTIFIER: "1",
    GH_TOKEN: "fixture",
    GH_ENTERPRISE_TOKEN: "fixture",
    GITHUB_STEP_SUMMARY: join(cwd, "summary"),
    GIT_CONFIG_GLOBAL: "/dev/null",
    GIT_CONFIG_NOSYSTEM: "1",
    GIT_AUTHOR_NAME: "Test",
    GIT_AUTHOR_EMAIL: "test@example.invalid",
    GIT_COMMITTER_NAME: "Test",
    GIT_COMMITTER_EMAIL: "test@example.invalid",
  };
  const git = (...args) =>
    execFileSync("git", args, { cwd, env, encoding: "utf8" }).trim();
  git("init", "-q");
  mkdirSync(join(cwd, "nori-rs"));
  writeFileSync(join(cwd, file), original);
  git("add", file);
  git("commit", "-qm", "fixture");
  const base = git("rev-parse", "HEAD");
  let content, target, tagged;
  const writes = [];
  let corrupt = false;
  let lookupStatus = 404;

  // Let gh serialize the actual requests. Store blobs, trees and commits in
  // the temporary repository. The annotated tag and ref stay in memory.
  const server = Bun.serve({
    hostname: "127.0.0.1",
    port: 0,
    async fetch(req) {
      const url = new URL(req.url);
      const path = url.pathname.replace("/repos/fixture/cli/", "");
      const body = req.method === "POST" ? await req.json() : {};
      if (req.method === "POST") writes.push(path);
      if (path === "git/blobs") {
        content = body.content;
        writeFileSync(
          join(cwd, "blob"),
          corrupt ? "@-" : content,
          body.encoding,
        );
        return Response.json({ sha: git("hash-object", "-w", "blob") });
      }
      if (path === "git/trees") {
        const index = { ...env, GIT_INDEX_FILE: join(cwd, "api-index") };
        const treeGit = (...args) =>
          execFileSync("git", args, {
            cwd,
            env: index,
            encoding: "utf8",
          }).trim();
        treeGit("read-tree", body.base_tree);
        for (const item of body.tree)
          treeGit(
            "update-index",
            "--add",
            "--cacheinfo",
            item.mode,
            item.sha,
            item.path,
          );
        return Response.json({ sha: treeGit("write-tree") });
      }
      if (path === "git/commits")
        return Response.json({
          sha: git(
            "commit-tree",
            body.tree,
            "-p",
            body.parents[0],
            "-m",
            body.message,
          ),
        });
      if (path === "git/tags") {
        target = body.object;
        return Response.json({ sha: "annotated" });
      }
      if (
        path === "git/refs" &&
        body.ref === `refs/tags/${tag}` &&
        body.sha === "annotated"
      ) {
        tagged = target;
        return Response.json({ ref: body.ref });
      }
      if (path === `git/ref/tags/${tag}` && req.method === "GET") {
        if (tagged) return Response.json({ object: { sha: "annotated" } });
        // Only the lookup loses its connection. Any subsequent writes still reach us.
        if (lookupStatus === "disconnect")
          return Response.redirect("http://127.0.0.1:0/", 307);
        return Response.json(
          { message: "fixture 404" },
          { status: lookupStatus },
        );
      }
      if (path === `commits/refs/tags/${tag}` && tagged)
        return Response.json({
          sha: tagged,
          commit: { tree: { sha: git("rev-parse", tagged + "^{tree}") } },
          parents: [{ sha: git("rev-parse", tagged + "^") }],
        });
      return new Response("Unexpected request", { status: 500 });
    },
  });
  try {
    const step = workflow.jobs["create-next-tag"].steps.find((s) => s.run);
    const command = step.run
      .replaceAll("${{ github.repository }}", "fixture/cli")
      .replaceAll("${{ needs.validate.outputs.version }}", version)
      .replaceAll("${{ needs.validate.outputs.tag_name }}", tag);
    async function run() {
      git("reset", "--hard", "HEAD");
      const proc = Bun.spawn(
        [
          "bash",
          "-eo",
          "pipefail",
          "-c",
          `
        gh() {
          [[ "$1" == api && "$2" == repos/fixture/cli/* ]] || return 1
          command gh api "http://127.0.0.1:${server.port}/$2" "\${@:3}"
        }
        ${command}`,
        ],
        { cwd, env, stderr: "pipe" },
      );
      const code = await proc.exited;
      const log =
        (await new Response(proc.stdout).text()) +
        (await new Response(proc.stderr).text());
      return { code, log };
    }
    for (lookupStatus of [403, 503, "disconnect"]) {
      const failed = await run();
      expect(writes, `lookup ${lookupStatus}`).toEqual([]);
      expect(failed.code, failed.log).not.toBe(0);
    }
    lookupStatus = 404;
    const first = await run();
    expect(content).toBe(expected);
    expect(first.code, first.log).toBe(0);
    const recovered = execFileSync("git", ["show", `${tagged}:${file}`], {
      cwd,
      env,
      encoding: "utf8",
    });
    expect(recovered).toBe(expected);
    expect(Bun.TOML.parse(recovered).workspace.package.version).toBe(version);
    writes.length = 0;
    const retry = await run();
    expect(retry.code, retry.log).toBe(0);
    const good = tagged;
    tagged = git(
      "commit-tree",
      base + "^{tree}",
      "-p",
      base,
      "-m",
      "stale manifest",
    );
    await expectConflict();
    tagged = git(
      "commit-tree",
      good + "^{tree}",
      "-p",
      good,
      "-m",
      "wrong parent",
    );
    await expectConflict();
    expect(writes).toEqual([]);

    async function expectConflict() {
      const result = await run();
      expect(result.code).not.toBe(0);
      expect(result.log).toContain("different build");
    }

    tagged = undefined;
    corrupt = true;
    const invalid = await run();
    expect(invalid.code).not.toBe(0);
    expect(invalid.log).toContain("differs from the versioned checkout");
    expect(tagged).toBeUndefined();
  } finally {
    server.stop(true);
    rmSync(cwd, { recursive: true, force: true });
  }
}, 30000);
