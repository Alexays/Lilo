// Resolve hit targets after layout. All pointer and keyboard input comes from Stitch.
window.locate = step => {
  function locate() {
    const row = [...document.querySelectorAll(".ui-list-row")]
      .find(el => el.querySelector(".ui-list-row-title")?.textContent === (step === "saved" ? "Travelz" : "Travel"));
    const el = step === "search" ? document.querySelector(".settings-search input")
      : (step === "edit" || step === "saved") ? row?.querySelector("button")
      : document.querySelector(".identity-name-input");
    if (el) {
      const {x, y, width, height} = el.getBoundingClientRect();
      const cx = Math.round(x + width / 2), cy = Math.round(y + height / 2);
      if (width && height && el.contains(document.elementFromPoint(cx, cy))) {
        window.webkit.messageHandlers.probe.postMessage({x: cx, y: cy, value: el.value});
        return;
      }
    }
    requestAnimationFrame(locate);
  }
  requestAnimationFrame(locate);
};
