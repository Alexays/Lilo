// Checks a packaged Lilo on a throwaway folder, home and keychain: make app-check. First the packaged example in a
// copy of the package, out of sight, then the package's own program, whose window shows for a few seconds.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import * as fs from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { basename, dirname, join } from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as sleep } from "node:timers/promises";

const [program, app] = process.argv.slice(2);
const root = fs.realpathSync(fs.mkdtempSync(join(tmpdir(), "lp-")));
const home = join(root, "home");
// The system unlocks one named login its own way.
const keychain = join(home, "Library/Keychains/example.keychain-db");
fs.mkdirSync(dirname(keychain), { recursive: true });
fs.mkdirSync(join(home, "Library/Preferences"));
// Read once the shell integration is.
fs.writeFileSync(join(home, ".zlogin"), 'print -r -- "$_lilo_dir ${+functions[_lilo_precmd]}" >> $HOME/shells\n');

let visits = 0;
const server = createServer((request, response) => {
  if (request.url === "/page") visits += 1;
  response.setHeader("Content-Type", "text/html");
  response.end("<title>Packaged</title>A page");
});
await new Promise((ready) => server.listen(0, "127.0.0.1", ready));

// No USER: login(1) would give the shells the real home of that account.
const env = (data) => ({
  HOME: home,
  LILO_PROFILE: join(root, data),
  PACKAGED_URL: `http://127.0.0.1:${server.address().port}/page`,
  RUST_BACKTRACE: "1",
  PATH: "/usr/bin:/bin:/usr/sbin:/sbin",
  SHELL: "/bin/zsh",
  TMPDIR: root,
});
const shells = () => fs.readFileSync(join(home, "shells"), "utf8").trim().split("\n");
const integration = (at) => `${fs.realpathSync(at)}/Contents/Resources/shell-integration/zsh 1`;

async function until(what, done) {
  for (let left = 300; ; left -= 1) {
    if (await done()) return;
    assert.ok(left, what);
    await sleep(100);
  }
}

/** The tools `lilo-mcp` of `at` lists, or null when Lilo does not answer it. */
async function tools(at, data) {
  const child = spawn(join(at, "Contents/MacOS/lilo-mcp"), { env: env(data), stdio: ["pipe", "pipe", "inherit"] });
  const say = (message) => child.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", ...message })}\n`);
  const params = { protocolVersion: "2025-06-18", capabilities: {}, clientInfo: { name: "packaged-check", version: "1" } };
  say({ id: 1, method: "initialize", params });
  try {
    for await (const line of createInterface({ input: child.stdout })) {
      const { id, error, result } = JSON.parse(line);
      if (error) return null;
      if (id === 1) say({ id: 2, method: "tools/list" });
      if (id === 2) return result.tools;
    }
    return null;
  } finally {
    child.kill();
  }
}

// What the system reads of the actions Lilo answers.
const actions = fs.readFileSync(join(app, "Contents/Resources/Metadata.appintents/extract.actionsdata"), "utf8");
const intents = JSON.parse(fs.readFileSync("crates/lilo-app/intents.json", "utf8"));
for (const { type } of [...intents.actions, ...intents.lists, intents.focus]) {
  assert.ok(actions.includes(`"${type}"`), `the package does not describe ${type}`);
}

let lilo;
try {
  // An app of its own identifier, so that the system never takes one for the other.
  const copy = join(root, "Probe.app");
  execFileSync("cp", ["-Rc", app, copy]);
  fs.copyFileSync(program, join(copy, "Contents/MacOS/Lilo"));
  execFileSync("strip", ["-S", join(copy, "Contents/MacOS/Lilo")], { stdio: "ignore" });
  const plist = join(copy, "Contents/Info.plist");
  execFileSync("plutil", ["-replace", "CFBundleIdentifier", "-string", "com.example.lilo-packaged-check", plist]);
  execFileSync("codesign", ["--force", "--sign", "-", "--options", "runtime", "--entitlements", "crates/lilo-app/resources/Lilo.entitlements", copy], { stdio: "ignore" });
  const probe = spawn(join(copy, "Contents/MacOS/Lilo"), { env: env("first"), stdio: "inherit" });
  assert.equal(await new Promise((ended) => probe.on("exit", ended)), 0);
  assert.equal(visits, 1);
  assert.deepEqual(new Set(shells()), new Set([integration(copy)]));
  console.log("packaged: a page and DevTools opened, and a shell started with its integration, out of sight");

  // Lilo's own program restores them. It makes its key only for a profile without site storage.
  fs.cpSync(join(root, "first"), join(root, "own"), {
    recursive: true,
    filter: (path) => !["Stitch", "agent.sock"].includes(basename(path)),
  });
  fs.rmSync(join(home, "shells"));
  const security = (...args) => execFileSync("security", args, { env: env("own") });
  security("create-keychain", "-p", "example", keychain);
  security("default-keychain", "-s", keychain);
  security("set-keychain-settings", keychain);
  security("unlock-keychain", "-p", "example", keychain);
  const started = Date.now();
  lilo = spawn(join(app, "Contents/MacOS/Lilo"), { env: env("own"), stdio: "inherit" });
  await until("Lilo did not load its page", () => visits === 2);
  console.log(`packaged: Lilo's own program loaded a page ${Date.now() - started} ms after its start`);
  await until("Lilo did not start its terminal", () => fs.existsSync(join(home, "shells")));
  assert.deepEqual(new Set(shells()), new Set([integration(app)]));
  let listed;
  await until("lilo-mcp has no answer", async () => (listed = await tools(app, "own")));
  assert.ok(listed.some((tool) => tool.name === "tabs_create_mcp"));
  assert.equal(lilo.exitCode, null);
  console.log(`packaged: its shell has the integration, and lilo-mcp lists ${listed.length} tools`);
} finally {
  lilo?.kill();
  server.close();
  await sleep(500);
  fs.rmSync(root, { recursive: true, force: true });
}
