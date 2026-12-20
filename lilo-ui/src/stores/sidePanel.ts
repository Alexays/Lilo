import { on } from "../lib/bridge";

/** Chrome overlays anchored to the content's right edge stop at the extension side panel. */
export function initSidePanelStore(): void {
	on("extensionSurfaceChanged", ({ id, panel }) => {
		const style = document.documentElement.style;
		if (id && panel) style.setProperty("--side-panel-width", "min(360px, 40vw)");
		else style.removeProperty("--side-panel-width");
	});
}
