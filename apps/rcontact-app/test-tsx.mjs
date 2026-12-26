// Runs the .tsx component tests: bundles them with rolldown (Node cannot load .tsx),
// then runs the bundles with Node's test runner. node_modules is skipped by the test
// runner's file search, so the bundles go to a folder outside it.
import { spawnSync } from "node:child_process";
import { rmSync } from "node:fs";
import { resolve } from "node:path";

const tests = ["spelling.test", "addressLookup.ui.test", "linkedVaults.ui.test", "vaultPaths.ui.test", "sharedVaults.ui.test"];
const out = resolve(".test-build");
rmSync(out, { recursive: true, force: true });
const run = (cmd, args) => {
  const r = spawnSync(cmd, args, { stdio: "inherit" });
  if (r.status !== 0) process.exit(r.status ?? 1);
};
for (const t of tests) {
  run("rolldown", ["src/" + t + ".tsx", "--platform", "node", "--format", "cjs", "--dir", out, "--entry-file-names", t + ".cjs", "--no-code-splitting", "--logLevel", "silent"]);
}
run(process.execPath, ["--test", ...tests.map((t) => resolve(out, t + ".cjs"))]);
rmSync(out, { recursive: true, force: true });
