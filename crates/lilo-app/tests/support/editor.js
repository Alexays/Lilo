// The settings panel moves during opening. Require the same hit point on consecutive frames.
window.locate = step => {
  let last;
  requestAnimationFrame(function locate() {
    const title = step === "saved" ? "Travelz" : "Travel";
    const el = step === "search" ? document.querySelector(".settings-search input")
      : step === "name" ? document.querySelector(".identity-name-input")
      : [...document.querySelectorAll(".ui-list-row-title")].find(e => e.textContent === title)?.closest(".ui-list-row")?.querySelector("button");
    const box = el?.getBoundingClientRect();
    const x = Math.round(box?.x + box?.width / 2), y = Math.round(box?.y + box?.height / 2);
    if (!el || last?.x !== x || last.y !== y || !el.contains(document.elementFromPoint(x, y))) {
      last = {x, y};
      return requestAnimationFrame(locate);
    }
    if (step === "search") document.addEventListener("pointerdown", e => {
      if (e.target !== el) window.webkit.messageHandlers.lilo.postMessage({action: "reportChromeError", step, hit: e.target.tagName});
    }, {once: true, capture: true});
    window.webkit.messageHandlers.probe.postMessage({x, y, value: el.value});
  });
};
