// Run from any directory. Only the local Cargo graph is inspected.
const assert = require("node:assert/strict");
const { execFileSync } = require("node:child_process");
const path = require("node:path");

function cargo(...args) {
  return execFileSync("cargo", [...args, "--locked", "--offline"], {
    cwd: path.resolve(__dirname, ".."),
    encoding: "utf8",
  });
}
const metadata = JSON.parse(cargo("metadata", "--no-deps", "--format-version", "1"));
const source = name => {
  const pkg = metadata.packages.find(p => p.name === name);
  assert.ok(pkg, "Missing workspace package " + name);
  return pkg;
};
const desktop = source("bili-comments");
const backend = source("bili-backend");
assert.ok(desktop.targets.some(t => t.kind.includes("bin")));
assert.ok(backend.targets.some(t => t.kind.includes("lib")));
assert.equal(desktop.version, backend.version, "Desktop and backend versions differ");
const expected = process.argv[2];
if (expected !== undefined) {
  assert.equal(expected, "v" + desktop.version, "Release tag must match Cargo");
  const changelog = require("node:fs").readFileSync(path.resolve(__dirname, "../CHANGELOG.md"), "utf8");
  assert.ok(changelog.split(/\r?\n/).some(line => line.startsWith("## [" + desktop.version + "]")),
    "Missing changelog entry for release");
}
const dependencies = desktop.dependencies.filter(d => d.kind === null).map(d => d.name);
assert.ok(dependencies.includes(backend.name));
for (const dep of ["rusqlite", "ureq", "webview2-com", "csv", "image"]) {
  assert.ok(!dependencies.includes(dep), dep + " belongs in the backend");
}
const tree = cargo("tree", "-p", backend.name, "--prefix", "none", "-e", "normal,build,dev");
assert.doesNotMatch(tree, /^(cpui|bili-comments) /m);
console.log("通过：桌面程序依赖本地后端，后端独立于 CPUI，前端没有直接引入数据库或采集库");
