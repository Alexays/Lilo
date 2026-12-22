// Runs the generator on the real sources, and its readers on small snippets that must fail loudly.
import assert from "node:assert/strict";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";

import {
  compatibilityPartials,
  connectSnippet,
  errorReport,
  loadSettings,
  mcpPartial,
  parseHarnesses,
  parseTools,
  partials,
  read,
  settingsPartial,
  SOURCES,
} from "../scripts/generate.mjs";
import { readActions, readTable } from "../../site/src/lib/native-sources.ts";

const output = await partials();
const menus = read(SOURCES.shortcuts);
const catalogs = { en: JSON.parse(read(SOURCES.catalog("en"))), fr: JSON.parse(read(SOURCES.catalog("fr"))) };
const tools = parseTools(read(SOURCES.tools));
const byName = Object.fromEntries(tools.map((tool) => [tool.name, tool]));
const summaries = JSON.parse(read(SOURCES.summaries));
const rows = (markdown) => markdown.split("\n").filter((line) => line.startsWith("| ") && !line.startsWith("| ---"));

test("every shortcut action is read, the two numbered families included", () => {
  const actions = readActions(menus);
  // Entries with an id: `Item("tab.new"`, `Keys("tab.recentNext"`, on one line or two.
  const declared = menus.match(/\b(?:Item|Keys)\(\s*"[^"]+"/gu).length;
  assert.equal(actions.length, declared + 18);
  assert.equal(new Set(actions.map((action) => action.id)).size, actions.length);
  assert.ok(actions.some((action) => action.id === "space.select9"));
  assert.ok(actions.some((action) => action.id === "tab.select9"));
});

test("shortcuts render as menus show them, in both locales", () => {
  const en = output["content/reference/_generated/shortcuts.md"];
  const fr = output["content/fr/reference/_generated/shortcuts.md"];
  assert.match(en, /^\| New Tab \| <kbd>⌘T<\/kbd> \|$/mu);
  assert.match(en, /^\| Last Tab \| <kbd>⌘9<\/kbd> \|$/mu);
  assert.match(en, /^\| Space 3 \| <kbd>⌃3<\/kbd> \|$/mu);
  assert.match(en, /^\| Clear Browsing Data… \| <kbd>⇧⌘⌫<\/kbd> \|$/mu);
  assert.match(en, /^\| Open File… \| — \|$/mu);
  assert.match(fr, /^\| Nouvel onglet \| <kbd>⌘T<\/kbd> \|$/mu);
  assert.equal(rows(fr).length, rows(en).length);
});

test("every setting is listed once, in both locales", async () => {
  const model = await import(`../../${SOURCES.settings}`);
  for (const locale of ["en", "fr"]) {
    const markdown = output[`content/${locale === "fr" ? "fr/" : ""}reference/_generated/settings.md`];
    const settingRows = rows(markdown).filter((row) => !/^\| (Setting|Réglage) \|/u.test(row));
    assert.equal(settingRows.length, model.SETTINGS.length, locale);
    for (const setting of model.SETTINGS) {
      const title = catalogs[locale].settings.items[setting.id].title.replace("{version}", "{{version}}");
      assert.ok(settingRows.some((row) => row.startsWith(`| ${title} |`)), `${locale}: ${setting.id}`);
    }
  }
  assert.match(output["content/reference/_generated/settings.md"], /^\| Block ads and trackers \| .+ \| On \|$/mu);
});

test("every tool is read with its parameters", () => {
  assert.equal(tools.length, 34);
  assert.deepEqual(byName.navigate.required, ["url", "tabId"]);
  assert.deepEqual(byName.read_page.properties.filter.enum, ["interactive", "all"]);
  assert.deepEqual(byName.browser_batch.properties.actions.items.required, ["name", "input"]);
  const markdown = output["content/reference/_generated/mcp-tools.md"];
  assert.match(markdown, /^\| `filter` \| `string`: `interactive`, `all` \| no \| .+ \|$/mu);
  assert.match(markdown, /^\| `actions\[\]\.name` \| `string` \| yes \|  \|$/mu);
  assert.match(markdown, /^\| `colorScheme` \| `string` or `null`: `light`, `dark`, `null` \| no \|/mu);
  // Markdown syntax in a description stays text: `^…^` would be superscript, `{` an MDX expression.
  assert.match(markdown, /\\\{operationName: "\\\^GetUser\$"\\\}/u);
});

test("the generator is deterministic and leaves the translated French partials alone", async () => {
  assert.deepEqual(await partials(), output);
  for (const name of ["mcp-tools", "extension-compatibility", "web-compatibility"]) {
    assert.ok(!Object.hasOwn(output, `content/fr/reference/_generated/${name}.md`), name);
  }
});

test("compatibility sections keep their anchors and links across the two pages", () => {
  const web = output["content/reference/_generated/web-compatibility.md"];
  const extensions = output["content/reference/_generated/extension-compatibility.md"];
  assert.match(extensions, /^## Chrome extensions \[#chrome-extensions\]$/mu);
  assert.doesNotMatch(extensions, /^## Web APIs/mu);
  assert.match(web, /^## Known limitations \[#known-limitations\]$/mu);
  assert.match(extensions, /\]\(\/reference\/web-compatibility#icloud-passwords-extension\)/u);
  assert.match(extensions, /\]\(https:\/\/github\.com\/Alexays\/Lilo\/blob\/main\/docs\/ARCHITECTURE\.md#extension-architecture\)/u);
});

test("every compatibility section is published once, matched by its exact heading", () => {
  const pages = { "/a": ["Web APIs"] };
  assert.throws(() => compatibilityPartials("## Web APIs\n\nx\n\n## Site quirks\n\ny\n", pages), /COMPATIBILITY\.md: the section "## Site quirks" is on no docs page: .+generate\.mjs/u);
  assert.throws(() => compatibilityPartials("## Web APIs for extensions\n\nx\n", pages), /no "## Web APIs" heading/u);
  const fenced = compatibilityPartials("## Web APIs\n\n```sh\n## not a heading\n```\n\nAfter the fence.\n", pages)["/a"];
  assert.match(fenced, /```sh\n## not a heading\n```\n\nAfter the fence\./u);
});

test("the table reader follows the literals of the app and throws on anything else", () => {
  const table = 'static T: &[Entry] = &[\n    // why\n    Item("a", "What\\u{2019}s \\"New\\"", &["⌘k"], Run(r#"{"a":1}"#)),\n    Row { id: "b", of: Kind::Wide, count: 0x10 },\n];\n';
  assert.deepEqual(readTable(table, "T", "x.rs"), [
    { name: "Item", args: ["a", 'What’s "New"', ["⌘k"], { name: "Run", args: ['{"a":1}'], fields: {} }], fields: {} },
    { name: "Row", args: [], fields: { id: "b", of: { name: "Wide", args: [], fields: {} }, count: 16 } },
  ]);
  assert.throws(() => readTable('const T: [&str; 1] = ["a"].map(f);', "T", "x.rs"), /x\.rs:1: the table goes on after its literal/u);
  assert.throws(() => readTable('const T: [&str; 1] = ["a" + B];', "T", "x.rs"), /x\.rs:1: expected a comma/u);
  assert.throws(() => readTable(table, "U", "x.rs"), /x\.rs: no table named U/u);
});

test("the generator names the file and the item it cannot read", () => {
  const odd = read(SOURCES.tools).replace('"enum":[', '"oneOf":[');
  assert.notEqual(odd, read(SOURCES.tools));
  assert.throws(() => parseTools(odd), /definitions\.json: \w+\.[\w.[\]]+ has a schema key the reference does not show: oneOf/u);
  assert.throws(() => parseTools(JSON.stringify([...JSON.parse(read(SOURCES.tools)), { name: "navigate", inputSchema: { type: "object" } }])), /two tools are named "navigate"/u);
  assert.throws(() => readActions(menus.replace("            Line,", "            Gap,")), /menus\.rs: a menu entry of an unknown kind: Gap/u);
  const { [Object.keys(summaries)[0]]: _, ...missing } = summaries;
  assert.throws(() => mcpPartial(tools, missing), /mcp-tools\.json: no summary for the tool "tabs_context_mcp" \(crates\/.+definitions\.json\): add one to docs-site\/scripts\/mcp-tools\.json/u);
  assert.throws(() => mcpPartial(tools, { ...summaries, open_window: "Opens." }), /summary for "open_window", a tool .+ does not define/u);
  assert.throws(() => compatibilityPartials("## Web APIs\n", { "/x": ["Chrome extensions"] }), /COMPATIBILITY\.md: no "## Chrome extensions" heading/u);
});

test("a compatibility heading written twice fails instead of dropping the second section", () => {
  assert.throws(() => compatibilityPartials("## Web APIs\n\nx\n\n## Web APIs\n\ny\n", { "/a": ["Web APIs"] }), /COMPATIBILITY\.md: two "## Web APIs" sections/u);
});

test("an enum value or parameter name with a pipe stays in its cell", () => {
  const { filter } = byName.read_page.properties;
  const odd = { ...byName.read_page, properties: { "fil|ter": { ...filter, enum: ["inter|active", "all"] } } };
  const markdown = mcpPartial(tools.map((tool) => (tool.name === "read_page" ? odd : tool)), summaries);
  assert.match(markdown, /^\| `fil\\\|ter` \| `string`: `inter\\\|active`, `all` \| no \|/mu);
});

test("a failure tells an app contributor what failed and what to do", async () => {
  const dir = mkdtempSync(join(tmpdir(), "docs-generate-"));
  const model = join(dir, "model.ts");
  writeFileSync(model, "export enum Mode { A }\n");
  await assert.rejects(loadSettings(model), new RegExp(`${SOURCES.settings}: plain Node cannot load it .+type-only imports, no enum`, "u"));
  rmSync(dir, { recursive: true });
  assert.match(errorReport(new Error("x.rs: odd")), /^docs-site\/scripts\/generate\.mjs, .+ failed on x\.rs: odd\n.+make docs-check/u);
});

test("a shortcut title or setting without a catalog string fails", async () => {
  const { shortcutsPartial } = await import("../scripts/generate.mjs");
  const actions = readActions(menus.replace('"New Tab"', '"New Tab Now"'));
  assert.throws(() => shortcutsPartial(actions, catalogs.fr, "fr"), /fr\.json: no "native" string for the shortcut title or category "New Tab Now"/u);
  const model = await import(`../../${SOURCES.settings}`);
  const items = { ...catalogs.en.settings.items, theme: { title: "Theme" } };
  const catalog = { ...catalogs.en, settings: { ...catalogs.en.settings, items } };
  assert.throws(() => settingsPartial(model, catalog, "en"), /en\.json: no string "settings\.items\.theme\.description"/u);
});

test("every harness of the app has a connect snippet, in both locales", () => {
  const harnesses = parseHarnesses(read(SOURCES.harnesses));
  assert.equal(harnesses.length, read(SOURCES.harnesses).match(/^ {4}Harness \{$/gmu).length);
  for (const locale of ["en", "fr"]) {
    const markdown = output[`content/${locale === "fr" ? "fr/" : ""}reference/_generated/connect-snippets.md`];
    assert.equal(markdown.match(/^## .+ \[#[\w-]+\]$/gmu).length, harnesses.length, locale);
    for (const harness of harnesses) assert.ok(markdown.includes(`~/${harness.path}`), `${locale}: ${harness.id}`);
  }
});

test("a connect snippet is the text the app offers to copy", () => {
  const byId = Object.fromEntries(parseHarnesses(read(SOURCES.harnesses)).map((harness) => [harness.id, connectSnippet(harness)]));
  const helper = "/Applications/Lilo.app/Contents/MacOS/lilo-mcp";
  assert.equal(byId.claudeCode.text, `claude mcp add --scope user lilo -- ${helper}`);
  assert.equal(byId.codex.text, `[mcp_servers.lilo]\ncommand = "${helper}"`);
  assert.deepEqual(JSON.parse(byId.zed.text), { context_servers: { lilo: { command: helper } } });
  assert.deepEqual(JSON.parse(byId.vscode.text), { mcpServers: { lilo: { type: "stdio", command: helper, tools: ["*"] } } });
  assert.deepEqual(JSON.parse(byId.opencode.text), { mcp: { lilo: { type: "local", command: [helper] } } });
  assert.equal(byId.cursor.text, `{\n  "mcpServers": {\n    "lilo": {\n      "command": "${helper}"\n    }\n  }\n}`);
});

test("a harness or snippet shape the reader does not know fails loudly", () => {
  const source = read(SOURCES.harnesses);
  assert.throws(() => parseHarnesses(source.replace('id: "codex"', 'id: "other"')), /other has no documentation/u);
  assert.throws(() => parseHarnesses(source.replace("format!(\"[{helper}]\")", "helper")), /the entries no longer read .+ENTRY_SOURCE/u);
  assert.throws(() => parseHarnesses(source.replace("Entry::Stdio)", "Entry::Other)")), /entry shape Other/u);
});
