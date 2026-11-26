import assert from "node:assert/strict";
import test from "node:test";

// Plain Node (no jsdom): a fake window, document and node are enough for the window blur path.
type FakeElement = { localName: string };

function installFakeDom(): { window: EventTarget; document: { activeElement: FakeElement | null } } {
	const win = new EventTarget();
	const doc = Object.assign(new EventTarget(), { activeElement: { localName: "body" } as FakeElement | null });
	Object.assign(globalThis, { window: win, document: doc });
	return { window: win, document: doc };
}

function fakeNode(children: FakeElement[]) {
	return { contains: (element: unknown) => children.includes(element as FakeElement) };
}

test("focus moving into an embedded tab's surface dismisses, as a press into an iframe does", async () => {
	const { window, document } = installFakeDom();
	const { dismissable } = await import("./dismissable");
	let dismissed = 0;
	const cleanup = dismissable({ onDismiss: () => dismissed++ })(fakeNode([]) as unknown as HTMLElement);

	document.activeElement = { localName: "stitch-surface" };
	window.dispatchEvent(new Event("blur"));
	assert.equal(dismissed, 1);

	(cleanup as () => void)();
});

test("the app losing focus keeps the node open", async () => {
	const { window, document } = installFakeDom();
	const { dismissable } = await import("./dismissable");
	let dismissed = 0;
	const inside = { localName: "button" };
	const cleanup = dismissable({ onDismiss: () => dismissed++ })(fakeNode([inside]) as unknown as HTMLElement);

	document.activeElement = inside;
	window.dispatchEvent(new Event("blur"));
	document.activeElement = { localName: "body" };
	window.dispatchEvent(new Event("blur"));
	assert.equal(dismissed, 0);

	(cleanup as () => void)();
});
