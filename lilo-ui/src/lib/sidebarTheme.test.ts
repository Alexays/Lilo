import assert from "node:assert/strict";
import test from "node:test";
import { PASTEL_COLORS } from "../components/settings/profilesModel";
import { apcaContrast, apcaLuminance, deriveFolderColorVariables, deriveSidebarThemeVariables, ensureContrast, ICON_CONTRAST, MORE_TEXT_CONTRAST, spaceSurfaceHex, TEXT_CONTRAST } from "./sidebarTheme";

function rgb(hex: string): { r: number; g: number; b: number } {
	const value = Number.parseInt(hex.slice(1), 16);
	return { r: (value >> 16) & 0xff, g: (value >> 8) & 0xff, b: value & 0xff };
}

/** OKLCH lightness, chroma and hue in degrees of an 8-bit color. */
function oklch(hex: string): { l: number; c: number; h: number } {
	const linear = Object.values(rgb(hex)).map((channel) => {
		const v = channel / 255;
		return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
	});
	const [l, m, s] = [
		[0.4122214708, 0.5363325363, 0.0514459929],
		[0.2119034982, 0.6806995451, 0.1073969566],
		[0.0883024619, 0.2817188376, 0.6299787005],
	].map((row) => Math.cbrt(row[0] * linear[0] + row[1] * linear[1] + row[2] * linear[2]));
	const a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
	const b = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
	return {
		l: 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
		c: Math.hypot(a, b),
		h: ((Math.atan2(b, a) * 180) / Math.PI + 360) % 360,
	};
}

test("a Space's sidebar is its color, only lit or dimmed until its text reads", () => {
	for (const space of [...PASTEL_COLORS, "#1a3a8a"]) {
		for (const prefersDark of [false, true]) {
			const vars = deriveSidebarThemeVariables(space, prefersDark);
			const label = `${space} ${prefersDark ? "dark" : "light"}`;
			assert.ok(apcaContrast(rgb(vars["--sidebar-contrast"]), rgb(vars["--sidebar-bg"])) >= TEXT_CONTRAST, label);
			assert.equal(apcaLuminance(rgb(vars["--sidebar-contrast"])) < 0.5, !prefersDark, `${label}: text polarity`);
			const [picked, derived] = [oklch(space), oklch(vars["--sidebar-bg"])];
			const drift = Math.abs(((derived.h - picked.h + 540) % 360) - 180);
			assert.ok(drift <= 6, `${label}: hue drift ${drift.toFixed(1)}`);
			assert.ok(derived.c >= picked.c * 0.6, `${label}: chroma ${picked.c.toFixed(3)} to ${derived.c.toFixed(3)}`);
		}
	}
});

test("a Space color its text already reads on is the sidebar as picked", () => {
	assert.equal(spaceSurfaceHex("#f4bb8c", false), "#f4bb8c");
	assert.equal(spaceSurfaceHex("#1a3a8a", true), "#1a3a8a");
	assert.equal(deriveSidebarThemeVariables("#9bd3b4", false)["--sidebar-bg"], "#9bd3b4");
});

test("the light selected row is a lighter shade of the Space color, not white", () => {
	for (const space of ["#8b7cf6", "#4c9aff", "#3fb27f", "#e0a458"]) {
		const vars = deriveSidebarThemeVariables(space, false);
		const bg = oklch(vars["--sidebar-bg"]);
		const selected = oklch(vars["--sidebar-selected"]);
		assert.ok(selected.l - bg.l >= 0.03, `${space}: lift ${(selected.l - bg.l).toFixed(3)}`);
		assert.ok(selected.c >= bg.c * 0.6, `${space}: chroma ${selected.c.toFixed(3)}`);
		assert.notEqual(vars["--sidebar-selected"], "#ffffff");
	}
});

test("a Space without a color takes the grey the native frame starts with", () => {
	// MainWindowController.defaultSidebarCSSColor and global.css --sidebar-bg.
	assert.equal(deriveSidebarThemeVariables(undefined, false)["--sidebar-bg"], "#eaeaea");
	assert.equal(deriveSidebarThemeVariables(undefined, true)["--sidebar-bg"], "#222222");
});

test("a gray Space stays gray", () => {
	for (const dark of [false, true]) assert.ok(oklch(deriveSidebarThemeVariables("#808080", dark)["--sidebar-bg"]).c < 0.002);
});

test("ensureContrast leaves a passing color unchanged", () => {
	assert.equal(ensureContrast("#000000", "#ffffff", TEXT_CONTRAST, "#123456"), "#000000");
});

test("ensureContrast darkens on a light background and lightens on a dark one", () => {
	const onLight = ensureContrast("#c9b8f0", "#e2daf1", ICON_CONTRAST, "#1d1d1f");
	assert.ok(apcaContrast(rgb(onLight), rgb("#e2daf1")) >= ICON_CONTRAST);
	assert.ok(channelSum(onLight) < channelSum("#c9b8f0"));

	const onDark = ensureContrast("#3a3550", "#1a1a2e", ICON_CONTRAST, "#f8f9fd");
	assert.ok(apcaContrast(rgb(onDark), rgb("#1a1a2e")) >= ICON_CONTRAST);
	assert.ok(channelSum(onDark) > channelSum("#3a3550"));
});

test("ensureContrast falls back when no step reaches the threshold", () => {
	assert.equal(ensureContrast("#808080", "#808080", 110, "#1d1d1f"), "#1d1d1f");
});

test("every derived text and icon color clears its threshold", () => {
	for (const input of ["#b18cff", "#5c7cf6", "#00c000", "#fff4cc", "#ffe9a8", "#9ad6ff", "#ff6a00", "#1a1a2e", "#000000", "#ffffff", undefined]) {
		for (const dark of [false, true]) {
			const vars = deriveSidebarThemeVariables(input, dark);
			const bg = rgb(vars["--sidebar-bg"]);
			const label = `${input ?? "default"} ${dark ? "dark" : "light"}`;
			for (const name of ["--sidebar-contrast", "--sidebar-secondary", "--sidebar-danger"]) {
				const ratio = apcaContrast(rgb(vars[name]), bg);
				assert.ok(ratio >= TEXT_CONTRAST, `${label} ${name}: ${ratio.toFixed(0)} Lc`);
			}
			assert.ok(apcaContrast(rgb(vars["--sidebar-contrast"]), rgb(vars["--sidebar-sel-solid"])) >= TEXT_CONTRAST, `${label} on selected`);
			assert.ok(apcaContrast(rgb(vars["--sidebar-muted"]), bg) >= ICON_CONTRAST, `${label} --sidebar-muted`);
			for (const name of ["--sidebar-secondary-more", "--sidebar-muted-more"]) {
				// A mid-tone Space color can hold no text at that level: the text then takes the primary color.
				const ratio = apcaContrast(rgb(vars[name]), bg);
				assert.ok(ratio >= MORE_TEXT_CONTRAST || vars[name] === vars["--sidebar-contrast"], `${label} ${name}: ${ratio.toFixed(0)} Lc`);
			}
			assert.ok(apcaContrast(rgb(vars["--sidebar-accent"]), bg) >= 15, `${label}: the accent stands apart`);
			assert.ok(apcaContrast(rgb(vars["--sidebar-accent-text"]), rgb(vars["--sidebar-accent"])) >= TEXT_CONTRAST, `${label} accent text`);
		}
	}
});

test("the variable set is the same for every input", () => {
	assert.deepEqual(
		Object.keys(deriveSidebarThemeVariables("#b18cff", false)),
		Object.keys(deriveSidebarThemeVariables(undefined, true)),
	);
});

function channelSum(hex: string): number {
	const { r, g, b } = rgb(hex);
	return r + g + b;
}

test("every palette folder color clears the icon threshold on the sidebar and its open well", () => {
	const palette = ["#5b7cff", "#5fd79a", "#ffcc57", "#ff8a5b", "#f06aa6", "#9b7cff", "#4ecdc4", "#8a9ba8"];
	for (const space of ["#b18cff", "#1a1a2e", "#ffcc57"]) {
		for (const dark of [false, true]) {
			const sidebar = deriveSidebarThemeVariables(space, dark)["--sidebar-bg"];
			const well = dark ? over(sidebar, "#000000", 0.17) : over(sidebar, "#ffffff", 0.38);
			for (const color of palette) {
				const accent = rgb(deriveFolderColorVariables(color, sidebar)["--folder-accent"]);
				const label = `${color} on ${space} ${dark ? "dark" : "light"}`;
				assert.ok(apcaContrast(accent, rgb(sidebar)) >= ICON_CONTRAST, `${label}: sidebar`);
				assert.ok(apcaContrast(accent, well) >= ICON_CONTRAST, `${label}: well`);
			}
		}
	}
});

function over(base: string, layer: string, amount: number): { r: number; g: number; b: number } {
	const [a, b] = [rgb(base), rgb(layer)];
	return { r: a.r + (b.r - a.r) * amount, g: a.g + (b.g - a.g) * amount, b: a.b + (b.b - a.b) * amount };
}
