import { defineConfig, type Plugin } from "vite";
import { readFileSync } from "node:fs";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { releaseNotesPlugin } from "./releaseNotesPlugin.ts";

/** The bar of DevTools is a page of its own, which loads nothing else. */
function devToolsBarPlugin(): Plugin {
	return {
		name: "lilo-devtools-bar",
		generateBundle() {
			this.emitFile({ type: "asset", fileName: "panels.html", source: readFileSync(new URL("./panels.html", import.meta.url), "utf8") });
		},
	};
}

function cspPlugin(): Plugin {
	return {
		name: "inject-csp",
		enforce: "post",
		generateBundle(_, bundle) {
			const htmlAsset = bundle["index.html"];
			if (htmlAsset?.type !== "asset") return;

			// Strict CSP for the privileged chrome, served over lilo-chrome://ui/
			// (ChromeUIResources). Where the scheme's origin is opaque (Stitch), 'self' matches
			// nothing: `lilo-chrome:` covers the entry script, lazy chunks and the stylesheet;
			// style-src keeps 'unsafe-inline' for style attributes (pager pane opacity/blur);
			// img-src covers the native file icons the scheme serves; img-src/font-src allow
			// data: for inline assets and future @font-face; connect-src covers Vite's
			// modulepreload polyfill fetches.
			// Build-only (`generateBundle` never runs in `vite dev`), so HMR is unaffected.
			const csp =
				"default-src 'none'; " +
				"script-src 'self' lilo-chrome:; " +
				"style-src 'self' lilo-chrome: 'unsafe-inline'; " +
				"img-src 'self' lilo-chrome: data: blob:; " +
				"media-src 'self' lilo-chrome:; " +
				"font-src data:; " +
				"connect-src 'self' lilo-chrome:; " +
				"base-uri 'none'; " +
				"form-action 'none'";
			htmlAsset.source = (htmlAsset.source as string).replace(
				/<head>/,
				`<head>\n    <meta http-equiv="Content-Security-Policy" content="${csp}" />`,
			);
		},
	};
}

// Keep only the native strings shared with chrome. Other catalogs load with their surfaces.
function stripNativeStringsPlugin(): Plugin {
	return {
		name: "strip-native-strings",
		enforce: "pre",
		load(id) {
			if (!id.endsWith("/i18n/locales/en.json?raw")) return null;
			const { whatsNew, agents, settings } = JSON.parse(readFileSync(id.slice(0, -4), "utf8"));
			delete whatsNew.releases;
			return `export default ${JSON.stringify(JSON.stringify({ whatsNew, agents, settings }))}`;
		},
		transform(code, id) {
			if (!/\/i18n\/locales\/[^/]+\.json$/.test(id)) return null;
			const catalog = JSON.parse(code);
			const shared = ["Delete %@?", "Delete %@ and its %d tabs?", "Its tabs stay in the sidebar.", "This cannot be undone."];
			catalog.native = Object.fromEntries(shared.map(key => [key, catalog.native[key]]));
			if (id.endsWith("/en.json")) {
				delete catalog.whatsNew;
				delete catalog.agents;
				delete catalog.settings;
			}
			else if (catalog.whatsNew) delete catalog.whatsNew.releases;
			return { code: JSON.stringify(catalog), map: null };
		},
	};
}

export default defineConfig({
	plugins: [
		// Scoped class names repeat thousands of times across the CSS and templates, so a
		// one-letter prefix instead of the default "svelte-" trims the embedded bundle.
		svelte({
			compilerOptions: {
				cssHash: ({ filename, css, hash }) => `s${hash(filename ?? css)}`,
				discloseVersion: false,
			},
		}),
		cspPlugin(),
		stripNativeStringsPlugin(),
		releaseNotesPlugin(),
		devToolsBarPlugin(),
	],
	build: {
		outDir: "../build/chrome-ui",
		emptyOutDir: true,
		// The bundle only ever runs in the app's WKWebView on macOS 27+ (Safari 27
		// engine), so target it exactly and skip legacy transpilation/polyfills.
		target: "safari27",
		cssMinify: "lightningcss",
		assetsInlineLimit: 0,
		// public/ holds images the app bundle ships as resources (project.yml); the embed is text only.
		copyPublicDir: false,
		// WebKit supports <link rel="modulepreload"> natively.
		modulePreload: { polyfill: false },
		rolldownOptions: {
			output: {
				entryFileNames: "index.js",
				minify: { compress: { dropConsole: true } },
				// The first frame in one chunk beside the entry: every boundary between chunks costs
				// import and export plumbing on each launch. The entry stays index.js, which the app times.
				codeSplitting: {
					groups: [{ name: "initial", tags: ["$initial"], test: (id) => !/\/(index\.html|src\/main\.ts)$/.test(id) }],
				},
			},
		},
	},
	base: "./",
});
