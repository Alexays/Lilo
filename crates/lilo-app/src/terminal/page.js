// Draws the rows the host sends and sends it what the user does. Rows go by their line's number, which stays theirs
// while output scrolls, so only those in sight are elements and the engine does selection, copy and accessibility.
"use strict";
const [scroller, content, rows, bars, cursor, keys, look, cell, said] =
	["scroller", "content", "rows", "bars", "cursor", "keys", "look", "cell", "said"].map((id) => document.getElementById(id));
const EDGE = 8;
const OVER = 20;
const KEPT = 5000;
const dark = matchMedia("(prefers-color-scheme: dark)");

let epoch = -1;
let seen = -1;
// The oldest line kept, the lines above the screen, and the screen's.
let [first, history, height] = [0, 0, 0];
// The line rows are placed from: positions stay small however much is printed.
let origin = 0;
let [w, h, cols, lines] = [0, 0, 0, 0];
let modes = 0;
let option = "";
let follows = true;
let marks = [];
// The markup of the lines known, and the elements of those drawn.
const known = new Map();
const drawn = new Map();
// The place to select once its rows are drawn: a line and a character, then those it ends before.
let aim;
// Whether everything is selected, the rows out of sight included.
let all = false;

const post = (route, body) => fetch(`/${route}`, { method: "POST", body: JSON.stringify(body) });
const act = (action, more) => post("do", { action, ...more });
const end = () => first + history + height;

// Input goes out in order, what comes meanwhile with the next request.
let queue = [];
let sending = false;
async function send(...event) {
	queue.push(event);
	if (sending) return;
	sending = true;
	while (queue.length) {
		const events = queue;
		queue = [];
		await post("input", events).catch(() => {});
	}
	sending = false;
}

let turn = 0;
let order = Promise.resolve();
function ask() {
	const mine = ++turn;
	const size = { cols, rows: lines, width: Math.round(cols * w * devicePixelRatio), height: Math.round(lines * h * devicePixelRatio) };
	const reply = post("frame", { seen, dark: dark.matches, ...size });
	order = order
		.then(() => reply)
		.then(async (reply) => {
			if (reply.status !== 200) return;
			draw(await reply.json());
			requestAnimationFrame(() => mine === turn && ask());
		})
		.catch(() => {});
}

function measure() {
	cell.textContent = "0".repeat(100);
	const box = cell.getBoundingClientRect();
	const width = box.width / 100;
	const tall = Math.ceil(box.height);
	if (!width || !tall) return false;
	const next = [
		Math.max(2, Math.floor((scroller.clientWidth - 2 * EDGE) / width)),
		Math.max(1, Math.floor((scroller.clientHeight - 2 * EDGE) / tall)),
	];
	const same = width === w && tall === h && next[0] === cols && next[1] === lines;
	[w, h, cols, lines] = [width, tall, ...next];
	document.documentElement.style.setProperty("--w", `${w}px`);
	document.documentElement.style.setProperty("--h", `${h}px`);
	return !same;
}

function resized() {
	if (!measure()) return;
	place();
	ask();
}

// Every row takes its place again: the cell or the origin changed.
function place() {
	for (const [line, row] of drawn) row.style.top = `${(line - origin) * h}px`;
	bars.replaceChildren();
	fit();
}

function fit() {
	// Scrolled to its end, the screen's first row is at the top.
	content.style.height = `${history * h + scroller.clientHeight}px`;
	rows.style.transform = bars.style.transform = `translateY(${(origin - first) * h}px)`;
	if (follows) scroller.scrollTop = history * h;
	paint();
}

function draw(frame) {
	seen = frame.seq;
	const fresh = frame.epoch !== epoch;
	if (fresh) {
		for (const row of drawn.values()) row.remove();
		known.clear();
		drawn.clear();
		marks = [];
		bars.replaceChildren();
		epoch = frame.epoch;
		origin = frame.first;
	} else {
		// The screen's rows that scrolled past what this frame holds are not those known.
		for (let line = first + history; line < Math.min(frame.from, end()); line++) known.delete(line);
		if (frame.first > first) {
			for (const line of known.keys()) if (line < frame.first) known.delete(line);
			marks = marks.filter((mark) => mark[2] >= frame.first);
			if (!follows) scroller.scrollTop -= (frame.first - first) * h;
		}
	}
	({ first, history, rows: height } = frame);
	for (const [line, html, wrapped] of frame.lines) known.set(line, { html, wrapped });
	for (const line of known.keys()) if (line >= end()) known.delete(line);
	if (frame.marks) marks.push(...frame.marks);
	if (modes !== frame.modes) {
		modes = frame.modes;
		document.body.className = modes & 2 ? "mouse" : "";
		scroller[modes & 3 ? "addEventListener" : "removeEventListener"]("wheel", wheel, { passive: false });
	}
	if (frame.style !== undefined) {
		look.textContent = frame.style;
		option = frame.option;
		if (measure()) {
			place();
			requestAnimationFrame(ask);
		}
	}
	if (first - origin > 100000) {
		origin = first;
		place();
	} else fit();
	point(frame.cursor);
	listen(fresh, frame.marks);
	for (const asked of frame.asks ?? []) {
		if (asked.all) selectAll();
		if (asked.find) {
			aim = asked.find;
			jump(aim[0] - Math.floor(lines / 2));
			paint();
		}
	}
}

let blinks = 0;
let at = "";
let placed;
function point(cell) {
	placed = cell;
	const [x, y, visible, blinking, shape] = cell;
	const top = EDGE + (history + y) * h;
	cursor.hidden = !visible;
	const away = !document.hasFocus();
	const name = away || shape === 3 ? "hollow" : ["bar", "", "under"][shape];
	const now = `${x} ${history + first + y}`;
	// Typing starts the blinking again.
	const phase = now === at ? blinks : (blinks ^= 1);
	at = now;
	cursor.className = `${name}${blinking ? " blink" : ""}`;
	cursor.style.animationName = phase ? "blink" : "blink-again";
	for (const element of [cursor, keys]) {
		element.style.top = `${top}px`;
		element.style.left = `${EDGE + x * w}px`;
	}
}

// Screen readers are told each line once, when the cursor has left it: what a program draws again stays silent.
let told = 0;
let telling;
function listen(fresh, commands) {
	const here = first + history + placed[1];
	if (fresh) told = here;
	// A cleared screen starts again above what was told.
	else if (commands && here < told) told = commands.at(-1)[1];
	if (here > told && !(modes & 1)) telling ??= setTimeout(tell, 500);
}

function tell() {
	telling = undefined;
	const to = first + history + placed[1];
	let text = "";
	// Of a flood, the last screen.
	for (let line = Math.max(told, to - lines); line < to; line++) {
		text += drawn.get(line)?.textContent ?? "";
		if (!known.get(line)?.wrapped) text += "\n";
	}
	told = Math.max(told, to);
	if (!text.trim()) return;
	const news = document.createElement("div");
	news.textContent = text;
	said.replaceChildren(news);
}

let awaited = false;
function paint() {
	if (!h) return;
	const top = scroller.scrollTop - EDGE;
	let from = Math.max(first, first + Math.floor(top / h) - OVER);
	let to = Math.min(end(), first + Math.ceil((top + scroller.clientHeight) / h) + OVER);
	if (!all && selected()) {
		// What is selected stays whole.
		for (const line of drawn.keys()) {
			if (line < first) continue;
			from = Math.min(from, line);
			to = Math.max(to, Math.min(end(), line + 1));
		}
	}
	for (const [line, row] of drawn) {
		if (line >= from && line < to) continue;
		row.remove();
		drawn.delete(line);
	}
	let before;
	let missing;
	for (let line = from; line < to; line++) {
		let row = drawn.get(line);
		if (!row) {
			row = document.createElement("div");
			row.className = "row";
			row.style.top = `${(line - origin) * h}px`;
			drawn.set(line, row);
			if (before) before.after(row);
			else rows.prepend(row);
		}
		before = row;
		const text = known.get(line);
		if (!text) missing = [missing?.[0] ?? line, line + 1];
		else if (row.text !== text) {
			row.text = text;
			row.innerHTML = text.html;
		}
	}
	draft(from, to);
	if (missing) want(...missing);
	else if (aim) show();
}

function draft(from, to) {
	const near = marks.filter((mark) => mark[2] >= from && mark[0] < to);
	const name = near.map((mark) => mark[0]).join();
	if (bars.name === name && bars.childElementCount === near.length) return;
	bars.name = name;
	bars.replaceChildren(
		...near.map(([prompt, output, last, exit]) => {
			const bar = document.createElement("div");
			bar.className = exit ? "bar failed" : "bar";
			bar.style.top = `${(prompt - origin) * h}px`;
			bar.style.height = `${(last - prompt + 1) * h}px`;
			bar.onclick = () => last >= output && select(output, 0, last, Infinity);
			return bar;
		}),
	);
}

// The rows of the history that come in sight.
async function want(from, to) {
	if (awaited) return;
	awaited = true;
	const reply = await post("rows", { from, to }).then((reply) => reply.json()).catch(() => undefined);
	awaited = false;
	if (reply?.epoch !== epoch) return;
	let came = false;
	for (const [line, html, wrapped] of reply.lines) {
		if (line >= first + history) break;
		known.set(line, { html, wrapped });
		came = true;
	}
	if (known.size > KEPT) {
		for (const line of known.keys()) if (line < first + history && !drawn.has(line)) known.delete(line);
	}
	if (came) paint();
}

let scrolls = false;
scroller.addEventListener("scroll", () => {
	follows = scroller.scrollTop >= history * h - h / 2;
	if (scrolls) return;
	scrolls = true;
	requestAnimationFrame(() => {
		scrolls = false;
		paint();
	});
});

function jump(line) {
	scroller.scrollTop = (line - first) * h;
	follows = scroller.scrollTop >= history * h - h / 2;
}

function selected() {
	const selection = getSelection();
	return selection.rangeCount && !selection.isCollapsed && rows.contains(selection.anchorNode);
}

// The place of the character `column` of a line.
function spot(line, column) {
	const row = drawn.get(line);
	const walk = document.createTreeWalker(row, NodeFilter.SHOW_TEXT);
	let left = column;
	for (let node = walk.nextNode(); node; node = walk.nextNode()) {
		const chars = [...node.data];
		if (left <= chars.length) return [node, chars.slice(0, left).join("").length];
		left -= chars.length;
	}
	return [row, row.childNodes.length];
}

function select(from, start, to, stop) {
	aim = [from, start, to, stop];
	paint();
}

// Selects what is aimed at once its rows are drawn.
function show() {
	const [line, start, to, stop] = aim;
	aim = undefined;
	const from = Math.max(line, Math.min(...drawn.keys()));
	const last = Math.min(to, Math.max(...drawn.keys()));
	if (!drawn.has(from) || !drawn.has(last)) return;
	getSelection().setBaseAndExtent(...spot(from, start), ...spot(last, stop));
}

function selectAll() {
	select(first, 0, end() - 1, Infinity);
	all = true;
}

function selection() {
	if (!selected()) return "";
	const range = getSelection().getRangeAt(0);
	let out = "";
	for (const [line, row] of [...drawn].sort((a, b) => a[0] - b[0])) {
		if (!range.intersectsNode(row)) continue;
		const part = document.createRange();
		part.selectNodeContents(row);
		if (row.contains(range.startContainer)) part.setStart(range.startContainer, range.startOffset);
		const ends = row.contains(range.endContainer);
		if (ends) part.setEnd(range.endContainer, range.endOffset);
		const wrapped = known.get(line)?.wrapped;
		const text = part.toString();
		out += wrapped ? text : text.trimEnd();
		if (!ends && !wrapped) out += "\n";
	}
	return out;
}

document.addEventListener("copy", (event) => {
	event.preventDefault();
	// Rows out of sight are the host's to copy.
	if (all) return act("copyAll");
	const text = selection();
	if (text) event.clipboardData.setData("text/plain", text);
});
document.addEventListener("cut", (event) => event.preventDefault());
document.addEventListener("paste", (event) => {
	event.preventDefault();
	const text = event.clipboardData.getData("text/plain");
	if (text) typed(["p", text]);
});

document.addEventListener("dragover", (event) => event.preventDefault());
document.addEventListener("drop", (event) => {
	event.preventDefault();
	const data = event.dataTransfer;
	// The host hears of files, with the paths a page never gets.
	const text = data.files.length ? "" : data.getData("text/plain") || data.getData("URL");
	if (text) typed(["p", text]);
	else settle();
});

// The keys come back to where they are typed.
function settle() {
	all = false;
	aim = undefined;
	if (selected()) getSelection().removeAllRanges();
	keys.focus({ preventScroll: true });
}

function typed(event) {
	settle();
	if (!follows) {
		follows = true;
		fit();
	}
	send(...event);
}

// What each key types alone, learned as it is pressed: no event tells it with Option down.
const layout = new Map();
let side = 1;
const mods = (event) => event.shiftKey | (event.ctrlKey << 1) | (event.altKey << 2) | (event.metaKey << 3);

function key(event, up) {
	const typedText = [...event.key].length === 1 ? event.key : "";
	if (typedText && !mods(event)) layout.set(event.code, typedText);
	const plain = layout.get(event.code) ?? (event.altKey ? (event.code.match(/^(?:Key|Digit)(.)$/)?.[1] ?? "") : typedText).toLowerCase();
	return ["k", event.code, typedText, plain, mods(event), event.altKey ? side : 0, event.repeat, up];
}

function command(event) {
	if (event.shiftKey || event.altKey || event.ctrlKey) return;
	if (event.key === "a") selectAll();
	else if (event.key === "ArrowUp" || event.key === "ArrowDown") {
		const here = first + Math.round(scroller.scrollTop / h);
		const prompts = marks.map((mark) => mark[0]);
		const next = event.key === "ArrowUp" ? prompts.findLast((line) => line < here) : prompts.find((line) => line > here);
		jump(next ?? (event.key === "ArrowUp" ? first : first + history));
	} else if (event.key === "Home") jump(first);
	else if (event.key === "End") jump(first + history);
	else return;
	event.preventDefault();
}

addEventListener("keydown", (event) => {
	if (event.key === "Alt") side = event.location || 1;
	if (event.key === "Meta") document.body.classList.add("links");
	if (["Alt", "AltGraph", "CapsLock", "Control", "Fn", "Meta", "Shift"].includes(event.key)) return;
	if (event.isComposing || event.key === "Process") return;
	if (event.metaKey) return command(event);
	const escapes = event.altKey && (option === "both" || option === (side === 2 ? "right" : "left"));
	if (event.key === "Dead" && !escapes) return keys.focus({ preventScroll: true });
	if (event.shiftKey && !(modes & 1) && (event.key === "PageUp" || event.key === "PageDown")) {
		event.preventDefault();
		return jump(first + Math.round(scroller.scrollTop / h) + (event.key === "PageUp" ? -lines : lines));
	}
	event.preventDefault();
	typed(key(event, false));
});
addEventListener("keyup", (event) => {
	if (event.key === "Meta") document.body.classList.remove("links");
	if (modes & 4 && !event.metaKey && !event.isComposing) send(...key(event, true));
});

// The field holds a space, for Select All in the menu bar to have something to select.
function empty() {
	keys.value = " ";
	keys.setSelectionRange(1, 1);
}
keys.addEventListener("select", () => {
	if (keys.selectionStart === keys.selectionEnd || keys.classList.contains("composing")) return;
	keys.setSelectionRange(1, 1);
	selectAll();
});

// What an input method, dictation or the emoji panel types.
function take() {
	const text = keys.value.replace(/^ /, "");
	empty();
	if (text) typed(["t", text]);
}
keys.addEventListener("compositionstart", () => keys.classList.add("composing"));
keys.addEventListener("compositionend", () => {
	keys.classList.remove("composing");
	take();
});
keys.addEventListener("input", (event) => event.isComposing || take());

const clamp = (value, last) => Math.max(0, Math.min(last, Math.floor(value)));
function spotted(event) {
	const y = event.clientY - EDGE + scroller.scrollTop - history * h;
	return [clamp((event.clientX - EDGE) / w, cols - 1), clamp(y / h, lines - 1)];
}
const heard = (event) => modes & 2 && !event.shiftKey && !event.metaKey;
const BUTTONS = [1, 3, 2];
let held = 0;
let cellAt = "";

scroller.addEventListener("pointerdown", (event) => {
	if (event.button === 0) all = false;
	if (!heard(event)) return;
	event.preventDefault();
	keys.focus({ preventScroll: true });
	held = BUTTONS[event.button] ?? 0;
	scroller.setPointerCapture(event.pointerId);
	send("m", 0, held, mods(event), ...spotted(event));
});
scroller.addEventListener("pointermove", (event) => {
	if (!heard(event) && !held) return;
	const place = spotted(event);
	if (cellAt === place.join()) return;
	cellAt = place.join();
	send("m", 2, held, mods(event), ...place);
});
scroller.addEventListener("pointerup", (event) => {
	if (held) send("m", 1, held, mods(event), ...spotted(event));
	else if (!selected()) keys.focus({ preventScroll: true });
	held = 0;
});
// A press that the program hears selects nothing.
scroller.addEventListener("mousedown", (event) => heard(event) && event.preventDefault());

let turned = 0;
function wheel(event) {
	const mouse = heard(event);
	if (!mouse && !(modes & 1)) return;
	event.preventDefault();
	turned += event.deltaMode ? event.deltaY * h : event.deltaY;
	const steps = Math.trunc(turned / h);
	turned -= steps * h;
	for (let step = 0; step < Math.min(Math.abs(steps), lines); step++) {
		if (mouse) send("m", 0, steps < 0 ? 4 : 5, mods(event), ...spotted(event));
		else send("k", steps < 0 ? "ArrowUp" : "ArrowDown", "", "", 0, 0, false, false);
	}
}

const URL_TEXT = /\b(?:https?:\/\/|mailto:)[^\s<>"'`]+[^\s<>"'`.,;:!?)\]}]/g;
function link(event) {
	const row = event.target.closest?.(".row");
	const own = event.target.closest?.("a[data-u]");
	if (own) return own.dataset.u;
	if (!row) return;
	const line = Number([...drawn].find(([, element]) => element === row)?.[0]);
	// A long address goes on in the next rows.
	let from = line;
	while (known.get(from - 1)?.wrapped) from--;
	let [text, column] = ["", 0];
	for (let at = from; drawn.has(at); at++) {
		if (at === line) column = text.length + Math.floor((event.clientX - EDGE) / w);
		text += drawn.get(at).textContent;
		if (!known.get(at)?.wrapped) break;
	}
	return [...text.matchAll(URL_TEXT)].find((found) => found.index <= column && column < found.index + found[0].length)?.[0];
}
scroller.addEventListener("click", (event) => {
	const url = event.metaKey && link(event);
	if (url) act("open", { url });
});
addEventListener("contextmenu", (event) => {
	event.preventDefault();
	if (heard(event)) return;
	act("menu", { x: event.screenX, y: event.screenY, text: all ? "" : selection(), all });
});

function focused() {
	const now = document.hasFocus();
	send("f", now);
	if (now && !selected()) keys.focus({ preventScroll: true });
	if (placed) point(placed);
}
addEventListener("focus", focused);
addEventListener("blur", focused);

new ResizeObserver(resized).observe(scroller);
dark.addEventListener("change", ask);
empty();
measure();
ask();
keys.focus({ preventScroll: true });
