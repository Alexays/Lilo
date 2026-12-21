import assert from "node:assert/strict";
import test from "node:test";
import { splitGeometry } from "./splitGeometry";

test("split surfaces follow stored ratios and reading order", () => {
	const { panes } = splitGeometry({
		vertical: false, ratio: 0.25, first: { tabId: "a" },
		second: { vertical: true, ratio: 0.75, first: { tabId: "b" }, second: { tabId: "c" } },
	});
	assert.deepEqual(panes, [
		{ tabId: "a", x: 0, y: 0, width: 0.25, height: 1 },
		{ tabId: "b", x: 0.25, y: 0, width: 0.75, height: 0.75 },
		{ tabId: "c", x: 0.25, y: 0.75, width: 0.75, height: 0.25 },
	]);
});
