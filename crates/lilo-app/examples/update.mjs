// Updates an ad hoc app of the update example from build 1 to 2 in a temporary folder: make app-rs-update-test.
import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { generateKeyPairSync, sign } from "node:crypto";
import * as fs from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";

const programs = process.argv[2];
const root = fs.realpathSync(fs.mkdtempSync(join(tmpdir(), "lilo-update-")));
const data = join(root, "data");
const app = join(root, "Example.app");
fs.mkdirSync(data);

const { publicKey, privateKey } = generateKeyPairSync("ed25519");
const key = publicKey.export({ format: "der", type: "spki" }).subarray(-32).toString("base64");
const signature = (bytes) => sign(null, bytes, privateKey).toString("base64");

let archive;
let feed;
const server = createServer((request, response) => {
  response.end(request.url === "/appcast.xml" ? feed : archive);
});
await new Promise((ready) => server.listen(0, "127.0.0.1", ready));
const origin = `http://127.0.0.1:${server.address().port}`;

function bundle(at, build) {
  const resources = join(at, "Contents/Resources");
  fs.mkdirSync(join(at, "Contents/MacOS"), { recursive: true });
  fs.mkdirSync(resources);
  fs.copyFileSync(join(programs, "examples/update"), join(at, "Contents/MacOS/Example"));
  execFileSync("strip", ["-S", join(at, "Contents/MacOS/Example")]);
  fs.copyFileSync(join(programs, "icudtl.dat"), join(resources, "icudtl.dat"));
  fs.cpSync("build/chrome-ui", join(resources, "chrome-ui"), { recursive: true });
  const about = { build, data, feed: `${origin}/appcast.xml`, key };
  fs.writeFileSync(join(resources, "package.json"), JSON.stringify(about));
  fs.writeFileSync(
    join(at, "Contents/Info.plist"),
    `<?xml version="1.0" encoding="UTF-8"?><plist version="1.0"><dict>
<key>CFBundleIdentifier</key><string>com.example.lilo-update-test</string>
<key>CFBundleExecutable</key><string>Example</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleVersion</key><string>${build}</string>
<key>LSUIElement</key><true/></dict></plist>`,
  );
  execFileSync("codesign", ["--force", "--sign", "-", "--timestamp=none", at]);
}

function offer(build, enclosed) {
  const content = `<?xml version="1.0"?><rss><channel><item>
<sparkle:version>${build}</sparkle:version><sparkle:shortVersionString>1.${build}</sparkle:shortVersionString>
<sparkle:minimumSystemVersion>26.0</sparkle:minimumSystemVersion>
<enclosure url="${origin}/Example.dmg" length="${archive.length}" sparkle:edSignature="${enclosed}"/>
</item></channel></rss>`;
  feed = `${content}<!-- sparkle-signatures:\nedSignature: ${signature(Buffer.from(content))}\n-->\n`;
}

// Not execFileSync, which would hold the server above.
async function run(step) {
  fs.rmSync(join(data, "alerts"), { force: true });
  const child = spawn(join(app, "Contents/MacOS/Example"), { env: { ...process.env, UPDATE_TEST: step }, stdio: "inherit" });
  const code = await new Promise((ended) => child.on("exit", ended));
  assert.equal(code, 0, step);
  return fs.readFileSync(join(data, "alerts"), "utf8");
}
const installed = () => JSON.parse(fs.readFileSync(join(app, "Contents/Resources/package.json"), "utf8")).build;

try {
  bundle(app, 1);
  bundle(join(root, "new/Example.app"), 2);
  execFileSync("cp", ["-Rc", app, join(root, "first.app")]);
  execFileSync("hdiutil", ["create", "-quiet", "-fs", "HFS+", "-srcfolder", join(root, "new"), join(root, "Example.dmg")]);
  archive = fs.readFileSync(join(root, "Example.dmg"));

  offer(1, signature(archive));
  assert.match(await run("ask"), /newest version/);
  offer(2, signature(Buffer.from("another archive")));
  assert.match(await run("ask"), /could not download/);
  feed = feed.replace("1.2", "1.3");
  assert.match(await run("ask"), /could not check/);
  assert.equal(installed(), 1);

  offer(2, signature(archive));
  assert.equal(await run("relaunch"), "");
  assert.equal(installed(), 2);
  for (let left = 100; !fs.existsSync(join(data, "reopened")); left -= 1) {
    assert.ok(left, "the update did not open");
    await sleep(100);
  }
  assert.equal(fs.readFileSync(join(data, "reopened"), "utf8"), "2");
  assert.ok(!fs.existsSync(join(data, "Update.dmg")));

  fs.rmSync(app, { recursive: true });
  fs.renameSync(join(root, "first.app"), app);
  assert.match(await run("quit"), /1\.2 is downloading/);
  assert.equal(installed(), 2);
  console.log("update: installed on request and on quit, refused when unsigned");
} finally {
  server.close();
  const services = "/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister";
  execFileSync(services, ["-u", app]);
  fs.rmSync(root, { recursive: true, force: true });
}
