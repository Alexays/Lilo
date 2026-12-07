import { clamp } from "./math";

export type RGB = {
	r: number;
	g: number;
	b: number;
};

const DEFAULT_SIDEBAR: RGB = { r: 128, g: 128, b: 128 };
const LIGHT_CONTRAST_RGB: RGB = { r: 0x1d, g: 0x1d, b: 0x1f };
const DARK_CONTRAST_RGB: RGB = { r: 0xf8, g: 0xf9, b: 0xfd };
// APCA lightness contrast (Lc): fluent text, and icons or states.
export const TEXT_CONTRAST = 60;
// Secondary text under the system's Increase contrast.
export const MORE_TEXT_CONTRAST = 75;
export const ICON_CONTRAST = 45;
// APCA's floor for a large non-text fill to stand apart from its surface.
const FILL_CONTRAST = 15;
// The sidebar of a Space without a color in each appearance (global.css --sidebar-bg).
const DEFAULT_LIGHT_SIDEBAR: RGB = { r: 0xea, g: 0xea, b: 0xea };
const DEFAULT_DARK_SIDEBAR: RGB = { r: 0x22, g: 0x22, b: 0x22 };
// The OKLab lightness step a Space color moves by until its appearance's text reads on it.
const SURFACE_STEP = 1 / 200;
const ELEVATED_FILL = 0.08;
const LIGHT_TEXT_ELEVATED_FILL = 0.16;
// The light-text selected surface, this far toward white.
const SELECTED_LIFT = 0.1;
// The dark-text selected surface: the sidebar this much lighter in OKLCH, keeping its tint (a lighter shade, not a white pill).
const LIGHT_SELECTED_LIFT = 0.04;
const LIGHT_SELECTED_MAX = 0.988;
const WHITE: RGB = { r: 255, g: 255, b: 255 };
const BLACK: RGB = { r: 0, g: 0, b: 0 };
// global.css --folder-well, as a mix toward white (light) or black (dark).
const FOLDER_WELL_LIGHT = 0.38;
const FOLDER_WELL_DARK = 0.17;
const VIOLET = "#6a56ee";
const VIOLET_RGB: RGB = { r: 0x6a, g: 0x56, b: 0xee };
// The neutral text steps (global.css --text-primary, -secondary, -muted) for light and dark text.
const LIGHT_TEXT = ["#ededf0", "#b6b6be", "#8c8c96"];
const DARK_TEXT = ["#18181b", "#3f3f46", "#62626c"];
const LIGHT_DANGER = "#b91c1c";
const DARK_DANGER = "#fca5a5";

function expandHex(hex: string): string {
	if (hex.length !== 3) {
		return hex;
	}

	return hex
		.split("")
		.map((char) => `${char}${char}`)
		.join("");
}

export function parseHexColor(input: string): RGB | null {
	const trimmed = input.trim().replace(/^#/, "");
	const normalized = expandHex(trimmed);
	if (!/^[0-9a-fA-F]{6}$/.test(normalized)) {
		return null;
	}

	const value = Number.parseInt(normalized, 16);
	return {
		r: (value >> 16) & 0xff,
		g: (value >> 8) & 0xff,
		b: value & 0xff,
	};
}

// Absolute chroma, not HSV saturation: a near-black like GitHub's #151012 has high HSV
// saturation but would only gray a tint out.
export function isChromaticHex(input: string | undefined): boolean {
	const color = parseHexColor(input ?? "");
	if (!color) return false;
	return Math.max(color.r, color.g, color.b) - Math.min(color.r, color.g, color.b) > 40;
}

export function toHex({ r, g, b }: RGB): string {
	return `#${[r, g, b]
		.map((channel) => clamp(channel, 0, 255).toString(16).padStart(2, "0"))
		.join("")}`;
}

function mix(base: RGB, target: RGB, ratio: number): RGB {
	return {
		r: Math.round(base.r + (target.r - base.r) * ratio),
		g: Math.round(base.g + (target.g - base.g) * ratio),
		b: Math.round(base.b + (target.b - base.b) * ratio),
	};
}

export function interpolateHexColors(
	start: string | undefined,
	end: string | undefined,
	ratio: number,
): string {
	const startColor = parseHexColor(start ?? "");
	const endColor = parseHexColor(end ?? "");
	const clampedRatio = Math.max(0, Math.min(1, ratio));

	if (startColor && endColor) {
		return toHex(mix(startColor, endColor, clampedRatio));
	}

	if (startColor) {
		return toHex(startColor);
	}

	if (endColor) {
		return toHex(endColor);
	}

	return start?.trim() || end?.trim() || "";
}

function linearize(channel: number): number {
	const normalized = channel / 255;
	if (normalized <= 0.03928) {
		return normalized / 12.92;
	}

	return ((normalized + 0.055) / 1.055) ** 2.4;
}

// OKLab, with Bjorn Ottosson's matrices.
export function toOklab(color: RGB): [number, number, number] {
	const [r, g, b] = [linearize(color.r), linearize(color.g), linearize(color.b)];
	const l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
	const m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
	const s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
	return [
		0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s,
		1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s,
		0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s,
	];
}

function linearSrgb(lightness: number, a: number, b: number): [number, number, number] {
	const l = lightness + 0.3963377774 * a + 0.2158037573 * b;
	const m = lightness - 0.1055613458 * a - 0.0638541728 * b;
	const s = lightness - 0.0894841775 * a - 1.291485548 * b;
	const [l3, m3, s3] = [l * l * l, m * m * m, s * s * s];
	return [
		4.0767416621 * l3 - 3.3077115913 * m3 + 0.2309699292 * s3,
		-1.2684380046 * l3 + 2.6097574011 * m3 - 0.3413193965 * s3,
		-0.0041960863 * l3 - 0.7034186147 * m3 + 1.707614701 * s3,
	];
}

export function fromOklab(lightness: number, a: number, b: number): RGB {
	const channel = (linear: number): number => {
		const v = clamp(linear, 0, 1);
		return Math.round((v <= 0.0031308 ? 12.92 * v : 1.055 * v ** (1 / 2.4) - 0.055) * 255);
	};
	const [r, g, blue] = linearSrgb(lightness, a, b);
	return { r: channel(r), g: channel(g), b: channel(blue) };
}

/** The color at `lightness` with the hue of `a`, `b` and as much of their chroma as sRGB holds there. */
function fitInSrgb(lightness: number, a: number, b: number): RGB {
	const fits = (scale: number) => linearSrgb(lightness, a * scale, b * scale).every((v) => v >= 0 && v <= 1);
	if (fits(1)) return fromOklab(lightness, a, b);
	let [low, high] = [0, 1];
	for (let i = 0; i < 16; i++) {
		const middle = (low + high) / 2;
		if (fits(middle)) low = middle;
		else high = middle;
	}
	return fromOklab(lightness, a * low, b * low);
}

function tone(background: RGB, foreground: RGB, amount: number): string {
	return toHex(mix(background, foreground, amount));
}

/**
 * `foreground`, darkened on a light `background` or lightened on a dark one until it clears
 * `minimum` (APCA Lc); `fallback` (the text color) when even black or white does not.
 */
export function ensureContrast(foreground: string, background: string, minimum: number, fallback: string): string {
	const fg = parseHexColor(foreground);
	const bg = parseHexColor(background);
	const guarded = fg && bg && guardContrast(fg, bg, minimum);
	return guarded ? toHex(guarded) : fallback;
}

/** `ensureContrast` on colors: null when even black or white does not clear `minimum`. */
function guardContrast(fg: RGB, bg: RGB, minimum: number): RGB | null {
	if (apcaContrast(fg, bg) >= minimum) return fg;
	const target = apcaContrast(BLACK, bg) >= apcaContrast(WHITE, bg) ? BLACK : WHITE;
	for (let step = 0.05; step <= 1.0001; step += 0.05) {
		const candidate = mix(fg, target, step);
		if (apcaContrast(candidate, bg) >= minimum) return candidate;
	}
	return null;
}

/**
 * What a Space color renders as, on its sidebar, its window frame and every swatch of it: the color itself, hue and
 * chroma kept (chroma as far as sRGB holds it), only made as much lighter (light appearance) or darker (dark) as that
 * appearance's text levels need to each read at their role's contrast, as three distinct steps, and Lilo's accent to
 * stand apart. NSColor+CSSHex mirrors it.
 */
export function spaceSurfaceColor(source: RGB, prefersDark: boolean, increaseContrast = false): RGB {
	const [primary, secondaryStep, mutedStep] = (prefersDark ? LIGHT_TEXT : DARK_TEXT).map((hex) => parseHexColor(hex)!);
	const primaryTarget = increaseContrast ? MORE_TEXT_CONTRAST : TEXT_CONTRAST;
	// Each level as surfaceVariables guards it (Increase contrast pushes secondary and muted on to its own bar), each
	// reaching its target with less contrast than the level above: primary over the elevated fill, the surface under
	// text that moves furthest toward it (cards, the address field), too. Lilo's violet stands apart as it is.
	const reads = (color: RGB) => {
		if (prefersLightText(color) !== prefersDark || apcaContrast(VIOLET_RGB, color) < FILL_CONTRAST) return false;
		if (elevatedContrast(primary, color) < primaryTarget) return false;
		let secondary = guardContrast(secondaryStep, color, TEXT_CONTRAST);
		let muted = guardContrast(mutedStep, color, ICON_CONTRAST);
		if (increaseContrast) {
			secondary = secondary && guardContrast(secondary, color, MORE_TEXT_CONTRAST);
			muted = muted && guardContrast(muted, color, MORE_TEXT_CONTRAST);
		}
		if (!secondary || !muted) return false;
		const [p, s, m] = [primary, secondary, muted].map((level) => apcaContrast(level, color));
		return p > s && s > m;
	};
	if (reads(source)) return source;
	const [lightness, a, b] = toOklab(source);
	for (let step = 1; ; step++) {
		const next = clamp(lightness + (prefersDark ? -step : step) * SURFACE_STEP, 0, 1);
		const color = fitInSrgb(next, a, b);
		if (reads(color) || next === 0 || next === 1) return color;
	}
}

/** `spaceSurfaceColor` of a hex color, as hex; no color is the appearance's grey. */
export function spaceSurfaceHex(color: string | undefined, prefersDark: boolean, increaseContrast = false): string {
	const source = parseHexColor(color ?? "") ?? (prefersDark ? DEFAULT_DARK_SIDEBAR : DEFAULT_LIGHT_SIDEBAR);
	return toHex(spaceSurfaceColor(source, prefersDark, increaseContrast));
}

export function deriveSidebarThemeVariables(
	input: string | undefined,
	prefersDark: boolean,
	glass = false,
	increaseContrast = false,
): Record<string, string> {
	return surfaceVariables(parseHexColor(spaceSurfaceHex(input, prefersDark, increaseContrast))!, glass);
}

// APCA 0.0.98G luminance: WCAG 2's ratio favors dark text on saturated mid tones (a medium blue or red) that read
// far better with light text, so the text's polarity is chosen perceptually.
export function apcaLuminance(color: RGB): number {
	const y = 0.2126729 * (color.r / 255) ** 2.4 + 0.7151522 * (color.g / 255) ** 2.4 + 0.072175 * (color.b / 255) ** 2.4;
	return y > 0.022 ? y : y + (0.022 - y) ** 1.414;
}

/** APCA lightness contrast of `text` on `background`, as an absolute Lc (0 to about 106). */
export function apcaContrast(text: RGB, background: RGB): number {
	const t = apcaLuminance(text);
	const b = apcaLuminance(background);
	const contrast = b > t ? (b ** 0.56 - t ** 0.57) * 1.14 : (b ** 0.65 - t ** 0.62) * 1.14;
	return Math.abs(contrast) < 0.1 ? 0 : (Math.abs(contrast) - 0.027) * 100;
}

/** Whether light text reads better than dark text on `color`, by APCA: the polarity every surface's text takes. */
export function prefersLightText(color: RGB): boolean {
	return apcaContrast(DARK_CONTRAST_RGB, color) >= apcaContrast(LIGHT_CONTRAST_RGB, color);
}

/** Lc of `text` on the fill that moves `surface` furthest toward it, the elevated card. */
function elevatedContrast(text: RGB, surface: RGB): number {
	return apcaContrast(text, mix(surface, text, apcaLuminance(text) >= 0.5 ? LIGHT_TEXT_ELEVATED_FILL : ELEVATED_FILL));
}

/** The primary text of the polarity that reads on `color`; pure black or white of that polarity when the primary is under
 * the text threshold on the elevated card. A Space's surface is chosen so that its primary reads: its text never moves. */
function textColor(color: RGB): RGB {
	const light = prefersLightText(color);
	const primary = parseHexColor((light ? LIGHT_TEXT : DARK_TEXT)[0])!;
	if (elevatedContrast(primary, color) >= TEXT_CONTRAST) return primary;
	return light ? WHITE : BLACK;
}

/**
 * Every sidebar variable over `sidebar`: neutral text of the polarity that reads on it, guarded to its threshold, and
 * Lilo's violet as the accent. On `glass`, the opaque fills keep their color at 70%, so the glass shows through them
 * while their text keeps about the contrast it has on the solid fill. Hover, pressed, separators and the selected surface
 * are translucent layers, so they hold on glass as they are.
 */
export function surfaceVariables(sidebar: RGB, glass = false): Record<string, string> {
	const sidebarHex = toHex(sidebar);
	const contrastColor = textColor(sidebar);
	const darkText = apcaLuminance(contrastColor) < 0.5;
	const [primary, secondaryStep, mutedStep] = darkText ? DARK_TEXT : LIGHT_TEXT;
	const soft = parseHexColor(primary)!;
	const best = contrastColor === WHITE || contrastColor === BLACK;
	const sidebarContrast = best ? toHex(contrastColor) : primary;
	const [lightness, a, b] = toOklab(sidebar);
	const selectedSolid = darkText
		? fitInSrgb(Math.min(lightness + LIGHT_SELECTED_LIFT, LIGHT_SELECTED_MAX), a, b)
		: mix(sidebar, WHITE, SELECTED_LIFT);
	const selected = darkText ? toHex(selectedSolid) : `color-mix(in srgb, #ffffff ${SELECTED_LIFT * 100}%, transparent)`;
	const accent = ensureContrast(VIOLET, sidebarHex, FILL_CONTRAST, sidebarContrast);
	const accentRgb = parseHexColor(accent)!;
	const label = apcaContrast(WHITE, accentRgb) >= TEXT_CONTRAST ? "#ffffff" : DARK_TEXT[0];
	const fill = (amount: number): string =>
		glass ? `color-mix(in srgb, ${tone(sidebar, soft, amount)} 70%, transparent)` : tone(sidebar, soft, amount);
	const layer = (percent: number): string => `color-mix(in srgb, ${darkText ? "#000000" : "#ffffff"} ${percent}%, transparent)`;
	const secondary = ensureContrast(secondaryStep, sidebarHex, TEXT_CONTRAST, sidebarContrast);
	const muted = ensureContrast(mutedStep, sidebarHex, ICON_CONTRAST, sidebarContrast);

	return {
		"--sidebar-bg": sidebarHex,
		"--sidebar-contrast": sidebarContrast,
		"--sidebar-secondary": secondary,
		"--sidebar-muted": muted,
		"--sidebar-secondary-more": ensureContrast(secondary, sidebarHex, MORE_TEXT_CONTRAST, sidebarContrast),
		"--sidebar-muted-more": ensureContrast(muted, sidebarHex, MORE_TEXT_CONTRAST, sidebarContrast),
		"--sidebar-panel": fill(darkText ? 0.05 : 0.12),
		"--sidebar-subtle": fill(darkText ? 0.03 : 0.08),
		// A light sidebar's hover darkens less than its selected row lightens: the selection stays the stronger.
		"--sidebar-hover": layer(darkText ? 3 : 6),
		"--sidebar-active": layer(darkText ? 7 : 8.5),
		"--sidebar-selected": selected,
		"--sidebar-sel": selected,
		"--sidebar-sel-solid": toHex(selectedSolid),
		"--sidebar-sel-ring": `color-mix(in srgb, ${sidebarContrast} 6%, transparent)`,
		"--sidebar-elevated": fill(darkText ? ELEVATED_FILL : LIGHT_TEXT_ELEVATED_FILL),
		"--sidebar-border": `color-mix(in srgb, ${darkText ? "#000000" : "#ffffff"} 8%, transparent)`,
		"--sidebar-separator": layer(6),
		"--sidebar-accent": accent,
		"--sidebar-accent-hover": toHex(mix(accentRgb, contrastColor, 0.1)),
		"--sidebar-accent-text": label,
		"--sidebar-danger": ensureContrast(darkText ? LIGHT_DANGER : DARK_DANGER, sidebarHex, TEXT_CONTRAST, sidebarContrast),
		"--sidebar-shadow": darkText ? "rgba(0, 0, 0, 0.08)" : "rgba(0, 0, 0, 0.32)",
	};
}

/** The folder's color, guarded to the icon threshold on the sidebar and on its open well (the sidebar's text color when it cannot be). */
export function deriveFolderColorVariables(
	folderColor: string,
	sidebarBg: string,
): { "--folder-accent": string } {
	const sidebar = parseHexColor(sidebarBg) ?? DEFAULT_SIDEBAR;
	const text = textColor(sidebar);
	const darkText = apcaLuminance(text) < 0.5;
	const well = toHex(mix(sidebar, darkText ? WHITE : BLACK, darkText ? FOLDER_WELL_LIGHT : FOLDER_WELL_DARK));
	const textHex = toHex(text);
	return {
		"--folder-accent": ensureContrast(ensureContrast(folderColor, well, ICON_CONTRAST, textHex), sidebarBg, ICON_CONTRAST, textHex),
	};
}
