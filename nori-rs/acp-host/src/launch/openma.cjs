// npm exec puts the chosen packages' .bin directory on PATH. Prefer a
// compatible user-installed Pi (explicit PI_ACP_PI_PACKAGE_DIR, project
// node_modules, or pi on PATH), falling back to the co-installed SDK when
// none is present or the installed copy is outside OpenMA's supported range.
// Use the same process for ACP stdio.
const fs = require("node:fs");
const { createRequire } = require("node:module");
const path = require("node:path");
const { pathToFileURL } = require("node:url");

const PI_PKG = "@earendil-works/pi-coding-agent";
const pathDirs = (process.env.PATH ?? "").split(path.delimiter);
const modules = pathDirs
  .filter((dir) => path.basename(dir) === ".bin")
  .map((dir) => path.dirname(dir))
  .find((dir) => fs.existsSync(path.join(dir, "@openma/pi-acp/package.json")));
if (!modules)
  throw new Error("npm exec did not provide @openma/pi-acp on PATH");

const adapter = path.join(modules, "@openma/pi-acp");
const adapterPkg = require(path.join(adapter, "package.json"));
const entry = path.join(adapter, adapterPkg.bin["openma-pi-acp"]);

const real = (target) => {
  try {
    return fs.realpathSync(target);
  } catch {
    return path.resolve(target);
  }
};
const readPkg = (dir) => {
  try {
    const pkg = JSON.parse(
      fs.readFileSync(path.join(dir, "package.json"), "utf8"),
    );
    return pkg && pkg.name === PI_PKG ? pkg : null;
  } catch {
    return null;
  }
};
const findUp = (start) => {
  let dir = path.resolve(start);
  for (let i = 0; i < 64; i += 1) {
    if (readPkg(dir)) return dir;
    const parent = path.dirname(dir);
    if (parent === dir) return null;
    dir = parent;
  }
  return null;
};
const fromExec = (file) => {
  const up = findUp(path.dirname(real(file)));
  if (up) return up;
  try {
    if (fs.statSync(file).size > 65536) return null;
    const text = fs
      .readFileSync(file, "utf8")
      .replace(/%~dp0/gi, path.dirname(file).replace(/\\/g, "\\\\"));
    const match =
      /([^\s"'<>]*?)([/\\])@earendil-works([/\\])pi-coding-agent/.exec(text);
    if (match) {
      const candidate = path.resolve(
        path.dirname(file),
        `${match[1]}${match[2]}@earendil-works${match[3]}pi-coding-agent`,
      );
      if (readPkg(candidate)) return candidate;
    }
  } catch {}
  return null;
};

const bundledBin = real(path.join(modules, ".bin"));
const bundledPi = real(path.join(modules, ...PI_PKG.split("/")));
const userPathDirs = pathDirs.filter((dir) => dir && real(dir) !== bundledBin);
process.env.PATH = userPathDirs.join(path.delimiter);

if (!process.env.PI_ACP_PI_PACKAGE_DIR) {
  const range = adapterPkg.peerDependencies?.[PI_PKG];
  const semver = range
    ? createRequire(path.join(adapter, "package.json"))("semver")
    : null;
  const candidates = [];

  // 1. Project-local node_modules (walk up from cwd).
  let dir = path.resolve(process.cwd());
  for (let i = 0; i < 64; i += 1) {
    const candidate = path.join(dir, "node_modules", ...PI_PKG.split("/"));
    if (readPkg(candidate)) {
      candidates.push(candidate);
      break;
    }
    const parent = path.dirname(dir);
    if (parent === dir) break;
    dir = parent;
  }

  // 2. Direct `pi` executable on the user's PATH (excluding npx's bundled .bin).
  for (const binDir of userPathDirs) {
    for (const name of ["pi", "pi.cmd", "pi.exe", "pi.bat", "pi.ps1"]) {
      const exe = path.join(binDir, name);
      if (!fs.existsSync(exe)) continue;
      const pkgDir = fromExec(exe);
      if (pkgDir) candidates.push(pkgDir);
    }
  }

  let selected = null;
  for (const candidate of candidates) {
    if (real(candidate) === bundledPi) continue;
    const pkg = readPkg(candidate);
    if (!pkg) continue;
    if (!semver || !range || semver.satisfies(pkg.version, range)) {
      selected = candidate;
      break;
    }
    process.stderr.write(
      `[nori] Ignoring incompatible Pi ${pkg.version} at ${candidate} (requires ${range}); falling back to bundled Pi.\n`,
    );
  }
  process.env.PI_ACP_PI_PACKAGE_DIR = selected ?? modules;
}

process.argv.splice(1, 0, entry);
import(pathToFileURL(entry).href);
