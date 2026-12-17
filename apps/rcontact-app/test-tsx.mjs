// Runs the .tsx component tests: bundles them with rolldown (Node cannot load .tsx),
// then runs the bundle with Node's test runner. node_modules is skipped by the test
// runner's file search, so the bundle goes to a folder outside it.
import { spawnSync } from "node:child_process";
import { rmSync } from "node:fs";
import { resolve } from "node:path";

const out = resolve(".test-build");
rmSync(out, { recursive: true, force: true });
const run = (cmd, args) => {
  const r = spawnSync(cmd, args, { stdio: "inherit" });
  if (r.status !== 0) process.exit(r.status ?? 1);
};
run("rolldown", ["src/spelling.test.tsx", "--platform", "node", "--format", "cjs", "--dir", out, "--entry-file-names", "spelling.test.cjs", "--no-code-splitting", "--logLevel", "silent"]);
run(process.execPath, ["--test", resolve(out, "spelling.test.cjs")]);
rmSync(out, { recursive: true, force: true });
