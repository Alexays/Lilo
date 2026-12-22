// Gives the page's texts to translate, the ones on screen first, or gives a translated page its own back.
(() => {
  if (globalThis.liloTranslation) {
    liloTranslation.stop();
    return null;
  }
  const foreign = "script, style, noscript, code, pre, kbd, samp, svg, [translate=no], .notranslate";
  const labels = ["placeholder", "title", "alt", "aria-label", "value"];
  const labelled = "[placeholder], [title], [alt], [aria-label], input[value]";
  // For each text node or labelled element, its own text and the one shown, by attribute ("" for a node's).
  const known = new WeakMap();
  const read = (node, name) => (name ? node.getAttribute(name) : node.data);
  const write = (node, name, text) => (name ? node.setAttribute(name, text) : (node.data = text));
  const holder = (node, name) => (name ? node : (node.parentElement ?? node.parentNode?.host));
  let [queue, batch, timer, wake] = [[], [], 0, null];

  const add = (node, name = "") => {
    const [text, parent] = [read(node, name), holder(node, name)];
    if (!parent || !text || !/\p{L}/u.test(text) || known.get(node)?.[name]?.shown === text) return;
    // A value is a label on a button only: on any other field it is what the user typed, as is a textarea's text.
    if (name === "value" && !(node.localName === "input" && /^(button|submit|reset)$/.test(node.type))) return;
    if (parent.isContentEditable || parent.closest(name ? foreign : `${foreign}, textarea`)) return;
    queue.push({ node, name, text });
  };
  // An observer stops at a shadow root: each open one is watched on its own.
  const watch = (root) => {
    observer.observe(root, { childList: true, subtree: true, characterData: true, attributeFilter: labels });
    collect(root);
  };
  const collect = (root) => {
    const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
    for (let node = root; node; node = walker.nextNode()) {
      if (node.nodeType === Node.TEXT_NODE) add(node);
      if (node.nodeType !== Node.ELEMENT_NODE) continue;
      if (node.matches(labelled)) labels.forEach((name) => add(node, name));
      if (node.shadowRoot && !node.closest(foreign)) watch(node.shadowRoot);
    }
  };
  const observer = new MutationObserver((records) => {
    for (const { type, target, attributeName, addedNodes } of records) {
      if (type === "childList") addedNodes.forEach(collect);
      else add(target, attributeName ?? "");
    }
    tell();
  });
  const texts = () => batch.map(({ text }) => text.trim());
  // Bursts of changes go out as one batch, each text once, as it is by then.
  const tell = () => {
    if (!wake || !queue.length || timer) return;
    timer = setTimeout(() => {
      timer = 0;
      batch = queue.filter(({ node, name, text }) => read(node, name) === text);
      queue = [];
      if (!batch.length) return;
      wake(texts());
      wake = null;
    }, 300);
  };

  watch(document.body ?? document.documentElement);
  const onScreen = ({ node, name }) => {
    const rect = holder(node, name).getBoundingClientRect();
    return rect.bottom > 0 && rect.top < innerHeight && rect.right > 0 && rect.left < innerWidth;
  };
  const below = [];
  for (const item of queue) (onScreen(item) ? batch : below).push(item);
  batch.push(...below);
  queue = [];

  const run = Math.random();
  globalThis.liloTranslation = {
    run,
    // The texts the page adds or changes from here on; null once it has its own back.
    next: () => new Promise((resolve) => {
      wake = resolve;
      tell();
    }),
    put: (from, translated) => {
      translated.forEach((text, at) => {
        const { node, name, text: own } = batch[from + at];
        if (read(node, name) !== own) return;
        const shown = own.match(/^\s*/)[0] + text.trim() + own.match(/\s*$/)[0];
        known.set(node, { ...known.get(node), [name]: { own, shown } });
        if (shown !== own) write(node, name, shown);
      });
      return true;
    },
    stop: () => {
      delete globalThis.liloTranslation;
      observer.disconnect();
      clearTimeout(timer);
      wake?.(null);
      const restore = (root) => {
        const walker = document.createTreeWalker(root, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
        for (let node = root; node; node = walker.nextNode()) {
          for (const [name, { own, shown }] of Object.entries(known.get(node) ?? {})) {
            if (read(node, name) === shown) write(node, name, own);
          }
          if (node.shadowRoot) restore(node.shadowRoot);
        }
      };
      restore(document.documentElement);
    },
  };
  return { run, texts: texts() };
})()
