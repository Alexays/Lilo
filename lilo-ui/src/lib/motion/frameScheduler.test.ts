import { test } from "node:test";
import assert from "node:assert/strict";
import { createFrameScheduler } from "./frameScheduler";

test("a frame request that never runs does not hold back the next one", () => {
  // A hidden page runs none of its frame requests; once shown it runs the ones made since.
  let shown = false;
  const callbacks = new Map<number, FrameRequestCallback>();
  let next = 0;
  globalThis.requestAnimationFrame = (callback) => {
    next += 1;
    if (shown) callbacks.set(next, callback);
    return next;
  };
  globalThis.cancelAnimationFrame = (id) => void callbacks.delete(id);
  const runFrame = () => {
    const due = [...callbacks.values()];
    callbacks.clear();
    for (const callback of due) callback(0);
  };

  const scheduler = createFrameScheduler();
  const ran: string[] = [];
  scheduler.schedule(() => ran.push("hidden"));
  shown = true;
  runFrame();
  assert.equal(ran.length, 0);

  scheduler.schedule(() => ran.push("shown"));
  runFrame();
  assert.deepEqual(ran, ["shown"]);
});
