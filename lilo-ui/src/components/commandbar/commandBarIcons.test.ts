import assert from "node:assert/strict";
import test from "node:test";

import {
  LINE_ICONS,
  resolveResultIcon,
} from "./commandBarIcons";
import { COMMAND_ACTIONS } from "../../lib/inputParser";
import { hostOf } from "../../lib/url";

const FAVICON_COM = "data:image/png;base64,COM";
const FAVICON_ORG = "data:image/png;base64,ORG";

const icons = new Map([["example.com", FAVICON_COM], ["example.org", FAVICON_ORG]]);
const lookup = (host: string) => icons.get(host);

function result(overrides: {
  kind: string;
  icon?: string;
  url?: string;
  payload?: Record<string, unknown>;
}) {
  return { icon: undefined, url: undefined, payload: {}, ...overrides };
}

test("hostOf parses https, schemeless and strips www.", () => {
  assert.equal(hostOf("https://Example.COM/x"), "example.com");
  assert.equal(hostOf("example.com/x"), "example.com");
  assert.equal(hostOf("https://www.example.org/ci"), "example.org");
  assert.equal(hostOf("not a url"), null);
  assert.equal(hostOf(""), null);
  assert.equal(hostOf(undefined), null);
});

test("tab result uses its current site even when the id is reused", () => {
  const spec = resolveResultIcon(
    result({ kind: "tab", url: "https://example.com/lilo/pull/142", payload: { tabId: "t3" } }),
    lookup,
  );
  assert.deepEqual(spec, {
    type: "favicon",
    src: FAVICON_COM,
    fallback: "E",
    hue: (spec as { hue: number }).hue,
  });
});

test("bookmark/history/navigate fall back to an open tab's host favicon", () => {
  const spec = resolveResultIcon(
    result({ kind: "history", url: "https://example.org/somewhere/else" }),
    lookup,
  );
  assert.deepEqual(spec, { type: "favicon", src: FAVICON_ORG, fallback: "E", hue: (spec as { hue: number }).hue });
});

test("history without an open tab on its site uses the stored favicon, keyed by site", () => {
  const stored = { "site.example": "data:site", "other.example": "data:other" };
  const cases = [
    { kind: "history", url: "https://www.site.example/a", stored, src: "data:site", fallback: "S" },
    { kind: "archivedTab", url: "https://other.example/b", stored, src: "data:other", fallback: "O" },
    { kind: "history", url: "https://example.org/c", stored: { "example.org": "data:stale" }, src: FAVICON_ORG, fallback: "E" },
  ];
  for (const { kind, url, stored, src, fallback } of cases) {
    const spec = resolveResultIcon(result({ kind, url }), lookup, stored);
    assert.deepEqual(spec, { type: "favicon", src, fallback, hue: (spec as { hue: number }).hue });
  }
});

test("no favicon for the host gives a letter monogram from the domain", () => {
  const spec = resolveResultIcon(
    result({ kind: "history", url: "https://site.example/q/1" }),
    lookup,
  );
  assert.deepEqual(spec, { type: "letter", letter: "S", hue: (spec as { hue: number }).hue });
});

test("a domain's tile keeps one hue, whatever the page", () => {
  const hue = (url: string) => (resolveResultIcon(result({ kind: "history", url }), lookup) as { hue: number }).hue;
  assert.equal(hue("https://site.example/q/1"), hue("https://www.site.example/other"));
  assert.notEqual(hue("https://site.example/"), hue("https://other.example/"));
});

test("unparsable or missing url gives a '?' letter", () => {
  assert.deepEqual(
    resolveResultIcon(result({ kind: "history", url: "not a url" }), lookup),
    { type: "letter", letter: "?", hue: 0 },
  );
  assert.deepEqual(
    resolveResultIcon(result({ kind: "bookmark" }), lookup),
    { type: "letter", letter: "?", hue: 0 },
  );
});

test("only web results read a site icon, once per result", () => {
  const reads: string[] = [];
  for (const kind of ["action", "terminal", "space", "tab"]) {
    resolveResultIcon(result({ kind, url: "https://www.example.org/page" }), (host) => {
      reads.push(host);
      return lookup(host);
    });
  }
  assert.deepEqual(reads, ["example.org"]);
});

test("every action draws a line icon", () => {
  for (const action of COMMAND_ACTIONS) {
    assert.deepEqual(
      resolveResultIcon(result({ kind: "action", icon: action.icon }), lookup),
      { type: "line", path: LINE_ICONS[action.icon] },
      action.id,
    );
  }
});

test("a Space keeps its own glyph", () => {
  assert.deepEqual(
    resolveResultIcon(result({ kind: "space", icon: "💼" }), lookup),
    { type: "glyph", glyph: "💼" },
  );
  assert.deepEqual(
    resolveResultIcon(result({ kind: "action" }), lookup),
    { type: "glyph", glyph: "•" },
  );
});
