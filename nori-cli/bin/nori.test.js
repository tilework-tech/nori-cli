import { describe, it, before, after } from "node:test";
import assert from "node:assert";
import { execFileSync, spawnSync } from "node:child_process";
import {
  chmodSync,
  copyFileSync,
  cpSync,
  mkdirSync,
  mkdtempSync,
  realpathSync,
  rmSync,
  symlinkSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { getTargetTriple } from "./platform.js";

const binDir = path.dirname(fileURLToPath(import.meta.url));

function findOnPath(command) {
  try {
    return execFileSync("sh", ["-c", `command -v ${command}`], {
      encoding: "utf8",
    }).trim();
  } catch {
    return null;
  }
}

const bunOnPath = findOnPath("bun");
const bunPath = bunOnPath ? realpathSync(bunOnPath) : null;
const skipWithoutBun = {
  skip: bunPath || process.env.CI ? false : "bun is not installed",
};
const nodeDir = path.dirname(process.execPath);

describe("nori launcher", () => {
  let root;
  let launcherLink;
  let emptyDir;
  let bunOnlyDir;

  function runLauncher(args, env) {
    const { status, stdout, stderr } = spawnSync(launcherLink, args, {
      encoding: "utf8",
      env,
      timeout: 10_000,
    });
    return { status, stdout, stderr };
  }

  before(() => {
    root = mkdtempSync(path.join(tmpdir(), "nori launcher's "));

    const pkgBin = path.join(root, "pkg", "bin");
    mkdirSync(pkgBin, { recursive: true });
    copyFileSync(path.join(binDir, "nori.js"), path.join(pkgBin, "nori.js"));
    copyFileSync(
      path.join(binDir, "platform.js"),
      path.join(pkgBin, "platform.js"),
    );
    chmodSync(path.join(pkgBin, "nori.js"), 0o755);
    writeFileSync(
      path.join(root, "pkg", "package.json"),
      JSON.stringify({ type: "module", name: "@noriagentic/cli" }),
    );

    const triple = getTargetTriple(process.platform, process.arch);
    const nativeDir = path.join(root, "pkg", "vendor", triple, "nori");
    mkdirSync(nativeDir, { recursive: true });
    const nativeBinary = path.join(nativeDir, "nori");
    writeFileSync(
      nativeBinary,
      '#!/bin/sh\necho "bun=${NORI_MANAGED_BY_BUN:-} npm=${NORI_MANAGED_BY_NPM:-} package=${NORI_NPM_PACKAGE:-}"\nprintf \'%s\\n\' "$@"\n',
    );
    chmodSync(nativeBinary, 0o755);

    const globalBin = path.join(root, "global-bin");
    mkdirSync(globalBin);
    launcherLink = path.join(globalBin, "nori");
    symlinkSync(path.join(pkgBin, "nori.js"), launcherLink);

    emptyDir = path.join(root, "empty");
    mkdirSync(emptyDir);
    if (bunPath) {
      bunOnlyDir = path.join(root, "bun-only");
      mkdirSync(bunOnlyDir);
      symlinkSync(bunPath, path.join(bunOnlyDir, "bun"));
    }
  });

  after(() => {
    rmSync(root, { recursive: true, force: true });
  });

  it("runs the native binary through node when node is on PATH", () => {
    const output = runLauncher(["--version"], {
      PATH: `${nodeDir}:${emptyDir}`,
      NORI_MANAGED_BY_BUN: "1",
      NORI_NPM_PACKAGE: "nori-ai-cli",
    });

    assert.deepStrictEqual(output, {
      status: 0,
      stdout: "bun= npm=1 package=@noriagentic/cli\n--version\n",
      stderr: "",
    });
  });

  it("prefers node when both node and bun are on PATH", skipWithoutBun, () => {
    const output = runLauncher(["--version"], {
      PATH: `${bunOnlyDir}:${nodeDir}`,
    });

    assert.deepStrictEqual(output, {
      status: 0,
      stdout: "bun= npm=1 package=@noriagentic/cli\n--version\n",
      stderr: "",
    });
  });

  it("recognizes a Bun global install even when Node runs it", () => {
    const globalDir = path.join(root, ".bun", "install", "global");
    const scopedDir = path.join(globalDir, "node_modules", "@noriagentic");
    mkdirSync(scopedDir, { recursive: true });
    const install = path.join(scopedDir, "cli");
    cpSync(path.join(root, "pkg"), install, { recursive: true });
    const output = execFileSync(
      path.join(install, "bin", "nori.js"),
      ["--version"],
      {
        encoding: "utf8",
        env: { HOME: realpathSync(root), PATH: nodeDir },
      },
    );
    assert.strictEqual(
      output,
      "bun=1 npm= package=@noriagentic/cli\n--version\n",
    );
  });

  it("falls back to bun when node is not on PATH", skipWithoutBun, () => {
    const output = runLauncher(["exec", "hi there", ""], {
      PATH: bunOnlyDir,
      NORI_MANAGED_BY_NPM: "1",
      NORI_NPM_PACKAGE: "nori-ai-cli",
    });

    assert.deepStrictEqual(output, {
      status: 0,
      stdout: "bun=1 npm= package=@noriagentic/cli\nexec\nhi there\n\n",
      stderr: "",
    });
  });

  it("fails with a clear message when neither node nor bun is on PATH", () => {
    assert.deepStrictEqual(runLauncher(["--version"], { PATH: emptyDir }), {
      status: 127,
      stdout: "",
      stderr: "nori: node or bun is required on PATH\n",
    });
  });
});
