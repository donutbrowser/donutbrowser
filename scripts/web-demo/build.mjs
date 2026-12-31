// Builds the web demo and its pictures for the website.
//   pnpm web-demo <public folder of the website>
import { execFileSync } from "node:child_process";
import fs from "node:fs";
import path from "node:path";

const HERE = import.meta.dirname;
const target = process.argv[2];
if (!target) {
  console.error(
    "Name the public folder of the website: pnpm web-demo <folder>",
  );
  process.exit(1);
}
const demo = path.resolve(target, "demo");
const run = (command, args) =>
  execFileSync(command, args, {
    cwd: path.join(HERE, "../.."),
    stdio: "inherit",
  });
// A build that fails leaves the demo that is there.
const next = `${demo}.next`;
// The app first: it empties the folder. Then the windows over it.
for (const config of ["vite.config.ts", "stage/vite.config.ts"]) {
  run("node_modules/.bin/vite", [
    "build",
    "--config",
    path.join(HERE, config),
    "--outDir",
    next,
  ]);
}
fs.rmSync(demo, { recursive: true, force: true });
fs.renameSync(next, demo);
if (!process.argv.includes("--no-pictures")) {
  run("node", [
    path.join(HERE, "stills.mjs"),
    demo,
    path.resolve(target, "img/demo"),
  ]);
}
