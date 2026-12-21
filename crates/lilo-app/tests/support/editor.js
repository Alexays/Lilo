// Resolve hit targets after layout. All pointer and keyboard input comes from Stitch.
window.locate = step => {
  function locate() {
    const row = [...document.querySelectorAll(".ui-list-row-title")].find(el => el.textContent === (step === "saved" ? "Travelz" : "Travel"));
    const el = step === "search" ? document.querySelector(".settings-search input")
      : (step === "edit" || step === "saved") ? row?.closest(".ui-list-row")?.querySelector("button")
      : document.querySelector(".identity-name-input");
    if (el) {
      const {x, y, width, height} = el.getBoundingClientRect(), cx = Math.round(x + width / 2), cy = Math.round(y + height / 2);
      if (width && height && el.contains(document.elementFromPoint(cx, cy))) {
        if (step === "search") document.addEventListener("pointerdown", e => {
          if (e.target !== el) window.webkit.messageHandlers.lilo.postMessage({action: "reportChromeError", step, hit: e.target.tagName});
        }, {once: true, capture: true});
        window.webkit.messageHandlers.probe.postMessage({x: cx, y: cy, value: el.value});
        return;
      }
    }
    requestAnimationFrame(locate);
  }
  requestAnimationFrame(locate);
};
