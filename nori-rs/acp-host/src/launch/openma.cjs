// npm exec puts the chosen packages' .bin directory on PATH. OpenMA ignores its
// co-installed SDK unless we explicitly select it. Use the same process for ACP stdio.
const fs = require("node:fs");
const path = require("node:path");
const { pathToFileURL } = require("node:url");

const modules = process.env.PATH.split(path.delimiter)
  .filter((dir) => path.basename(dir) === ".bin")
  .map((dir) => path.dirname(dir))
  .find((dir) => fs.existsSync(path.join(dir, "@openma/pi-acp/package.json")));
if (!modules)
  throw new Error("npm exec did not provide @openma/pi-acp on PATH");

const adapter = path.join(modules, "@openma/pi-acp");
const entry = path.join(
  adapter,
  require(path.join(adapter, "package.json")).bin["openma-pi-acp"],
);
process.env.PI_ACP_PI_PACKAGE_DIR ??= modules;
process.argv.splice(1, 0, entry);
import(pathToFileURL(entry).href);
