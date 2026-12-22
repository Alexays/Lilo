// Shows `source` with numbered lines in a blank page.
(title, source) => {
  document.title = title;
  const style = document.createElement("style");
  style.textContent = `
    :root { color-scheme: light dark }
    body { margin: 0; font: 12px/1.5 ui-monospace, SFMono-Regular, Menlo, monospace }
    pre { margin: 0; padding: 8px 0; font: inherit; white-space: pre-wrap; word-break: break-all; counter-reset: line }
    span { display: block; padding-left: 5.5em; text-indent: -4.5em }
    span::before {
      counter-increment: line; content: counter(line); display: inline-block; width: 3.5em; margin-right: 1em;
      text-align: right; color: GrayText; user-select: none
    }`;
  const lines = document.createElement("pre");
  for (const line of source.split(/\r?\n/)) {
    const row = document.createElement("span");
    row.textContent = line + "\n";
    lines.append(row);
  }
  document.head.append(style);
  document.body.replaceChildren(lines);
  return true;
}
