import { on } from "../lib/bridge";

let reduce = $state(false);
export const hostReducesTransparency = () => reduce;

export function initPowerStore(): void {
	on("powerModeChanged", (data) => {
		if (typeof document !== "undefined") document.documentElement.classList.toggle("reduced-power", Boolean(data?.constrained));
	});
	on("reduceTransparencyChanged", (data) => {
		reduce = Boolean(data?.reduce);
	});
}
