import assert from "node:assert/strict";
import test, { mock } from "node:test";

type Receiver = {
	receive(msg: Record<string, unknown>): void;
};

(globalThis as { window?: unknown }).window = { __liloBootstrapEvents: [] };
const { on } = await import("./index");
const receiver = (globalThis as unknown as { window: { __lilo: Receiver } }).window.__lilo;

test("a throwing handler leaves the others delivered, then reaches native", () => {
	const error = mock.method(console, "error", () => {});
	const seen: string[] = [];
	const disposers = [
		on("urlCopied", () => {
			throw new Error("boom");
		}),
		on("urlCopied", () => seen.push("second handler")),
	];
	try {
		assert.throws(() => receiver.receive({ event: "urlCopied" }), /boom/, "the call still fails for native to log");
		assert.deepEqual(seen, ["second handler"]);
		assert.equal(error.mock.callCount(), 1);
	} finally {
		for (const dispose of disposers) dispose();
		error.mock.restore();
	}
});
