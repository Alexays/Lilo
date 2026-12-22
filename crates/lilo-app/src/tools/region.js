// Asks for an area of the page: a drag, or a click on the element outlined under the pointer. Resolves to its left,
// top, width and height in the viewport, null when the user gives up.
(hint) =>
  new Promise((resolve) => {
    globalThis.liloRegion?.(null);
    const LEAST = 4;
    const host = document.createElement("lilo-region");
    host.style.cssText = "all: initial; position: fixed; inset: 0; z-index: 2147483647; overflow: hidden; cursor: crosshair";
    const area = document.createElement("div");
    const say = document.createElement("div");
    say.textContent = hint;
    say.style.cssText =
      "position: absolute; top: 12px; left: 50%; transform: translateX(-50%); padding: 6px 12px; border-radius: 8px;" +
      "font: 500 13px system-ui; color: #fff; background: rgb(30 30 30 / 0.92)";
    host.attachShadow({ mode: "closed" }).append(area, say);
    let start, pointer, outlined, climb = 0;

    const draw = (rect) => {
      const [left, top, width, height] = rect ?? [0, 0, 0, 0];
      area.style.cssText =
        `position: absolute; box-sizing: border-box; left: ${left}px; top: ${top}px; width: ${width}px;` +
        `height: ${height}px; box-shadow: 0 0 0 100vmax rgb(0 0 0 / 0.25);` +
        (rect ? "border: 2px solid rgb(74 158 255 / 0.9)" : "");
    };
    const kept = ([left, top, right, bottom]) => {
      left = Math.max(0, Math.floor(left));
      top = Math.max(0, Math.floor(top));
      const width = Math.min(innerWidth, Math.ceil(right)) - left;
      const height = Math.min(innerHeight, Math.ceil(bottom)) - top;
      return width < LEAST || height < LEAST ? null : [left, top, width, height];
    };
    const outline = () => {
      if (!pointer || start) return;
      const under = (root) => root.elementsFromPoint(...pointer).find((element) => element !== host);
      let element = under(document);
      for (let inner; element?.shadowRoot && (inner = under(element.shadowRoot)) && inner !== element; ) element = inner;
      const page = (element) => !element || element === document.documentElement || element === document.body;
      let climbed = 0;
      while (climbed < climb && !page(element?.parentElement)) {
        element = element.parentElement;
        climbed++;
      }
      climb = climbed;
      const box = page(element) ? null : element.getBoundingClientRect();
      outlined = box && kept([box.left, box.top, box.right, box.bottom]);
      draw(outlined);
    };
    const dragged = (event) =>
      kept([
        Math.min(start[0], event.clientX),
        Math.min(start[1], event.clientY),
        Math.max(start[0], event.clientX),
        Math.max(start[1], event.clientY),
      ]);
    const events = {
      pointermove(event) {
        if (start) return draw(dragged(event));
        climb = 0;
        pointer = [event.clientX, event.clientY];
        outline();
      },
      pointerdown(event) {
        if (event.button) return;
        host.setPointerCapture(event.pointerId);
        pointer = start = [event.clientX, event.clientY];
      },
      pointerup(event) {
        if (!start) return;
        const moved = Math.max(Math.abs(event.clientX - start[0]), Math.abs(event.clientY - start[1])) >= LEAST;
        const rect = dragged(event);
        start = undefined;
        if (!moved) outline();
        done(moved ? rect : outlined);
      },
      mousedown() {},
      mouseup() {},
      click() {},
      contextmenu() {},
      keydown(event) {
        if (event.key === "Escape") done(null);
        else if (event.key === "Enter" && outlined) done(outlined);
        else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
          climb = Math.max(0, climb + (event.key === "ArrowUp" ? 1 : -1));
          outline();
        }
      },
    };
    const stop = (event) => {
      event.preventDefault();
      event.stopImmediatePropagation();
      events[event.type](event);
    };
    const left = () => document.hidden && done(null);
    const done = (rect) => {
      host.remove();
      for (const type in events) removeEventListener(type, stop, true);
      removeEventListener("scroll", outline, true);
      document.removeEventListener("visibilitychange", left);
      globalThis.liloRegion = undefined;
      // The capture comes after a frame without the outline.
      if (rect) requestAnimationFrame(() => requestAnimationFrame(() => resolve(rect)));
      else resolve(null);
    };
    globalThis.liloRegion = done;
    for (const type in events) addEventListener(type, stop, true);
    addEventListener("scroll", outline, true);
    document.addEventListener("visibilitychange", left);
    draw(null);
    document.documentElement.append(host);
  })
