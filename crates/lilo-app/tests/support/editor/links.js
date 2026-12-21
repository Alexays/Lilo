window.dropLink = () => {
  requestAnimationFrame(function aim() {
    const row = document.querySelector(".tab-list [data-tab-id]");
    const box = row?.getBoundingClientRect();
    if (!box?.width) return requestAnimationFrame(aim);
    const dataTransfer = new DataTransfer();
    const send = type => row.dispatchEvent(new DragEvent(type, {
      clientX: box.x + box.width / 2, clientY: box.y + box.height / 2,
      dataTransfer, bubbles: true, cancelable: true,
    }));
    dataTransfer.setData("text/uri-list", "");
    if (send("dragover")) return requestAnimationFrame(aim);
    dataTransfer.setData("text/uri-list", "https://example.com/drop");
    send("drop");
  });
};
