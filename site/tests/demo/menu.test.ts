import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

import {
  defaultMenuShortcutKeys,
  demoMenus,
  menuActionEnabled,
  menuLabelKeys,
  parseMenuMessage,
} from "../../src/demo/menu.ts";
import type {
  DemoMenuEntry,
  DemoMenuItem,
  DemoMenuState,
} from "../../src/demo/menu.ts";
import { readActions, readMenus } from "../../src/lib/native-sources.ts";
import type { NativeMenuEntry } from "../../src/lib/native-sources.ts";

const items = (entries: DemoMenuEntry[]): DemoMenuItem[] =>
  entries.flatMap((entry) =>
    "separator" in entry ? [] : [entry, ...items(entry.children ?? [])]
  );

const nativeMenus = readFileSync(
  new URL("../../../crates/lilo-app/src/menus.rs", import.meta.url),
  "utf-8"
);

/** Titles the app gives as a menu opens, in place of those Settings lists. */
const shownTitles = new Map([
  ["Capture Full Page", "Full Page"],
  ["Capture Selected Area", "Selected Area"],
  ["Capture Visible Area", "Visible Area"],
  ["Move Pane Down", "Bottom"],
  ["Move Pane Left", "Left"],
  ["Move Pane Right", "Right"],
  ["Move Pane Up", "Top"],
  ["Toggle Sidebar", "Hide Sidebar"],
  ["Toggle Toolbar", "Hide Toolbar"],
]);

test("the demo keeps every native application menu in its native order and groups", () => {
  const actual = new Map<string, string[]>();

  const collect = (entries: DemoMenuEntry[], path = "") => {
    const labels: string[] = [];

    for (const entry of entries) {
      if ("separator" in entry) {
        labels.push("|");
      } else {
        labels.push(entry.label);

        if (entry.children) {
          collect(entry.children, `${path}/${entry.label}`);
        }
      }
    }

    actual.set(path, labels);
  };

  collect(demoMenus);

  // The spaces themselves come between the menu's two parts.
  actual.set(
    "/Spaces",
    (actual.get("/Spaces") ?? []).filter(
      (label) => label !== "|" && label !== "Spaces"
    )
  );

  const check = (entries: NativeMenuEntry[], path = "") => {
    const labels: string[] = [];

    for (const entry of entries) {
      if ("separator" in entry) {
        labels.push("|");
      } else if (!entry.hidden && entry.title !== "Space %d") {
        const title = (shownTitles.get(entry.title) ?? entry.title).replace(
          "%d",
          String(entry.ordinal)
        );

        labels.push(title);

        if (entry.children?.length) {
          check(entry.children, `${path}/${title}`);
        }
      }
    }

    assert.deepEqual(actual.get(path), labels, path || "Menu bar");
  };

  check(readMenus(nativeMenus));
});

test("menu labels use the native English and French translations", () => {
  for (const locale of ["en", "fr"]) {
    // SAFETY: both catalogs are repository-owned native localization sources.
    const { native } = JSON.parse(
      readFileSync(
        new URL(
          `../../../lilo-ui/src/lib/i18n/locales/${locale}.json`,
          import.meta.url
        ),
        "utf-8"
      )
    ) as { native: Record<string, string> };

    for (const item of items(demoMenus)) {
      const key = /^Tab \d$/u.test(item.label) ? "Tab %d" : item.label;

      if (key !== "Lilo") {
        assert.ok(native[key], `${locale}: ${key}`);
      }
    }

    for (const key of menuLabelKeys.filter((label) => label !== "Lilo")) {
      assert.ok(native[key], `${locale}: ${key}`);
    }
  }
});

test("menu shortcut hints use Lilo defaults rather than the Arc preset", () => {
  const native = new Map(
    readActions(nativeMenus).map(({ defaults, id }) => [
      id,
      defaults[0]
        ?.replace(/right$/u, "→")
        .replace(/left$/u, "←")
        .replace(/delete$/u, "⌫")
        .toUpperCase(),
    ])
  );

  for (const [id, keys] of Object.entries(defaultMenuShortcutKeys)) {
    assert.equal(keys, native.get(id), id);
  }

  assert.equal(defaultMenuShortcutKeys["sidebar.toggle"], "⇧⌘S");
  assert.equal(defaultMenuShortcutKeys["page.save"], "⌘S");
});

test("Mac system actions stay unavailable and website controls stay outside native menus", () => {
  const menuItems = items(demoMenus);

  for (const item of menuItems.filter((entry) => entry.macOnly)) {
    assert.equal(item.action, undefined, item.label);
  }

  assert.equal(
    menuItems.some((item) => item.action === "reset"),
    false
  );
  assert.equal(
    menuItems.some((item) => item.action === "explore"),
    false
  );
  assert.equal(
    menuItems.find((item) => item.action === "closeOtherTabs")?.alternate,
    "option"
  );
  assert.equal(
    menuItems.find((item) => item.action === "reloadFromOrigin")?.alternate,
    "shift"
  );
});

const state: DemoMenuState = {
  activeTabKind: "web",
  canGoBack: false,
  canGoForward: false,
  canReopenTab: false,
  hasActiveTab: true,
  hasSplit: false,
  isBookmarked: false,
  isMuted: false,
  isPinned: false,
  sidebarVisible: true,
  spaces: [{ id: "personal", title: "Personal" }],
  supportedActions: items(demoMenus).flatMap((item) =>
    item.action ? [item.action] : []
  ),
  tabs: [{ id: "notes", title: "Notes" }],
  type: "lilo-demo:menu-state",
};

test("menu messages reject malformed state and language payloads", () => {
  assert.deepEqual(parseMenuMessage({ data: state }), state);

  const labels = {
    labels: { File: "Fichier", "Tab %d": "Onglet %d" },
    locale: "fr",
    type: "lilo-demo:menu-labels",
  };

  assert.deepEqual(parseMenuMessage({ data: labels }), labels);
  assert.equal(
    parseMenuMessage({ data: { type: "lilo-demo:menu-state" } }),
    null
  );
  assert.equal(
    parseMenuMessage({
      data: { labels: { File: 7 }, type: "lilo-demo:menu-labels" },
    }),
    null
  );
  assert.equal(parseMenuMessage({ data: "lilo-demo:ready" }), null);
});

test("menu availability follows navigation, selection, split and sidebar state", () => {
  for (const action of [
    "back",
    "forward",
    "reopenTab",
    "openAsTab",
    "findNext",
    "findPrevious",
    "nextTab",
    "previousTab",
    "closeOtherTabs",
    "nextSpace",
    "previousSpace",
    "separateSplit",
    "selectTab2",
  ]) {
    assert.equal(menuActionEnabled(action, state), false, action);
  }

  for (const action of [
    "sidebar",
    "closeTab",
    "split",
    "selectTab1",
    "selectTab9",
  ]) {
    assert.equal(menuActionEnabled(action, state), true, action);
  }

  assert.equal(menuActionEnabled("back", { ...state, canGoBack: true }), true);
  assert.equal(
    menuActionEnabled("separateSplit", { ...state, hasSplit: true }),
    true
  );
  assert.equal(
    menuActionEnabled("split", { ...state, canSplit: false }),
    false
  );
  assert.equal(
    menuActionEnabled("sidebar", { ...state, sidebarLocked: true }),
    false
  );
  assert.equal(
    menuActionEnabled("pin", { ...state, hasActiveTab: false }),
    false
  );
  assert.equal(
    menuActionEnabled("reload", { ...state, activeTabKind: "terminal" }),
    false
  );
  assert.equal(
    menuActionEnabled("newTerminal", { ...state, terminalEnabled: false }),
    false
  );
  assert.equal(
    menuActionEnabled("settings", { ...state, supportedActions: [] }),
    false
  );
  assert.equal(
    menuActionEnabled("copyURL", { ...state, hasPageURL: false }),
    false
  );
  assert.equal(
    menuActionEnabled("duplicate", { ...state, hasPageURL: false }),
    false
  );
  assert.equal(menuActionEnabled("undo", { ...state, editActions: {} }), false);
  assert.equal(
    menuActionEnabled("copy", { ...state, editActions: { copy: true } }),
    true
  );
});
