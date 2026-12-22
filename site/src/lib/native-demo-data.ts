import type { BridgeTerminalTheme } from "../../../lilo-ui/src/lib/bridge/protocol";
import en from "../../../lilo-ui/src/lib/i18n/locales/en.json?raw";
import fr from "../../../lilo-ui/src/lib/i18n/locales/fr.json?raw";
import menus from "../../../crates/lilo-app/src/menus.rs?raw";
import terminal from "../../../crates/lilo-app/src/terminal/theme.rs?raw";
import type { NativeCatalogs } from "../demo/native-copy";
import type { NativeShortcutAction } from "../demo/settings-state";
import { readActions, readTable } from "./native-sources";
import type { RustValue } from "./native-sources";

export interface NativeDemoData {
  copy: NativeCatalogs;
  shortcuts: NativeShortcutAction[];
  terminalThemes: BridgeTerminalTheme[];
}

const shortcuts = readActions(menus).map(
  ({ ordinal, ...action }): NativeShortcutAction =>
    ordinal ? { ...action, args: [ordinal] } : action
);

const themeSource = "crates/lilo-app/src/terminal/theme.rs";

const colors = (value: RustValue) =>
  (Array.isArray(value) ? value : []).map(
    (color) => `#${color.toString(16).padStart(6, "0")}`
  );

const solarized = readTable(terminal, "SOLARIZED", themeSource);

const terminalThemes = readTable(terminal, "PRESETS", themeSource).map(
  (preset): BridgeTerminalTheme => {
    const [id, name, main, palette] = Array.isArray(preset) ? preset : [];
    const [background, foreground] = colors(main);

    return {
      background,
      foreground,
      id: String(id),
      name: String(name),
      palette: colors(Array.isArray(palette) ? palette : solarized),
    };
  }
);

// SAFETY: both catalogs are trusted repository JSON; only their native namespace is shipped.
const copy = {
  en: JSON.parse(en).native,
  fr: JSON.parse(fr).native,
} as NativeCatalogs;

export const nativeDemoData: NativeDemoData = {
  copy,
  shortcuts,
  terminalThemes,
};
