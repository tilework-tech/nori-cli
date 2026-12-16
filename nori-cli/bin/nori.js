#!/bin/sh
":" //; for r in node bun; do command -v "$r" >/dev/null && exec "$r" "$0" "$@"; done; echo "nori: node or bun is required on PATH" >&2; exit 127
// Unified entry point for the Nori CLI. The two lines above are a shell/JS
// polyglot: sh re-runs this file with node, or with bun when node is missing;
// JS reads line 2 as a string expression followed by a comment.

import { spawn } from "node:child_process";
import { existsSync, readFileSync } from "fs";
import { homedir } from "node:os";
import path from "path";
import { fileURLToPath } from "url";
import { getTargetTriple } from "./platform.js";

// __dirname equivalent in ESM
const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);

const { platform, arch } = process;

const targetTriple = getTargetTriple(platform, arch);

if (!targetTriple) {
  throw new Error(`Unsupported platform: ${platform} (${arch})`);
}

const vendorRoot = path.join(__dirname, "..", "vendor");
const archRoot = path.join(vendorRoot, targetTriple);
const noriBinaryName = process.platform === "win32" ? "nori.exe" : "nori";
const binaryPath = path.join(archRoot, "nori", noriBinaryName);

// Use an asynchronous spawn instead of spawnSync so that Node is able to
// respond to signals (e.g. Ctrl-C / SIGINT) while the native binary is
// executing. This allows us to forward those signals to the child process
// and guarantees that when either the child terminates or the parent
// receives a fatal signal, both processes exit in a predictable manner.

function getUpdatedPath(newDirs) {
  const pathSep = process.platform === "win32" ? ";" : ":";
  const existingPath = process.env.PATH || "";
  const updatedPath = [
    ...newDirs,
    ...existingPath.split(pathSep).filter(Boolean),
  ].join(pathSep);
  return updatedPath;
}

/**
 * Use heuristics to detect the package manager that was used to install Nori
 * in order to give the user a hint about how to update it.
 */
function detectPackageManager() {
  // A global package can run under a different runtime from its installer.
  const bunRoot = process.env.BUN_INSTALL || path.join(homedir(), ".bun");
  const bunGlobal =
    process.env.BUN_INSTALL_GLOBAL_DIR ||
    path.join(bunRoot, "install", "global");
  if (
    __dirname.startsWith(path.resolve(bunGlobal, "node_modules") + path.sep)
  ) {
    return "bun";
  }
  if (
    __dirname.includes(path.sep + path.join("lib", "node_modules") + path.sep)
  ) {
    return "npm";
  }

  if (process.versions.bun) {
    return "bun";
  }

  const userAgent = process.env.npm_config_user_agent || "";
  if (/\bbun\//.test(userAgent)) {
    return "bun";
  }

  const execPath = process.env.npm_execpath || "";
  if (execPath.includes("bun")) {
    return "bun";
  }

  if (
    process.env.BUN_INSTALL ||
    process.env.BUN_INSTALL_GLOBAL_DIR ||
    process.env.BUN_INSTALL_BIN_DIR
  ) {
    return "bun";
  }

  return userAgent ? "npm" : null;
}

const additionalDirs = [];
const pathDir = path.join(archRoot, "path");
if (existsSync(pathDir)) {
  additionalDirs.push(pathDir);
}
const updatedPath = getUpdatedPath(additionalDirs);

const env = { ...process.env, PATH: updatedPath };
// Both distributions expose both command aliases. Only the installed
// manifest identifies which package the updater should replace.
const manifest = JSON.parse(
  readFileSync(new URL("../package.json", import.meta.url), "utf8"),
);
env.NORI_NPM_PACKAGE = manifest.name;
delete env.NORI_MANAGED_BY_NPM;
delete env.NORI_MANAGED_BY_BUN;
const packageManagerEnvVar =
  detectPackageManager() === "bun"
    ? "NORI_MANAGED_BY_BUN"
    : "NORI_MANAGED_BY_NPM";
env[packageManagerEnvVar] = "1";

const child = spawn(binaryPath, process.argv.slice(2), {
  stdio: "inherit",
  env,
});

child.on("error", (err) => {
  // Typically triggered when the binary is missing or not executable.
  // Re-throwing here will terminate the parent with a non-zero exit code
  // while still printing a helpful stack trace.
  // eslint-disable-next-line no-console
  console.error(err);
  process.exit(1);
});

// Forward common termination signals to the child so that it shuts down
// gracefully. In the handler we temporarily disable the default behavior of
// exiting immediately; once the child has been signaled we simply wait for
// its exit event which will in turn terminate the parent (see below).
const forwardSignal = (signal) => {
  if (child.killed) {
    return;
  }
  try {
    child.kill(signal);
  } catch {
    /* ignore */
  }
};

["SIGINT", "SIGTERM", "SIGHUP"].forEach((sig) => {
  process.on(sig, () => forwardSignal(sig));
});

// When the child exits, mirror its termination reason in the parent so that
// shell scripts and other tooling observe the correct exit status.
// Wrap the lifetime of the child process in a Promise so that we can await
// its termination in a structured way. The Promise resolves with an object
// describing how the child exited: either via exit code or due to a signal.
const childResult = await new Promise((resolve) => {
  child.on("exit", (code, signal) => {
    if (signal) {
      resolve({ type: "signal", signal });
    } else {
      resolve({ type: "code", exitCode: code ?? 1 });
    }
  });
});

if (childResult.type === "signal") {
  // Re-emit the same signal so that the parent terminates with the expected
  // semantics (this also sets the correct exit code of 128 + n).
  process.kill(process.pid, childResult.signal);
} else {
  process.exit(childResult.exitCode);
}
