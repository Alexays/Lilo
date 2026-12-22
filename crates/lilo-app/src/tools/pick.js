// Resolves to the point of the next click in the viewport, which the page does not get; null for Escape.
new Promise((resolve) => {
  globalThis.liloPick?.(null);
  const types = ["pointerdown", "pointerup", "mousedown", "mouseup", "click", "keydown"];
  const heard = (event) => {
    if (event.type === "keydown" && event.key !== "Escape") return;
    event.preventDefault();
    event.stopImmediatePropagation();
    if (event.type === "click") done([event.clientX, event.clientY]);
    if (event.type === "keydown") done(null);
  };
  const done = (point) => {
    for (const type of types) removeEventListener(type, heard, true);
    globalThis.liloPick = undefined;
    resolve(point);
  };
  globalThis.liloPick = done;
  for (const type of types) addEventListener(type, heard, true);
})
