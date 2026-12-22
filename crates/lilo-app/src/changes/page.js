// Reads git's patch and shows it file by file. A file's lines are elements once it comes near the window.
"use strict";
const $ = (id) => document.getElementById(id);
const words = JSON.parse($("words").textContent);
const plural = new Intl.PluralRules(words.language);
const FOLDED = 1500;
const LONGEST = 2000;
const IMAGE = /\.(png|jpe?g|gif|webp|avif|svg|ico)$/i;
const GENERATED = /\.pbxproj$|\.gen\.|(^|\/)Generated\//;
const LOCKED = /(\.lock|-lock\.json|-lock\.yaml|(^|\/)Package\.resolved)$/;

function say(key, ...values) {
	const known = words[key] ?? key;
	const text = typeof known === "string" ? known : (known[plural.select(Number(values[0]))] ?? known.other);
	return text.replace(/%[@d]/g, () => values.shift());
}
function make(tag, name, ...children) {
	const element = document.createElement(tag);
	if (name) element.className = name;
	element.append(...children);
	return element;
}
const post = (route, body) => fetch(`/${route}`, { method: "POST", body: JSON.stringify(body) });
const escape = (text) => text.replace(/[&<]/g, (c) => (c === "&" ? "&amp;" : "&lt;"));

const first = document.getElementById("mode").dataset.first;
let against = first;
let split = localStorage.split === "true";
let root;
let shown = "";
let files = [];
// The files folded or unfolded by hand.
const turned = new Set();

// A path as git prints it: quoted, with octal bytes, when it has unusual characters.
function plain(path) {
	if (!path.startsWith('"')) return path.replace(/\t$/, "");
	const names = { n: 10, t: 9, r: 13, '"': 34, "\\": 92, a: 7, b: 8, f: 12, v: 11 };
	const bytes = [];
	for (const [, code, name, text] of path.slice(1, -1).matchAll(/\\([0-7]{3})|\\(.)|([^\\]+)/g)) {
		if (code) bytes.push(parseInt(code, 8));
		else if (name) bytes.push(names[name]);
		else bytes.push(...new TextEncoder().encode(text));
	}
	return new TextDecoder().decode(new Uint8Array(bytes));
}

// Lines are [sign, old number, new number, text]; a hunk's sign is "@".
function read(patch) {
	const found = [];
	let file;
	let [old, now, left, right] = [0, 0, 0, 0];
	for (const line of patch.split("\n")) {
		if (left > 0 || right > 0) {
			const sign = line[0] ?? " ";
			if (sign === "\\") continue;
			const text = line.slice(1);
			if (sign === "-") {
				file.lines.push(["-", old++, 0, text]);
				file.minus++;
				left--;
			} else if (sign === "+") {
				file.lines.push(["+", 0, now++, text]);
				file.plus++;
				right--;
			} else {
				file.lines.push([" ", old++, now++, text]);
				left--;
				right--;
			}
			continue;
		}
		const hunk = line.match(/^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@(.*)/);
		if (hunk) {
			[old, left, now, right] = [+hunk[1], +(hunk[2] ?? 1), +hunk[3], +(hunk[4] ?? 1)];
			file.lines.push(["@", 0, 0, line]);
		} else if (line.startsWith("diff --git ")) {
			file = { path: "", from: "", status: "M", plus: 0, minus: 0, binary: false, lines: [] };
			// The names follow, but for a binary file that only changed its bytes: both are then the same.
			const names = line.slice(11);
			const half = names.slice(names.length / 2 + 0.5);
			file.path = plain(half).replace(/^b\//, "");
			found.push(file);
		} else if (!file) continue;
		else if (line.startsWith("new file")) file.status = "A";
		else if (line.startsWith("deleted file")) file.status = "D";
		else if (line.startsWith("rename from ")) {
			file.status = "R";
			file.from = plain(line.slice(12));
		} else if (line.startsWith("rename to ")) file.path = plain(line.slice(10));
		else if (line.startsWith("Binary files ")) file.binary = true;
		else if (line.startsWith("--- ") && line !== "--- /dev/null") file.path = plain(line.slice(4)).replace(/^a\//, "");
		else if (line.startsWith("+++ ") && line !== "+++ /dev/null") file.path = plain(line.slice(4)).replace(/^b\//, "");
	}
	return found;
}

function added([path, text]) {
	const lines = text?.replace(/\n$/, "").split("\n") ?? [];
	const rows = lines.map((line, at) => ["+", 0, at + 1, line]);
	return { path, from: "", status: "A", plus: rows.length, minus: 0, binary: text === null, lines: rows };
}

// What differs between two lines, by words: the part between their common start and end.
function marked(one, other) {
	if (one.length > LONGEST || other.length > LONGEST) return [escape(one.slice(0, LONGEST)), escape(other.slice(0, LONGEST))];
	const [a, b] = [one, other].map((text) => text.match(/\w+|\s+|[^\w\s]/g) ?? []);
	let start = 0;
	while (start < a.length && start < b.length && a[start] === b[start]) start++;
	let end = 0;
	while (end < a.length - start && end < b.length - start && a.at(-1 - end) === b.at(-1 - end)) end++;
	const alike = [...a.slice(0, start), ...a.slice(a.length - end)].join("").trim().length;
	// Lines with little in common were replaced: marking all of both says nothing.
	if (alike * 3 < Math.min(one.trim().length, other.trim().length)) return [escape(one), escape(other)];
	return [a, b].map((parts) => {
		const middle = escape(parts.slice(start, parts.length - end).join(""));
		return escape(parts.slice(0, start).join("")) + (middle && `<mark>${middle}</mark>`) + escape(parts.slice(parts.length - end).join(""));
	});
}

const number = (n) => `<td class="number" data-n="${n || ""}"></td>`;
const text = (kind, html) => `<td class="text ${kind}">${html || "\n"}</td>`;
// Only its color tells a changed line apart: the words are for VoiceOver.
const changed = (kind, key, html, at, line) =>
	`<td class="text ${kind}" aria-label="${escape(say(key, at, line.slice(0, LONGEST))).replaceAll('"', "&quot;")}">${html || "\n"}</td>`;
const out = (html, [, old, , line]) => changed("del", "Removed line %d: %@", html, old, line);
const into = (html, [, , now, line]) => changed("add", "Added line %d: %@", html, now, line);

function table(lines) {
	const rows = [];
	for (let at = 0; at < lines.length; at++) {
		const [sign, old, now, line] = lines[at];
		if (sign === "@") rows.push(`<tr class="hunk"><td></td>${split ? "" : "<td></td>"}<td class="text" colspan="${split ? 3 : 1}">${escape(line)}</td></tr>`);
		else if (sign === " ") {
			const html = escape(line.slice(0, LONGEST));
			rows.push(split ? `<tr>${number(old)}${text("", html)}${number(now)}${text("", html)}</tr>` : `<tr>${number(old)}${number(now)}${text("", html)}</tr>`);
		} else {
			// The lines a change takes out, then those it puts in their place.
			const [gone, come] = [[], []];
			for (; lines[at]?.[0] === "-"; at++) gone.push(lines[at]);
			for (; lines[at]?.[0] === "+"; at++) come.push(lines[at]);
			at--;
			const pairs = Array.from({ length: Math.max(gone.length, come.length) }, (_, i) => {
				if (gone[i] && come[i]) return marked(gone[i][3], come[i][3]);
				return [gone[i], come[i]].map((line) => (line ? escape(line[3].slice(0, LONGEST)) : undefined));
			});
			if (split) {
				pairs.forEach(([a, b], i) => {
					const before = a === undefined ? '<td class="none"></td><td class="none"></td>' : number(gone[i][1]) + out(a, gone[i]);
					const after = b === undefined ? '<td class="none"></td><td class="none"></td>' : number(come[i][2]) + into(b, come[i]);
					rows.push(`<tr>${before}${after}</tr>`);
				});
			} else {
				gone.forEach((line, i) => rows.push(`<tr class="del">${number(line[1])}${number(0)}${out(pairs[i][0], line)}</tr>`));
				come.forEach((line, i) => rows.push(`<tr class="add">${number(0)}${number(line[2])}${into(pairs[i][1], line)}</tr>`));
			}
		}
	}
	const columns = split ? '<colgroup><col style="width:5ch"><col><col style="width:5ch"><col></colgroup>' : "";
	return `<table role="presentation">${columns}<tbody>${rows.join("")}</tbody></table>`;
}

function image(file, old) {
	const picture = make("img");
	picture.alt = file.path;
	picture.src = `/image?path=${encodeURIComponent(old ? file.from || file.path : file.path)}&at=${Date.now()}${old ? "&old=1" : ""}`;
	const figure = make("figure", "", say(old ? "Before" : "After"), picture);
	picture.onerror = () => picture.replaceWith(make("p", "", say("Cannot be shown")));
	return figure;
}

const folds = (file) => (file.binary ? !IMAGE.test(file.path) : file.status === "D" || file.lines.length > FOLDED || GENERATED.test(file.path) || LOCKED.test(file.path)) !== turned.has(file.path);

function fill(section) {
	const { file } = section;
	const picture = IMAGE.test(file.path) && file.binary;
	const body = section.lastElementChild;
	section.filled = true;
	if (picture) {
		body.className = "images";
		body.replaceChildren(...(file.status === "A" ? [] : [image(file, true)]), ...(file.status === "D" ? [] : [image(file, false)]));
	} else {
		body.className = split ? "lines split" : "lines";
		body.innerHTML = table(file.lines);
	}
	body.style.minHeight = "";
}
const near = new IntersectionObserver(
	(entries) => {
		for (const { isIntersecting, target } of entries) if (isIntersecting && !target.filled && !folds(target.file)) fill(target);
	},
	{ root: $("diff"), rootMargin: "1500px 0px" },
);
const NAMES = { A: "New File", D: "Deleted", R: "Renamed", M: "Modified" };
const stat = ({ plus, minus }) => {
	const out = make("span", "stat", make("span", "plus", `+${plus}`), " ", make("span", "minus", `-${minus}`));
	out.role = "img";
	out.ariaLabel = say("%d added, %d removed", plus, minus);
	return out;
};

// The keyboard stays on the control that takes the place of the one it was on, or on the box's first.
function redraw(box, ...children) {
	const at = [...box.querySelectorAll("button")].indexOf(document.activeElement);
	box.replaceChildren(...children);
	const now = box.querySelectorAll("button");
	if (at >= 0) (now[at] ?? now[0]).focus({ preventScroll: true });
}

function draw(section) {
	const { file } = section;
	const folded = folds(file);
	const name = make("span", "", file.path);
	if (file.from) name.append(" ", make("span", "from", say("renamed from %@", file.from)));
	const button = make("button", "", name, make("span", "from", say(NAMES[file.status])), stat(file));
	button.ariaExpanded = String(!folded);
	button.onclick = () => {
		if (file.binary && !IMAGE.test(file.path)) return;
		if (!turned.delete(file.path)) turned.add(file.path);
		draw(section);
	};
	let body = make("div", "lines");
	section.filled = false;
	if (folded) {
		body = make("button", "fold");
		body.textContent = file.binary ? say("Binary file, not shown") : say(GENERATED.test(file.path) ? "Generated file, %d lines folded. Click to show." : "%d lines folded. Click to show.", file.lines.length);
		body.onclick = button.onclick;
	} else body.style.minHeight = `calc(${file.lines.length} * var(--h))`;
	const header = make("header", "", button);
	header.role = "heading";
	header.ariaLevel = "2";
	redraw(section, header, body);
	near.unobserve(section);
	near.observe(section);
}

function empty(title, detail, action) {
	document.body.className = "bare";
	const box = make("div", "empty", make("strong", "", title), detail);
	if (action) box.append(action);
	$("diff").replaceChildren(box);
	$("files").replaceChildren();
}

function show() {
	document.body.className = "";
	const sections = files.map((file) => {
		const section = make("section");
		section.file = file;
		draw(section);
		return section;
	});
	$("diff").replaceChildren(...sections);
	const rows = [];
	let folder;
	files.forEach((file, at) => {
		const cut = file.path.lastIndexOf("/") + 1;
		if (folder !== file.path.slice(0, cut)) {
			folder = file.path.slice(0, cut);
			if (folder) rows.push(make("h2", "", `\u200e${folder.slice(0, -1)}`));
		}
		const button = make("button", file.status, make("span", "", file.path.slice(cut)), stat(file));
		button.title = file.path;
		button.onclick = (event) => {
			go(at);
			// The keyboard follows into the file.
			if (event.detail === 0) $("diff").children[at].querySelector("button").focus({ preventScroll: true });
		};
		rows.push(button);
	});
	$("files").replaceChildren(...rows);
	follow();
}

const buttons = () => $("files").querySelectorAll("button");
const go = (at) => $("diff").children[Math.max(0, Math.min(files.length - 1, at))]?.scrollIntoView();
function current() {
	const top = $("diff").getBoundingClientRect().top;
	return [...$("diff").children].findLastIndex((section) => section.getBoundingClientRect().top <= top + 1);
}
let last = -1;
function follow() {
	const at = Math.max(0, current());
	const all = buttons();
	if (all[at]?.ariaCurrent === "true") return;
	if (all[last]) all[last].ariaCurrent = null;
	last = at;
	if (!all[at]) return;
	all[at].ariaCurrent = "true";
	all[at].scrollIntoView({ block: "nearest" });
}

function pick(box, label, names, chosen, choose) {
	box.ariaLabel = label;
	redraw(
		box,
		...names.map((name, at) => {
			const button = make("button", "", say(name));
			button.role = "radio";
			button.ariaChecked = String(at === chosen);
			button.tabIndex = at === chosen ? 0 : -1;
			button.onclick = () => choose(at);
			return button;
		}),
	);
}
function compare(mode) {
	against = mode;
	load();
}
function heads() {
	const modes = [...new Set([first, "Uncommitted", "Branch"])];
	pick($("mode"), say("Comparison"), modes, modes.indexOf(against), (at) => compare(modes[at]));
	pick($("layout"), say("Diff Layout"), ["Unified", "Split"], +split, (at) => {
		split = at === 1;
		localStorage.split = split;
		heads();
		for (const section of $("diff").children) if (section.file) draw(section);
	});
}

let turn = 0;
async function load(tree) {
	const mine = ++turn;
	const reply = await post("diff", { against, root: tree }).then((reply) => reply.text());
	// Nothing moved since: what is folded, selected or scrolled to stays.
	if (mine !== turn || reply === shown) return;
	shown = reply;
	const diff = JSON.parse(reply);
	const [where, at] = [diff.root, root === diff.root ? $("diff").scrollTop : 0];
	root = where;
	$("look").textContent = diff.style;
	$("name").textContent = diff.name;
	$("trees").hidden = diff.worktrees.length < 2;
	$("trees").ariaLabel = $("trees").title = say("Switch Worktree");
	$("trees").replaceChildren(...diff.worktrees.map((path) => new Option(path.split("/").pop(), path, false, path === root)));
	files = diff.patch === undefined ? [] : [...read(diff.patch), ...diff.untracked.map(added)];
	files.sort((a, b) => {
		const [x, y] = [a, b].map((file) => file.path.slice(0, file.path.lastIndexOf("/") + 1));
		return x === y ? (a.path < b.path ? -1 : 1) : x < y ? -1 : 1;
	});
	$("about").textContent = diff.base ? `${diff.branch} ${say("against %@ from %@, uncommitted included", diff.base, diff.target.slice(0, 7))}` : diff.branch;
	const all = files.reduce((sum, file) => ({ plus: sum.plus + file.plus, minus: sum.minus + file.minus }), { plus: 0, minus: 0 });
	$("counts").replaceChildren(...(files.length ? [say("%@ files", files.length), " ", stat(all)] : []));
	heads();
	const branch = against === "Branch";
	const other = make("button", "", say(branch ? "Show Uncommitted Changes" : "Compare with Branch Base"));
	other.onclick = () => compare(branch ? "Uncommitted" : "Branch");
	if (diff.patch === undefined) {
		if (branch) empty(say("No main or master branch to compare with."), "", other);
		else empty(say("Lilo could not read this repository."), say("Check that git is installed and the folder is a repository."));
	} else if (diff.large) empty(say("Changes too large to show"), "");
	else if (files.length) show();
	else if (against === "Conversation") empty(say("No changes in this conversation"), say("The project is as it was at the conversation's first prompt."));
	else if (branch) empty(say("No changes on this branch"), say("Nothing differs from %@.", diff.base), other);
	else empty(say("No uncommitted changes"), say("The working tree matches the last commit."), other);
	$("diff").scrollTop = at;
	$("files").ariaLabel = say("%@ files", files.length);
	$("said").textContent = document.querySelector(".empty strong")?.textContent ?? `${say("%@ files", files.length)}, ${say("%d added, %d removed", all.plus, all.minus)}`;
	// The control the keyboard was on may be gone.
	if (document.activeElement === document.body) $("diff").focus();
}

for (const box of [$("mode"), $("layout")]) {
	box.onkeydown = (event) => {
		const step = { ArrowRight: 1, ArrowDown: 1, ArrowLeft: -1, ArrowUp: -1 }[event.key];
		if (!step) return;
		event.preventDefault();
		const all = [...box.children];
		const next = all.at((all.indexOf(event.target) + step) % all.length);
		next.focus();
		next.click();
	};
}
$("trees").onchange = () => load($("trees").value);
$("split").textContent = say("Open in Split");
$("close").textContent = say("Close");
$("split").onclick = () => {
	$("peek").hidden = true;
	post("do", { action: "split" });
};
$("close").onclick = () => post("do", { action: "close" });
let scrolls = false;
$("diff").addEventListener("scroll", () => {
	if (scrolls) return;
	scrolls = true;
	requestAnimationFrame(() => {
		scrolls = false;
		follow();
	});
});
addEventListener("keydown", (event) => {
	if (event.metaKey || event.ctrlKey || event.altKey || event.target.tagName === "SELECT") return;
	if (event.key === "j") go(current() + 1);
	else if (event.key === "k") go(current() - 1);
	else if (event.key === "Escape" && !$("peek").hidden) post("do", { action: "close" });
	else return;
	event.preventDefault();
});
// A diff grows old out of sight, where git runs for nobody.
addEventListener("focus", () => load());
document.addEventListener("visibilitychange", () => document.hidden || load());
document.title = $("diff").ariaLabel = say("Changes");
document.documentElement.lang = words.language;
$("diff").focus();
load();
