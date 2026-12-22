// Writes the reference partials that the reference pages include, from the files that define them,
// so the tables cannot drift from the app. Runs before every Blume command. Its output must be
// deterministic: the translation ledger compares a hash of each English partial. It never writes the
// French partials that `blume translate` produces (MCP tools, compatibility). Anything it does not
// understand in a source throws, naming the file and the item: a partial table is worse than none.
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname } from "node:path";
import { fileURLToPath } from "node:url";

import { readActions, readTable } from "../../site/src/lib/native-sources.ts";

const docs = fileURLToPath(new URL("..", import.meta.url));
const repo = fileURLToPath(new URL("../..", import.meta.url));
export const read = (path) => readFileSync(`${repo}${path}`, "utf-8");

export const SOURCES = {
  shortcuts: "crates/lilo-app/src/menus.rs",
  settings: "lilo-ui/src/components/settings/settingsPanelModel.ts",
  tools: "crates/lilo-core/src/agents/tools/definitions.json",
  summaries: "docs-site/scripts/mcp-tools.json",
  harnesses: "crates/lilo-core/src/agents/clients.rs",
  compatibility: "COMPATIBILITY.md",
  catalog: (locale) => `lilo-ui/src/lib/i18n/locales/${locale}.json`,
};

const fail = (file, message) => {
  throw new Error(`${file}: ${message}`);
};

const LABELS = {
  en: {
    action: "Action", shortcut: "Shortcut", or: " or ", none: "—", setting: "Setting", description: "Description", default: "Default", on: "On", off: "Off",
    store: (path) => `Claude Code keeps your user-level MCP servers in \`~/${path}\`, which only its \`claude\` command edits.`,
    file: (path, where) => `\`~/${path}\`, ${where}.`,
    entry: (key) => `the \`lilo\` entry of \`${key}\``,
    table: "the table `[mcp_servers.lilo]`",
    consent: "The first time it connects, Lilo asks you to allow it. **Allow** is remembered for that program, not for the name it gives.",
    source: (url) => `See [its documentation](${url}) for the format.`,
    writes: "Writes",
    command: "Run in Terminal",
    snippet: "Add to a file that does not exist yet, or merge the `lilo` entry into the one you have",
    next: "Then",
  },
  fr: {
    action: "Action", shortcut: "Raccourci", or: " ou ", none: "—", setting: "Réglage", description: "Description", default: "Par défaut", on: "Activé", off: "Désactivé",
    store: (path) => `Claude Code conserve vos serveurs MCP d'utilisateur dans \`~/${path}\`, que seule sa commande \`claude\` modifie.`,
    file: (path, where) => `\`~/${path}\`, ${where}.`,
    entry: (key) => `l'entrée \`lilo\` de \`${key}\``,
    table: "la table `[mcp_servers.lilo]`",
    consent: "La première fois qu'il se connecte, Lilo vous demande de l'autoriser. **Autoriser** est retenu pour ce programme, pas pour le nom qu'il donne.",
    source: (url) => `Le format est décrit dans [sa documentation](${url}).`,
    writes: "Écrit",
    command: "À exécuter dans le Terminal",
    snippet: "À ajouter à un fichier qui n'existe pas encore, ou à fusionner (entrée `lilo`) dans celui que vous avez",
    next: "Ensuite",
  },
};

/** Text for a Markdown table cell read as MDX: code spans kept, everything else literal. */
export function cell(text) {
  return String(text)
    .replace(/\s*\n\s*/gu, " ")
    .split(/(`[^`]*`)/u)
    .map((part, index) => (index % 2 ? part.replaceAll("|", "\\|") : part.replace(/[\\`*_{}[\]<>|~^]/gu, "\\$&")))
    .join("");
}

const table = (head, rows) =>
  [`| ${head.join(" | ")} |`, `| ${head.map(() => "---").join(" | ")} |`, ...rows.map((row) => `| ${row.join(" | ")} |`)].join("\n");

const anchor = (text) => text.replace(/([a-z])([A-Z])/gu, "$1-$2").toLowerCase().replace(/[^a-z0-9]+/gu, "-");

// MARK: Keyboard shortcuts

const KEY_GLYPHS = { left: "←", right: "→", down: "↓", up: "↑", tab: "⇥", return: "↩", escape: "⎋", delete: "⌫", forwarddelete: "⌦", home: "↖", end: "↘", pageup: "⇞", pagedown: "⇟" };

/** A combo as macOS menus show it ("⇧⌘T", "⌃⇥"). */
export function displayCombo(combo, file = SOURCES.shortcuts) {
  const [, modifiers, key] = combo.match(/^([⌃⌥⇧⌘]*)(.+)$/u) ?? fail(file, `empty combo`);
  if ([...modifiers].sort((a, b) => "⌃⌥⇧⌘".indexOf(a) - "⌃⌥⇧⌘".indexOf(b)).join("") !== modifiers) fail(file, `combo "${combo}" does not list its modifiers in ⌃⌥⇧⌘ order`);
  if (KEY_GLYPHS[key]) return modifiers + KEY_GLYPHS[key];
  if (/^f\d{1,2}$/u.test(key)) return modifiers + key.toUpperCase();
  if ([...key].length !== 1) fail(file, `combo "${combo}" names a key the generator does not know: ${key}`);
  return modifiers + key.toUpperCase();
}

const native = (catalog, locale, key) =>
  catalog.native?.[key] ?? fail(SOURCES.catalog(locale), `no "native" string for the shortcut title or category "${key}"`);

export function shortcutsPartial(actions, catalog, locale) {
  const labels = LABELS[locale];
  const categories = [...new Set(actions.map((action) => action.category))];
  return `${categories
    .map((category) => {
      const rows = actions
        .filter((action) => action.category === category)
        .map((action) => {
          const title = native(catalog, locale, action.title).replace("%d", action.ordinal ?? "%d");
          const keys = action.defaults.map((combo) => `<kbd>${cell(displayCombo(combo))}</kbd>`).join(labels.or);
          return [cell(title), keys || labels.none];
        });
      return `## ${cell(native(catalog, locale, category))} [#${anchor(category)}]\n\n${table([labels.action, labels.shortcut], rows)}\n`;
    })
    .join("\n")}`;
}

// MARK: Settings

const lookup = (catalog, locale, key) =>
  key.split(".").reduce((node, part) => node?.[part], catalog) ?? fail(SOURCES.catalog(locale), `no string "${key}"`);

/** A catalog string whose `{placeholders}` are Blume variables (`{version}` becomes `{{version}}`). */
function catalogText(catalog, locale, key) {
  const text = lookup(catalog, locale, key);
  if (typeof text !== "string") fail(SOURCES.catalog(locale), `"${key}" is not a string`);
  return cell(text).replace(/\\\{(\w+)\\\}/gu, (_, name) => {
    if (name !== "version") fail(SOURCES.catalog(locale), `"${key}" has a placeholder {${name}} the reference cannot fill`);
    return `{{${name}}}`;
  });
}

export function settingsPartial(model, catalog, locale) {
  const labels = LABELS[locale];
  const known = new Set(model.SETTINGS_SECTIONS.map((section) => section.id));
  for (const setting of model.SETTINGS) {
    if (!known.has(setting.section)) fail(SOURCES.settings, `setting "${setting.id}" sits in section "${setting.section}", which no navigation group lists`);
  }
  const anchors = new Set();
  const pin = (id) => {
    if (anchors.has(id)) fail(SOURCES.settings, `two headings would share the anchor #${id}`);
    anchors.add(id);
    return id;
  };
  return model.SETTINGS_SECTIONS.flatMap((section) => {
    const groups = model.sectionGroups(section.id);
    if (groups.length === 0) return [];
    const parts = groups.map(({ groupKey, settings }) => {
      const rows = settings.map((id) => {
        const toggle = model.SETTING_TOGGLES[id];
        return [
          catalogText(catalog, locale, `settings.items.${id}.title`),
          catalogText(catalog, locale, `settings.items.${id}.description`),
          toggle ? labels[toggle.fallback ? "on" : "off"] : "",
        ];
      });
      const heading = `### ${catalogText(catalog, locale, groupKey)} [#${pin(`${section.id}-${anchor(groupKey.split(".").pop())}`)}]`;
      return `${heading}\n\n${table([labels.setting, labels.description, labels.default], rows)}\n`;
    });
    return [`## ${catalogText(catalog, locale, section.labelKey)} [#${pin(section.id)}]\n`, ...parts];
  }).join("\n");
}

// MARK: MCP tools

const SCHEMA_KEYS = new Set(["type", "enum", "items", "description", "properties", "required"]);

function checkSchema(schema, where, file) {
  if (schema === null || typeof schema !== "object" || Array.isArray(schema)) fail(file, `${where} is no schema`);
  for (const key of Object.keys(schema)) if (!SCHEMA_KEYS.has(key)) fail(file, `${where} has a schema key the reference does not show: ${key}`);
  const types = [schema.type].flat();
  if (!types.length || types.some((type) => typeof type !== "string")) fail(file, `${where} has no type, or one that is not a string or a list of strings`);
  if (schema.description !== undefined && typeof schema.description !== "string") fail(file, `${where} has a description that is not a string`);
  if (schema.enum !== undefined && (!Array.isArray(schema.enum) || schema.enum.some((value) => value !== null && typeof value !== "string"))) fail(file, `${where} has an enum that is not a list of strings`);
  if (schema.items !== undefined) checkSchema(schema.items, `${where}[]`, file);
  if (schema.properties !== undefined) {
    for (const [name, inner] of Object.entries(schema.properties)) checkSchema(inner, `${where}.${name}`, file);
    for (const name of schema.required ?? []) if (!Object.hasOwn(schema.properties, name)) fail(file, `${where} requires "${name}", which it does not define`);
  }
}

/** The tools of the MCP server, in the order it lists them. */
export function parseTools(source, file = SOURCES.tools) {
  const names = new Set();
  return JSON.parse(source).map(({ name, description, inputSchema: { properties = {}, required = [], type, ...others } }) => {
    if (names.has(name)) fail(file, `two tools are named "${name}"`);
    names.add(name);
    const odd = type === "object" ? Object.keys(others)[0] : "type";
    if (odd) fail(file, `${name} has a schema key the reference does not show: ${odd}`);
    for (const [key, schema] of Object.entries(properties)) checkSchema(schema, `${name}.${key}`, file);
    for (const key of required) if (!Object.hasOwn(properties, key)) fail(file, `${name} requires "${key}", which it does not define`);
    return { name, description, properties, required };
  });
}

const typeText = (schema) => {
  const types = [schema.type].flat().map((type) => `\`${type}\`${type === "array" && schema.items ? ` of ${typeText(schema.items)}` : ""}`);
  const values = schema.enum ? `: ${schema.enum.map((value) => `\`${value}\``).join(", ")}` : "";
  return types.join(" or ") + values;
};

function parameterRows(properties, required, prefix = "") {
  return Object.entries(properties).flatMap(([name, schema]) => {
    const path = `${prefix}${name}`;
    const nested = schema.items?.properties ? [schema.items, `${path}[].`] : schema.properties ? [schema, `${path}.`] : null;
    return [
      [cell(`\`${path}\``), cell(typeText(schema)), required.includes(name) ? "yes" : "no", cell(schema.description ?? "")],
      ...(nested ? parameterRows(nested[0].properties, nested[0].required ?? [], nested[1]) : []),
    ];
  });
}

/** The tool each group of the reference starts at. */
const GROUPS = { tabs_context_mcp: "Tabs and pages", computer: "Interaction", devtools_command: "Developer tools", flow_start: "Flows", browser_config: "Lilo" };

export function mcpPartial(tools, summaries) {
  const names = new Set(tools.map((tool) => tool.name));
  for (const name of names) if (typeof summaries[name] !== "string" || !summaries[name].trim()) fail(SOURCES.summaries, `no summary for the tool "${name}" (${SOURCES.tools}): add one to ${SOURCES.summaries}`);
  for (const name of Object.keys(summaries)) if (!names.has(name)) fail(SOURCES.summaries, `summary for "${name}", a tool ${SOURCES.tools} does not define: rename or remove it in ${SOURCES.summaries}`);
  for (const name of Object.keys(GROUPS)) if (!names.has(name)) fail(SOURCES.tools, `no tool "${name}", which starts a group: update GROUPS in docs-site/scripts/generate.mjs`);
  return tools
    .map((tool) => {
      const rows = parameterRows(tool.properties, tool.required);
      const params = rows.length ? table(["Parameter", "Type", "Required", "Description"], rows) : "No parameters.";
      const group = GROUPS[tool.name];
      return `${group ? `## ${group} [#${anchor(group)}]\n\n` : ""}### \`${tool.name}\` [#${tool.name}]\n\n${cell(summaries[tool.name])}\n\n${params}\n`;
    })
    .join("\n");
}

// MARK: Connect snippets

/** What Lilo's agent socket helper is called in the app bundle, at the path a Lilo in /Applications has. */
const HELPER = "/Applications/Lilo.app/Contents/MacOS/lilo-mcp";

// The shapes the app writes: when its source changes, the check in `parseHarnesses` fails and this table is updated with it.
const ENTRY_SOURCE = [
  'Entry::Command => vec![("command", helper)]',
  '("type", "\\"stdio\\"".to_owned())',
  '("tools", "[\\"*\\"]".to_owned())',
  '("type", "\\"local\\"".to_owned())',
  '("command", format!("[{helper}]"))',
  "claude mcp add --scope user {} -- {}",
];
const ENTRY_FIELDS = {
  Command: (helper) => [["command", JSON.stringify(helper)]],
  Stdio: (helper) => [["type", '"stdio"'], ["command", JSON.stringify(helper)], ["tools", '["*"]']],
  Local: (helper) => [["type", '"local"'], ["command", `[${JSON.stringify(helper)}]`]],
};

/** Where each app documents its MCP configuration. */
const HARNESS_DOCS = {
  claudeCode: "https://code.claude.com/docs/en/mcp",
  claudeDesktop: "https://modelcontextprotocol.io/quickstart/user",
  codex: "https://developers.openai.com/codex/mcp",
  cursor: "https://cursor.com/docs/context/mcp",
  zed: "https://zed.dev/docs/ai/mcp",
  vscode: "https://code.visualstudio.com/docs/agents/reference/mcp-configuration",
  opencode: "https://opencode.ai/v1/docs/mcp-servers/",
  gemini: "https://github.com/google-gemini/gemini-cli/blob/main/docs/tools/mcp-server.md",
};
const KINDS = { Cli: "claude", Json: "json", Toml: "toml" };

/** Every app Lilo connects to, in order: where its configuration lives and how Lilo's server is written there. */
export function parseHarnesses(source, file = SOURCES.harnesses) {
  for (const text of ENTRY_SOURCE) if (!source.includes(text)) fail(file, `the entries no longer read \`${text}\`: update ENTRY_SOURCE and ENTRY_FIELDS in docs-site/scripts/generate.mjs with it`);
  return readTable(source, "ALL", file).map(({ fields: { id, config } }) => {
    const kind = KINDS[config.name] ?? fail(file, `${id} has a config the reference cannot read: ${config.name}`);
    const url = HARNESS_DOCS[id] ?? fail(file, `${id} has no documentation: add its page to HARNESS_DOCS in docs-site/scripts/generate.mjs`);
    const [path, key, entry] = config.args;
    if (kind === "json" && !ENTRY_FIELDS[entry.name]) fail(file, `${id} uses the entry shape ${entry.name}, which the reference does not know`);
    return { id, kind, path, key, entry: entry?.name, url };
  });
}

/** What the app offers to copy: the whole file holding only Lilo's entry, or Claude Code's command. */
export function connectSnippet(harness) {
  if (harness.kind === "claude") return { language: "sh", text: `claude mcp add --scope user lilo -- ${HELPER}` };
  if (harness.kind === "toml") return { language: "toml", text: `[mcp_servers.lilo]\ncommand = ${JSON.stringify(HELPER)}` };
  const fields = ENTRY_FIELDS[harness.entry](HELPER).map(([key, value]) => `      ${JSON.stringify(key)}: ${value}`);
  return { language: "json", text: `{\n  ${JSON.stringify(harness.key)}: {\n    "lilo": {\n${fields.join(",\n")}\n    }\n  }\n}` };
}

export function connectPartial(harnesses, catalog, locale) {
  const labels = LABELS[locale];
  return harnesses
    .map((harness) => {
      const name = lookup(catalog, locale, `settings.agents.names.${harness.id}`);
      const { language, text } = connectSnippet(harness);
      const writes = harness.kind === "claude" ? labels.store(harness.path) : labels.file(harness.path, harness.kind === "toml" ? labels.table : labels.entry(`${harness.key}`));
      const head = harness.kind === "claude" ? labels.command : labels.snippet;
      return `## ${cell(name)} [#${anchor(harness.id)}]\n\n**${labels.writes}.** ${writes}\n\n**${head}:**\n\n\`\`\`${language}\n${text}\n\`\`\`\n\n**${labels.next}.** ${labels.consent} ${labels.source(harness.url)}\n`;
    })
    .join("\n");
}

// MARK: Compatibility

/** GitHub's anchor for a heading, which COMPATIBILITY.md's own links use. */
const githubSlug = (heading) => heading.toLowerCase().replace(/[^\p{L}\p{N}\s_-]/gu, "").replace(/\s/gu, "-");

const FENCE = /(^```[^\n]*\n[\s\S]*?^```[^\n]*$)/mu;
const outsideFences = (text, edit) => text.split(FENCE).map((part, index) => (index % 2 ? part : edit(part))).join("");

/** The level-2 sections of COMPATIBILITY.md, each assigned to a page by its exact heading, as page bodies. */
export function compatibilityPartials(markdown, pages) {
  const file = SOURCES.compatibility;
  const sections = [];
  let fenced = false;
  for (const line of markdown.split("\n")) {
    if (line.startsWith("```")) fenced = !fenced;
    if (!fenced && line.startsWith("## ")) {
      if (sections.some((section) => section.heading === line.slice(3))) fail(file, `two "${line}" sections: the docs would publish only the first`);
      sections.push({ heading: line.slice(3), lines: [] });
    }
    sections.at(-1)?.lines.push(line);
  }
  const owner = new Map();
  const slices = Object.entries(pages).map(([route, headings]) => {
    const own = headings.map((heading) => sections.find((section) => section.heading === heading) ?? fail(file, `no "## ${heading}" heading`)).map((section) => section.lines.join("\n"));
    for (const section of own) {
      const prose = section.split(FENCE).filter((_, index) => index % 2 === 0).join("\n");
      for (const [, heading] of prose.matchAll(/^#{2,6} (.+)$/gmu)) {
        if (owner.has(githubSlug(heading))) fail(file, `two headings share the anchor #${githubSlug(heading)}`);
        owner.set(githubSlug(heading), route);
      }
    }
    return [route, own.map((section) => section.replace(/\n---\s*$/u, "").trim()).join("\n\n")];
  });
  const published = new Set(Object.values(pages).flat());
  for (const { heading } of sections) {
    if (!published.has(heading)) fail(file, `the section "## ${heading}" is on no docs page: add it to a page's list in compatibilityPartials' caller in docs-site/scripts/generate.mjs (${Object.keys(pages).join(" or ")})`);
  }
  return Object.fromEntries(
    slices.map(([route, text]) => [
      route,
      `${outsideFences(text, (prose) =>
        prose
          .replace(/^(#{2,6} .+)$/gmu, (_, heading) => `${heading} [#${githubSlug(heading.replace(/^#+ /u, ""))}]`)
          .replace(/\]\(([^)\s]+)\)/gu, (link, target) => {
            if (/^[a-z]+:/u.test(target)) return link;
            if (target.startsWith("#")) {
              const page = owner.get(target.slice(1)) ?? fail(file, `link to ${target}, a heading outside the published sections`);
              return page === route ? link : `](${page}${target})`;
            }
            return `](https://github.com/Alexays/Lilo/blob/main/${target})`;
          }),
      )
        .split(/(```[\s\S]*?```|`[^`]*`)/u)
        .map((part, index) => (index % 2 ? part : part.replace(/[{}<^~]/gu, "\\$&")))
        .join("")}\n`,
    ]),
  );
}

// MARK: Output

/** The settings model, which plain Node loads by stripping its types: anything else in it fails here. */
export async function loadSettings(path = `${repo}${SOURCES.settings}`) {
  try {
    return await import(path);
  } catch (error) {
    return fail(SOURCES.settings, `plain Node cannot load it (${error.message.split("\n")[0]}): keep it to type-only imports, no enum or other TypeScript-only syntax`);
  }
}

/** What a contributor who only touched app code reads when the generator fails. */
export const errorReport = (error) =>
  `docs-site/scripts/generate.mjs, which builds the docs reference tables from the app's sources, failed on ${error.message}\nFix the source it names as the message says (or the generator), then run make docs-check.`;

/** Partial path, relative to docs-site/, to its Markdown. */
export async function partials() {
  const catalogs = { en: JSON.parse(read(SOURCES.catalog("en"))), fr: JSON.parse(read(SOURCES.catalog("fr"))) };
  const actions = readActions(read(SOURCES.shortcuts));
  const model = await loadSettings();
  const compatibility = compatibilityPartials(read(SOURCES.compatibility), {
    "/reference/extension-compatibility": ["Chrome extensions"],
    "/reference/web-compatibility": ["Web APIs", "Known Limitations (WebKit/macOS level - no fix possible in Lilo)"],
  });
  const harnesses = parseHarnesses(read(SOURCES.harnesses));
  return {
    "content/reference/_generated/connect-snippets.md": connectPartial(harnesses, catalogs.en, "en"),
    "content/fr/reference/_generated/connect-snippets.md": connectPartial(harnesses, catalogs.fr, "fr"),
    "content/reference/_generated/shortcuts.md": shortcutsPartial(actions, catalogs.en, "en"),
    "content/fr/reference/_generated/shortcuts.md": shortcutsPartial(actions, catalogs.fr, "fr"),
    "content/reference/_generated/settings.md": settingsPartial(model, catalogs.en, "en"),
    "content/fr/reference/_generated/settings.md": settingsPartial(model, catalogs.fr, "fr"),
    "content/reference/_generated/mcp-tools.md": mcpPartial(parseTools(read(SOURCES.tools)), JSON.parse(read(SOURCES.summaries))),
    "content/reference/_generated/extension-compatibility.md": compatibility["/reference/extension-compatibility"],
    "content/reference/_generated/web-compatibility.md": compatibility["/reference/web-compatibility"],
  };
}

function write(path, text) {
  const file = `${docs}${path}`;
  let current;
  try {
    current = readFileSync(file, "utf-8");
  } catch {
    current = undefined;
  }
  if (current !== text) {
    mkdirSync(dirname(file), { recursive: true });
    writeFileSync(file, text);
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  try {
    for (const [path, text] of Object.entries(await partials())) write(path, text);
  } catch (error) {
    console.error(errorReport(error));
    process.exit(1);
  }
}
