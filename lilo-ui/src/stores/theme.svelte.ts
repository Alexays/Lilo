// The theme the sidebar was last derived for: folder colors are guarded against it.

import { deriveFolderColorVariables, spaceSurfaceHex } from "../lib/sidebarTheme";
import { getPageShell } from "./panels.svelte";
import { isVerticalLayout } from "./tabLayout.svelte";
import { getActiveTab } from "./tabs.svelte";

export const FOLDER_COLORS = ["#5b7cff", "#5fd79a", "#ffcc57", "#ff8a5b", "#f06aa6", "#9b7cff", "#4ecdc4", "#8a9ba8"];

let context = $state({ sidebarBg: "#f5f5f7", prefersDark: false, shellBg: "#fefefe", increaseContrast: false });
// Per folder color for the current theme; a theme change starts it over.
let cache = new Map<string, string>();

export function setThemeContext(sidebarBg: string, prefersDark: boolean, shellBg: string, increaseContrast: boolean): void {
	if (context.sidebarBg === sidebarBg && context.prefersDark === prefersDark && context.increaseContrast === increaseContrast) return;
	cache = new Map();
	context = { sidebarBg, prefersDark, shellBg, increaseContrast };
}

/** The bar's color while a system screen or a conversation covers the page, as a web page lends its own. A system
 * screen gives none beside a vertical sidebar, whose layout keeps the page's. */
export function shellBarColor(): string | undefined {
	if (getPageShell()) return isVerticalLayout() ? undefined : context.shellBg;
	// The conversation's background: `--bg-primary` (global.css).
	return getActiveTab()?.kind === "agent" ? (context.prefersDark ? "#0c0c0e" : "#ffffff") : undefined;
}

export function themeSidebarBackground(): string {
	return context.sidebarBg;
}

/** A Space color as its sidebar wears it in the current appearance: what every swatch of a Space color shows. */
export function spaceSurface(color: string | undefined): string {
	return spaceSurfaceHex(color, context.prefersDark, context.increaseContrast);
}

/** The inline style giving a folder row its guarded color. */
export function folderColorStyle(color: string | undefined): string {
	const { sidebarBg } = context;
	const key = color ?? "";
	const cached = cache.get(key);
	if (cached) return cached;
	const style = `--folder-accent: ${deriveFolderColorVariables(key, sidebarBg)["--folder-accent"]};`;
	cache.set(key, style);
	return style;
}
