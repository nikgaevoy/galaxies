"use strict";

// ---------------------------------------------------------------- WASM

let wasm = null;

async function initWasm() {
	const bin = Uint8Array.from(atob(WASM_BASE64), (c) => c.charCodeAt(0));
	const { instance } = await WebAssembly.instantiate(bin, {});
	wasm = instance.exports;
}

/** Sends a JSON request to the Rust core. */
function api(req) {
	try {
		const data = new TextEncoder().encode(JSON.stringify(req));
		const ptr = wasm.alloc(data.length);
		new Uint8Array(wasm.memory.buffer, ptr, data.length).set(data);
		const out = wasm.call(ptr, data.length);
		wasm.dealloc(ptr, data.length);
		const len = new DataView(wasm.memory.buffer).getUint32(out, true);
		return JSON.parse(new TextDecoder().decode(new Uint8Array(wasm.memory.buffer, out + 4, len)));
	} catch (e) {
		// A trap leaves the module in an unknown state: start a fresh one.
		initWasm().then(() => S.p && api({ cmd: "load", input: S.p.code }));
		return { error: String(e) };
	}
}

// ---------------------------------------------------------------- state

const STORE = "galaxies.v1";
/** A painted cell's value for a question mark (not a galaxy). */
const Q = -2;
const CS = 40;
const PAD = 8;

const S = {
	p: null, // loaded puzzle (response of "load")
	marks: null, // per edge: 0 none, 1 wall, 2 cross
	base: [], // imported marks, not in the history
	history: [], // moves: arrays of {e, from, to}
	pos: 0, // moves applied
	paint: null, // per cell: galaxy painted, or -1
	lang: "ru",
	tool: "wall", // what a tap or a left click does: "wall", "cross" or "brush"
	brush: null, // galaxy being painted with
	symCell: null, // cell whose mirrors the symmetry tool shows
	sym: true, // also paint the mirror cell
	overlay: null,
	panel: null, // function rendering the panel in the current language
	drag: null,
};

const $ = (id) => document.getElementById(id);
const svg = $("board");

function t(key, params) {
	let s = (TEXTS[S.lang] && TEXTS[S.lang][key]) || TEXTS.ru[key] || key;
	for (const [k, v] of Object.entries(params || {})) s = s.replaceAll("{" + k + "}", v);
	return s;
}

function esc(s) {
	return String(s).replace(/[&<>"]/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" })[c]);
}

function save() {
	if (!S.p) return;
	try {
		localStorage.setItem(
			STORE,
			JSON.stringify({
				code: S.p.code,
				base: S.base,
				history: S.history,
				pos: S.pos,
				lang: S.lang,
				tool: S.tool,
				sym: S.sym,
			}),
		);
	} catch (e) {
		/* private mode or full storage: nothing to do */
	}
}

function currentMarks() {
	const out = [];
	S.marks.forEach((k, e) => k && out.push([e, k]));
	return out;
}

function currentPaints() {
	const out = [];
	S.paint.forEach((k, c) => k >= 0 && out.push([c, k]));
	return out;
}

/** Cells marked with a question mark. */
function currentQuestions() {
	const out = [];
	S.paint.forEach((k, c) => k === Q && out.push(c));
	return out;
}

/** A request with the player's marks, painted cells and question marks. */
function withMarks(req) {
	return { ...req, marks: currentMarks(), paints: currentPaints(), questions: currentQuestions() };
}

// ---------------------------------------------------------------- puzzle

function setPuzzle(r) {
	S.p = r;
	S.marks = new Uint8Array(r.edges.length);
	S.paint = new Int32Array(r.width * r.height).fill(-1);
	// Nothing chosen carries over to another puzzle: the brush's color, the
	// axes' cell, a tap or drag under way, the cell or edge under the mouse.
	S.brush = null;
	S.symCell = null;
	S.tap = null;
	S.drag = null;
	S.hoverKey = "";
	computeLocked();
	computeColors();
	// Marks on edges inside a center (always without a wall) are dropped.
	S.base = (r.marks || []).filter(([e]) => !S.locked[e]);
	for (const [e, k] of S.base) S.marks[e] = k;
	S.history = [];
	S.pos = 0;
	S.overlay = null;
	buildBoard();
	render();
	updateInfo();
	save();
	setPanel(r.unique ? null : () => `<p>${esc(t("not_unique"))}</p>`);
}

function loadInput(input) {
	const r = api({ cmd: "load", input });
	if (r.error) return r.error;
	setPuzzle(r);
	return null;
}

function updateInfo() {
	if (!S.p) return;
	// With the trials the puzzle needs, if any.
	const level = gradeName() + (S.p.trials ? ` (${S.p.trials})` : "");
	$("info").textContent = t("info", { w: S.p.width, h: S.p.height, level }) + (isSolved() ? " · ✓" : "");
}

function gradeName(grade) {
	return t("grade_" + (grade || S.p.grade || "medium"));
}

function edgeIndex(a, b) {
	const w = S.p.width;
	if (a > b) [a, b] = [b, a];
	if (b === a + w) return a;
	if (b === a + 1 && b % w !== 0) return (S.p.height - 1) * w + Math.floor(a / w) * (w - 1) + (a % w);
	return -1;
}

/** A wall that follows from painting: its cells have different colors. */
function paintWall(e) {
	const [a, b] = S.p.edges[e];
	return S.paint[a] >= 0 && S.paint[b] >= 0 && S.paint[a] !== S.paint[b];
}

/** A wall the player has: marked by hand or following from painting. */
function hasWall(e) {
	return S.marks[e] === 1 || paintWall(e);
}

function isSolved() {
	return S.p.walls.every((wall, e) => wall === hasWall(e));
}

function isWrong(e) {
	return (S.marks[e] === 1 && !S.p.walls[e]) || (S.marks[e] === 2 && S.p.walls[e]);
}

function isWrongCell(c) {
	return S.paint[c] >= 0 && S.paint[c] !== S.p.owner[c];
}

// ---------------------------------------------------------------- moves

/** Changes are {e, from, to} for edges and {c, from, to} for painted cells. */
function valueOf(ch) {
	return "e" in ch ? S.marks[ch.e] : S.paint[ch.c];
}

function setValue(ch, v) {
	if ("e" in ch) S.marks[ch.e] = v;
	else S.paint[ch.c] = v;
}

function applyChanges(changes, extendLast) {
	const real = changes.filter((ch) => valueOf(ch) !== ch.to).map((ch) => ({ ...ch, from: valueOf(ch) }));
	if (!real.length) return;
	if (extendLast && S.pos > 0 && S.pos === S.history.length) {
		S.history[S.pos - 1].push(...real);
	} else {
		S.history.length = S.pos;
		S.history.push(real);
		S.pos++;
	}
	for (const ch of real) setValue(ch, ch.to);
	afterChange();
}

/** Applies changes of the current drag: the first ones that change
 * something start a move, the rest join it. */
function applyDrag(changes) {
	const d = S.drag;
	const extend = d.group !== null && d.group === S.pos && S.pos === S.history.length;
	const before = S.pos;
	applyChanges(changes, extend);
	if (!extend && S.pos !== before) d.group = S.pos;
}

function undo() {
	if (S.pos === 0) return;
	S.pos--;
	for (const ch of [...S.history[S.pos]].reverse()) setValue(ch, ch.from);
	afterChange();
}

function redo() {
	if (S.pos >= S.history.length) return;
	for (const ch of S.history[S.pos]) setValue(ch, ch.to);
	S.pos++;
	afterChange();
}

function afterChange() {
	S.overlay = null;
	save();
	render();
	updateInfo();
	if (isSolved()) setPanel(() => `<p><b>${esc(t("solved"))}</b></p>`);
	else setPanel(null);
}

// ---------------------------------------------------------------- board

function cellRC(c) {
	return [Math.floor(c / S.p.width), c % S.p.width];
}

function edgeLine(e) {
	const [a, b] = S.p.edges[e];
	const [ra, ca] = cellRC(a);
	const [rb, cb] = cellRC(b);
	if (ca === cb) {
		const y = PAD + rb * CS;
		return [PAD + ca * CS, y, PAD + (ca + 1) * CS, y];
	}
	const x = PAD + cb * CS;
	return [x, PAD + ra * CS, x, PAD + (ra + 1) * CS];
}

function centerXY(k) {
	const [r2, c2] = S.p.centers[k];
	return [PAD + (c2 / 2 + 0.5) * CS, PAD + (r2 / 2 + 0.5) * CS];
}

function centerCells(k) {
	const [r2, c2] = S.p.centers[k];
	const rows = r2 % 2 ? [(r2 - 1) / 2, (r2 + 1) / 2] : [r2 / 2];
	const cols = c2 % 2 ? [(c2 - 1) / 2, (c2 + 1) / 2] : [c2 / 2];
	return rows.flatMap((r) => cols.map((c) => r * S.p.width + c));
}

/** Which center touches each cell, and the edges between cells of one
 * center: they never have a wall and cannot be marked. */
function computeLocked() {
	const { width: w, height: h } = S.p;
	S.centerOf = new Int32Array(w * h).fill(-1);
	S.p.centers.forEach((_, k) => centerCells(k).forEach((c) => (S.centerOf[c] = k)));
	S.locked = new Uint8Array(S.p.edges.length);
	S.p.edges.forEach(([a, b], e) => (S.locked[e] = S.centerOf[a] >= 0 && S.centerOf[a] === S.centerOf[b] ? 1 : 0));
}

function buildBoard() {
	const { width: w, height: h } = S.p;
	const W = w * CS + 2 * PAD;
	const H = h * CS + 2 * PAD;
	svg.setAttribute("viewBox", `0 0 ${W} ${H}`);
	// Grid lines, except inside centers.
	let grid = "";
	S.p.edges.forEach((_, e) => {
		if (S.locked[e]) return;
		const [x1, y1, x2, y2] = edgeLine(e);
		grid += `M${x1} ${y1}L${x2} ${y2}`;
	});
	let cells = "";
	for (let c = 0; c < w * h; c++) {
		const [r, cc] = cellRC(c);
		cells += `<rect class="cell" x="${PAD + cc * CS}" y="${PAD + r * CS}" width="${CS}" height="${CS}"/>`;
	}
	let centers = "";
	S.p.centers.forEach((_, k) => {
		const [x, y] = centerXY(k);
		centers += `<circle class="center" cx="${x}" cy="${y}" r="${CS * 0.17}"/>`;
	});
	svg.innerHTML =
		// Cells a step follows from: hatched, unlike its conclusion (filled).
		`<defs><pattern id="hatch" width="7" height="7" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">` +
		`<rect width="3" height="7" style="fill:var(--accent);opacity:.6"/></pattern></defs>` +
		`<g id="g-fill">${cells}</g><g id="g-quest"></g><path class="grid" d="${grid}"/><g id="g-over-cells"></g>` +
		`<g id="g-marks"></g><rect class="border" x="${PAD}" y="${PAD}" width="${w * CS}" height="${h * CS}"/>` +
		`<g id="g-over-edges"></g><g id="g-hover"></g><g id="g-centers">${centers}</g><g id="g-brush"></g><g id="g-rings"></g>`;
}

/** Colors of completed galaxies: closed symmetric regions with one center. */
function galaxyFills() {
	const n = S.p.width * S.p.height;
	const parent = Array.from({ length: n }, (_, i) => i);
	const find = (x) => (parent[x] === x ? x : (parent[x] = find(parent[x])));
	S.p.edges.forEach(([a, b], e) => {
		if (!hasWall(e)) parent[find(a)] = find(b);
	});
	const comps = new Map();
	for (let c = 0; c < n; c++) {
		const r = find(c);
		if (!comps.has(r)) comps.set(r, []);
		comps.get(r).push(c);
	}
	const owner = new Array(n).fill(-1);
	const centerOf = new Map();
	S.p.centers.forEach((_, k) => {
		const roots = new Set(centerCells(k).map(find));
		if (roots.size !== 1) return;
		const r = [...roots][0];
		centerOf.set(r, centerOf.has(r) ? -2 : k);
	});
	for (const [r, cells] of comps) {
		const k = centerOf.get(r);
		if (k === undefined || k < 0 || cells.length === n) continue;
		const [r2, c2] = S.p.centers[k];
		const set = new Set(cells);
		const symmetric = cells.every((c) => {
			const [cr, cc] = cellRC(c);
			const mr = r2 - cr;
			const mc = c2 - cc;
			return mr >= 0 && mc >= 0 && mr < S.p.height && mc < S.p.width && set.has(mr * S.p.width + mc);
		});
		if (symmetric) for (const c of cells) owner[c] = k;
	}
	return owner;
}

/** Distinct colors; galaxies get them so that close centers differ most.
 * Twelve hues (red, orange, yellow, lime, green, mint, cyan, azure, blue,
 * lavender, violet, pink), chosen to differ as much as possible as the board
 * shows them (see FILL), in both themes, with no dark ones: a dark color
 * looks like a faded light one; then softened (chroma down 15%) so as not
 * to glare, and the orange lightened so as not to look brown on the dark
 * background. */
const PALETTE = [
	"#d3315d", "#f08a3c", "#fcd03f", "#c0fc4f", "#4ba549", "#5cfbae",
	"#5eedf9", "#4ea4f0", "#5143e6", "#b399f2", "#c83fec", "#f48ea6",
];

/** How strongly cells are filled with their galaxy's color, by theme:
 * stronger on the dark background, where a weak fill looks muddy. */
const FILL = { light: 0.45, dark: 0.7 };
const BACKGROUND = { light: "#f6f4ef", dark: "#1c1c1e" };

function fillOpacity() {
	return matchMedia("(prefers-color-scheme: dark)").matches ? FILL.dark : FILL.light;
}

/** CIE Lab of a #rrggbb color. */
function lab(hex) {
	const lin = (v) => (v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4);
	const [r, g, b] = [1, 3, 5].map((i) => lin(parseInt(hex.slice(i, i + 2), 16) / 255));
	const xyz = [
		(0.4124 * r + 0.3576 * g + 0.1805 * b) / 0.95047,
		0.2126 * r + 0.7152 * g + 0.0722 * b,
		(0.0193 * r + 0.1192 * g + 0.9505 * b) / 1.08883,
	].map((t) => (t > 0.008856 ? Math.cbrt(t) : 7.787 * t + 16 / 116));
	return [116 * xyz[1] - 16, 500 * (xyz[0] - xyz[1]), 200 * (xyz[1] - xyz[2])];
}

/** A #rrggbb color laid over `bg` with opacity `a`. */
function over(hex, bg, a) {
	const ch = (h, i) => parseInt(h.slice(i, i + 2), 16);
	return "#" + [1, 3, 5].map((i) => Math.round(a * ch(hex, i) + (1 - a) * ch(bg, i)).toString(16).padStart(2, "0")).join("");
}

/** How far apart two palette colors look on the board: the lesser of the
 * two themes. */
const PALETTE_DIST = (() => {
	const shown = (theme) => PALETTE.map((h) => lab(over(h, BACKGROUND[theme], FILL[theme])));
	const [l, d] = [shown("light"), shown("dark")];
	const dist = (a, b) => Math.hypot(a[0] - b[0], a[1] - b[1], a[2] - b[2]);
	return PALETTE.map((_, i) => PALETTE.map((_, j) => Math.min(dist(l[i], l[j]), dist(d[i], d[j]))));
})();

/** Assigns palette colors greedily so that galaxies that may touch get
 * colors far apart: galaxies whose centers are close, and galaxies the rules
 * allow in two neighboring cells (from the start, so the colors give away
 * nothing the rules do not). Galaxies with the most such neighbors go first;
 * each takes the color least like its neighbors' colors. */
function computeColors() {
	const n = S.p.centers.length;
	const pos = S.p.centers.map(([r, c]) => [r / 2, c / 2]);
	const weights = new Map();
	const add = (i, j, w) => {
		const key = Math.min(i, j) * 100000 + Math.max(i, j);
		weights.set(key, (weights.get(key) || 0) + w);
	};
	for (let i = 0; i < n; i++) {
		for (let j = i + 1; j < n; j++) {
			const d = Math.hypot(pos[i][0] - pos[j][0], pos[i][1] - pos[j][1]);
			if (d <= 3.5) add(i, j, 1 / Math.max(d, 0.5));
		}
	}
	for (const [i, j, cells] of S.p.touch || []) add(i, j, 3 * Math.min(1, cells / 2));
	const near = Array.from({ length: n }, () => []);
	for (const [key, w] of weights) {
		const i = Math.floor(key / 100000);
		const j = key % 100000;
		near[i].push([j, w]);
		near[j].push([i, w]);
	}
	const weight = near.map((l) => l.reduce((s, [, w]) => s + w, 0));
	const order = [...Array(n).keys()].sort((a, b) => weight[b] - weight[a] || a - b);
	const color = new Array(n).fill(-1);
	const used = new Array(PALETTE.length).fill(0);
	for (const k of order) {
		let best = 0;
		let bestCost = Infinity;
		for (let h = 0; h < PALETTE.length; h++) {
			let cost = used[h] * 1e-3;
			for (const [j, w] of near[k]) if (color[j] >= 0) cost += w * Math.max(0, 50 - PALETTE_DIST[h][color[j]]) ** 2;
			if (cost < bestCost) [best, bestCost] = [h, cost];
		}
		color[k] = best;
		used[best]++;
	}
	S.colors = color.map((h) => PALETTE[h]);
}

/** The 5×5 example in the rules: the galaxy of each cell as a letter, the
 * centers in doubled coordinates and the colors of the galaxies. */
const EXAMPLE = {
	size: 5,
	owner: "BAAAABCCDDBCCDEBFFDEFFDDE",
	centers: [[0, 5], [3, 0], [3, 3], [5, 6], [6, 8], [7, 2]],
	colors: ["#5143e6", "#f08a3c", "#4ba549", "#d3315d", "#fcd03f", "#c83fec"],
};

/** The rules example as an SVG: the puzzle or, if `solved`, its solution. */
function exampleSvg(solved) {
	const { size: n, owner, centers, colors } = EXAMPLE;
	const cs = 22;
	const pad = 3;
	const side = 2 * pad + n * cs;
	const k = (r, c) => owner.charCodeAt(r * n + c) - 65;
	const at = (i) => pad + i * cs;
	let fills = "";
	let grid = "";
	let walls = "";
	for (let r = 0; r < n; r++)
		for (let c = 0; c < n; c++) {
			if (solved) fills += `<rect x="${at(c)}" y="${at(r)}" width="${cs}" height="${cs}" style="fill:${colors[k(r, c)]};fill-opacity:${fillOpacity()}"/>`;
			const right = `M${at(c + 1)} ${at(r)}V${at(r + 1)}`;
			const down = `M${at(c)} ${at(r + 1)}H${at(c + 1)}`;
			if (c + 1 < n) solved && k(r, c) !== k(r, c + 1) ? (walls += right) : (grid += right);
			if (r + 1 < n) solved && k(r, c) !== k(r + 1, c) ? (walls += down) : (grid += down);
		}
	return (
		`<svg viewBox="0 0 ${side} ${side}" width="${side}" height="${side}" role="img">${fills}` +
		`<path d="${grid}" style="stroke:var(--grid);stroke-dasharray:2 3"/>` +
		`<path d="${walls}" style="fill:none;stroke:var(--wall);stroke-width:3;stroke-linecap:round"/>` +
		`<rect x="${pad}" y="${pad}" width="${n * cs}" height="${n * cs}" style="fill:none;stroke:var(--wall);stroke-width:3"/>` +
		centers.map(([r, c]) => `<circle cx="${at(c / 2 + 0.5)}" cy="${at(r / 2 + 0.5)}" r="4.5" style="fill:#fff;stroke:#111;stroke-width:1.5"/>`).join("") +
		`</svg>`
	);
}

function galaxyColor(k) {
	return S.colors[k];
}

function render() {
	if (!S.p) return;
	const solved = isSolved();
	svg.classList.toggle("solved", solved);
	// Solved: only the coloring and full walls.
	const owner = solved ? S.p.owner : galaxyFills();
	const rects = $("g-fill").children;
	let quest = "";
	for (let c = 0; c < rects.length; c++) {
		const k = S.paint[c] >= 0 ? S.paint[c] : owner[c];
		rects[c].style.fill = k >= 0 ? galaxyColor(k) : "transparent";
		rects[c].style.fillOpacity = k >= 0 ? fillOpacity() : 0;
		if (S.paint[c] === Q && !solved) {
			const [r, cc] = cellRC(c);
			quest += `<text class="q" x="${PAD + (cc + 0.5) * CS}" y="${PAD + (r + 0.5) * CS + CS * 0.19}">?</text>`;
		}
	}
	$("g-quest").innerHTML = quest;
	let marks = "";
	S.marks.forEach((k, e) => {
		if (solved) {
			if (!S.p.walls[e]) return;
			const [x1, y1, x2, y2] = edgeLine(e);
			marks += `<line class="wall" x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}"/>`;
			return;
		}
		const auto = k !== 1 && paintWall(e);
		if (!k && !auto) return;
		const [x1, y1, x2, y2] = edgeLine(e);
		if (k === 1 || auto) marks += `<line class="wall${auto ? " auto" : ""}" x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}"/>`;
		else {
			const mx = (x1 + x2) / 2;
			const my = (y1 + y2) / 2;
			const d = CS * 0.09;
			marks += `<path class="cross" d="M${mx - d} ${my - d}L${mx + d} ${my + d}M${mx + d} ${my - d}L${mx - d} ${my + d}"/>`;
		}
	});
	$("g-marks").innerHTML = marks;
	let brush = "";
	if (S.tool === "brush" && S.brush !== null && S.brush >= 0 && !solved) {
		const [x, y] = centerXY(S.brush);
		brush = `<circle cx="${x}" cy="${y}" r="${CS * 0.3}" style="fill:none;stroke:${galaxyColor(S.brush)};stroke-width:5"/>`;
	}
	$("g-brush").innerHTML = brush + symOverlay(owner);
	renderOverlay();
	$("btn-undo").disabled = S.pos === 0;
	$("btn-redo").disabled = S.pos >= S.history.length;
	updateBrushBar();
}

function cellRect(c, color) {
	const [r, cc] = cellRC(c);
	return `<rect x="${PAD + cc * CS}" y="${PAD + r * CS}" width="${CS}" height="${CS}" style="fill:${color}"/>`;
}

/** A cell concluded: filled and framed in blue (seen on any galaxy color). */
function conclusionCell(c) {
	const [r, cc] = cellRC(c);
	return cellRect(c, css("--concl")) +
		`<rect x="${PAD + cc * CS + 1.5}" y="${PAD + r * CS + 1.5}" width="${CS - 3}" height="${CS - 3}" style="fill:none;stroke:${css("--accent")};stroke-width:3"/>`;
}

function cellOutline(c, color) {
	const [r, cc] = cellRC(c);
	return `<rect x="${PAD + cc * CS + 3}" y="${PAD + r * CS + 3}" width="${CS - 6}" height="${CS - 6}" style="fill:none;stroke:${color};stroke-width:4"/>`;
}

function edgeMark(e, color, dashed, width) {
	const [x1, y1, x2, y2] = edgeLine(e);
	return `<line x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}" style="stroke:${color};stroke-width:${width || 7};stroke-linecap:round;opacity:.85${dashed ? ";stroke-dasharray:6 5" : ""}"/>`;
}

function crossMark(e, color) {
	const [x1, y1, x2, y2] = edgeLine(e);
	const mx = (x1 + x2) / 2;
	const my = (y1 + y2) / 2;
	const d = CS * 0.14;
	return `<path d="M${mx - d} ${my - d}L${mx + d} ${my + d}M${mx + d} ${my - d}L${mx - d} ${my + d}" style="stroke:${color};stroke-width:4;stroke-linecap:round"/>`;
}

function css(name) {
	return getComputedStyle(document.documentElement).getPropertyValue(name).trim();
}

function renderOverlay() {
	let cells = "";
	let edges = "";
	let rings = "";
	const o = S.overlay;
	if (o && o.type === "hint") {
		const h = o.hint;
		if (o.level === 1) for (const c of h.area) cells += cellRect(c, css("--hint-area"));
		// The fact itself; once explained, the step shown has its own marks
		// (at first the same fact), and only one center is highlighted.
		if (o.level === 2 || (o.level >= 3 && !o.nav.length)) {
			const tg = h.target;
			if (tg.type === "wall") edges += edgeMark(tg.edge, css("--hint-edge"), true);
			else {
				cells += cellRect(tg.cell, galaxyColor(tg.galaxy));
				const [x, y] = centerXY(tg.galaxy);
				rings += `<circle class="ring" cx="${x}" cy="${y}" r="${CS * 0.32}"/>`;
			}
		}
		if (o.level >= 3 && o.nav.length) ({ cells, edges, rings } = stepOverlay(o, cells, edges, rings));
	} else if (o && o.type === "tail") {
		for (const e of o.edges) edges += edgeMark(e, css("--tail"), false, 9);
		for (const c of o.cells) cells += cellOutline(c, css("--tail"));
	} else if (o && o.type === "contra") {
		for (const [e] of o.marks) edges += edgeMark(e, css("--contra"), false, 9);
		for (const [c] of o.paints) cells += cellOutline(c, css("--contra"));
		if (o.nav.length) ({ cells, edges, rings } = stepOverlay(o, cells, edges, rings));
	} else if (o && o.type === "solution") {
		S.p.walls.forEach((w, e) => w && S.marks[e] !== 1 && (edges += edgeMark(e, css("--accent"), true, 4)));
	}
	$("g-over-cells").innerHTML = cells;
	$("g-over-edges").innerHTML = edges;
	$("g-rings").innerHTML = rings;
}

/** The step shown: in a story, the main step of the current beat; with the
 * steps told along with it (`folded`) and the facts it uses (`premises`:
 * steps of `list`, or, from outside a trial, of the chain around it). */
function current(o) {
	const top = o.nav[o.nav.length - 1];
	if (!top.story) {
		const step = top.list[top.idx];
		return { list: top.list, step, folded: [], also: [], premises: step.premise_steps.map((j) => ({ list: top.list, j })) };
	}
	const beat = top.beats[top.idx];
	const inBeat = new Set(beat.steps);
	const inner = [...new Set(beat.steps.flatMap((j) => top.list[j].premise_steps))].filter((j) => !inBeat.has(j)).sort((a, b) => a - b);
	// Facts from outside the trial, established in the chain around it.
	const outer = [...new Set(beat.steps.flatMap((j) => top.list[j].outer_steps || []))].sort((a, b) => a - b);
	const premises = [...inner.map((j) => ({ list: top.list, j })), ...outer.map((j) => ({ list: top.parent, j, outer: true }))];
	const folded = beat.steps.filter((j) => j !== beat.main && !beat.also.includes(j));
	return { list: top.list, step: top.list[beat.main], folded, also: beat.also, premises, open: beat.open };
}

/** The facts listed with numbers for the step shown, the same numbers as on
 * their cells: in a story, the steps told along with the main one first
 * (`told`); then the facts it follows from (`main`), and the exclusions seen
 * at a glance (`glance`) once shown. */
function numberedFacts(o) {
	const { list, folded, premises, open } = current(o);
	const { main, glance } = splitPremises(premises);
	const top = o.nav[o.nav.length - 1];
	const told = top.story && open === undefined ? folded.map((j) => ({ list, j })) : [];
	return { numbered: [...told, ...main, ...(o.showGlance ? glance : [])], told, main, glance };
}

/** A dashed line from cell `c` through galaxy `k`'s center to its mirror. */
function axisLine(c, k) {
	const m = mirrorCell(c, k);
	if (m < 0) return "";
	const [r, cc] = cellRC(c);
	const [mr, mc] = cellRC(m);
	const d = `M${PAD + (cc + 0.5) * CS} ${PAD + (r + 0.5) * CS}L${PAD + (mc + 0.5) * CS} ${PAD + (mr + 0.5) * CS}`;
	return `<path class="symline" d="${d}" style="stroke:${galaxyColor(k)}"/>`;
}

/** A trial's chain in beats, the way a person would tell it: an exclusion
 * used once goes with the step that uses it, a cell's galaxy found (a single
 * galaxy left, a path through it) goes with the mirror or the path it gives,
 * the assumption goes with its mirror, and the same deduction from the same
 * facts for several cells (the mirrors of a corridor) is one beat; the
 * assumption otherwise, reachability, cut-offs and the contradiction are
 * beats of their own. Each beat: its main step, the steps told alongside it
 * as equals (`also`), and all its steps, in an order where each beat comes
 * after those it rests on. */
function beatsOf(list) {
	const users = list.map(() => []);
	list.forEach((s, i) => s.premise_steps.forEach((j) => users[j].push(i)));
	const own = (s) => s.kind === "contradiction" || (s.kind === "rule" && ["assumption", "unreachable", "cutoff", "trial"].includes(s.rule));
	const isRule = (s, rule) => s.kind === "rule" && s.rule === rule;
	// An edge assumed open: the two cells share a galaxy, and what follows
	// about their galaxies from that alone (the one galaxy they can share)
	// goes with the assumption.
	const a0 = list.findIndex((s) => isRule(s, "assumption"));
	const opening = new Set();
	let open = null;
	if (a0 >= 0 && list[a0].edges.length && list[a0].positive) {
		const pair = new Set(list[a0].cells);
		list.forEach((s, j) => {
			if (j === a0 || s.edges.length || s.cells.length !== 1 || !pair.has(s.cells[0])) return;
			if (!s.premise_steps.every((i) => i === a0 || opening.has(i))) return;
			if (s.kind === "only" || (s.kind === "rule" && !s.positive)) {
				opening.add(j);
				if (s.kind === "only") open = s.galaxy;
			}
		});
	}
	const into = list.map((s, j) => {
		if (opening.has(j)) return a0;
		if (isRule(s, "assumption")) {
			// Its mirror, if that follows from it alone.
			const m = users[j].find((i) => isRule(list[i], "mirror_in") && list[i].premise_steps.length === 1);
			return m === undefined ? -1 : m;
		}
		if (own(s) || users[j].length !== 1) return -1;
		const u = list[users[j][0]];
		const exclusion = s.kind === "rule" && (s.edges.length > 0 || !s.positive);
		// A cell's galaxy found, then what it gives: its mirror or a path.
		const found = s.kind === "only" || (s.kind === "rule" && s.rule === "articulation");
		const leads = found && u.kind === "rule" && (u.rule === "mirror_in" || (s.kind === "only" && u.rule === "articulation"));
		return exclusion || leads ? users[j][0] : -1;
	});
	const root = (j) => (into[j] < 0 ? j : root(into[j]));
	const groups = new Map();
	list.forEach((_, j) => {
		const r = root(j);
		if (!groups.has(r)) groups.set(r, []);
		groups.get(r).push(j);
	});
	// The same deduction from the same facts: one beat, at the first of them
	// (their premises are all known there).
	const beats = [];
	const same = new Map();
	for (const [r, steps] of [...groups].sort((a, b) => a[0] - b[0])) {
		const s = list[r];
		const key = own(s) ? `#${r}` : `${s.kind}/${s.rule}/${s.galaxy}/${s.positive}/${s.premise_steps.join(",")}`;
		const b = same.get(key);
		if (b) {
			b.also.push(r);
			b.steps.push(...steps);
		} else {
			const beat = { main: r, also: [], steps: [...steps] };
			if (r === a0 && open !== null) beat.open = open;
			same.set(key, beat);
			beats.push(beat);
		}
	}
	for (const b of beats) b.steps.sort((x, y) => x - y);
	// Each beat after the beats it rests on, else in the order of their
	// first steps (the assumption first, even if its mirror comes later).
	const beatOf = [];
	beats.forEach((b, i) => b.steps.forEach((j) => (beatOf[j] = i)));
	const deps = beats.map((b, i) => new Set(b.steps.flatMap((j) => list[j].premise_steps.map((p) => beatOf[p])).filter((d) => d !== i && d !== undefined)));
	const told = new Set();
	const order = [];
	while (order.length < beats.length) {
		const left = beats.map((_, i) => i).filter((i) => !told.has(i));
		const ready = left.filter((i) => [...deps[i]].every((d) => told.has(d)));
		const next = (ready.length ? ready : left).reduce((a, b) => (beats[b].steps[0] < beats[a].steps[0] ? b : a));
		told.add(next);
		order.push(beats[next]);
	}
	return order;
}

/** Opens a trial's chain (with the chain around it) as a story, beat by
 * beat; with `fromMarks`, a contradiction's chain from the player's marks,
 * whose assumptions are those marks. */
function story(list, parent, fromMarks) {
	if (fromMarks) list = list.map((s) => (s.kind === "rule" && s.rule === "assumption" ? { ...s, mark: true } : s));
	return { list, parent, idx: 0, story: true, beats: beatsOf(list), fromMarks: !!fromMarks };
}

function badge(i) {
	return `<span class="badge">${i + 1}</span>`;
}

function stepOverlay(o, cells, edges, rings) {
	const { list, step: s, folded, also, premises, open } = current(o);
	const top = o.nav[o.nav.length - 1];
	if (open !== undefined) {
		// The one galaxy the two cells can share.
		const [x, y] = centerXY(open);
		rings += `<circle class="ring" cx="${x}" cy="${y}" r="${CS * 0.34}"/><circle cx="${x}" cy="${y}" r="${CS * 0.26}" style="fill:none;stroke:${galaxyColor(open)};stroke-width:4"/>`;
	}
	if (top.story) {
		// What the trial has imagined so far: cells put in a galaxy, outlined
		// with dashes in its color, and walls, dashed.
		for (const p of top.beats.slice(0, top.idx).flatMap((b) => b.steps).map((j) => list[j])) {
			if (p.edges.length) {
				if (!p.positive && p.kind !== "contradiction") for (const e of p.edges) edges += edgeMark(e, css("--wall"), true, 4);
			} else if (p.positive && p.galaxy !== null && p.galaxy !== undefined) {
				for (const c of p.cells) {
					const [r, cc] = cellRC(c);
					const color = galaxyColor(p.galaxy);
					cells += `<rect x="${PAD + cc * CS + 3}" y="${PAD + r * CS + 3}" width="${CS - 6}" height="${CS - 6}" style="fill:${color};fill-opacity:.35;stroke:${color};stroke-width:3;stroke-dasharray:5 4"/>`;
				}
			}
		}
		// Where the contradiction will be, outlined in red until it comes.
		const end = list[list.length - 1];
		if (top.idx < top.beats.length - 1 && end.kind === "contradiction") {
			for (const c of end.cells) cells += cellOutline(c, css("--tail"));
		}
		// The steps told along with the main one: conclusions of this beat too.
		for (const j of [...folded, ...also]) {
			const f = list[j];
			if (f.edges.length) for (const e of f.edges) edges += edgeMark(e, css("--accent"), false, 7);
			else for (const c of f.cells) cells += conclusionCell(c);
		}
	}
	const conflict = s.kind === "contradiction";
	for (const c of s.premise_cells) cells += cellRect(c, "url(#hatch)");
	if (s.kind === "rule" && ["symmetry", "mirror_in", "cutoff"].includes(s.rule) && s.galaxy !== null && s.galaxy !== undefined) {
		// The line through the center from each cell to its mirror.
		for (const c of s.cells) {
			const m = mirrorCell(c, s.galaxy);
			if (!(s.cells.includes(m) && m < c)) edges += axisLine(c, s.galaxy);
		}
	}
	if (s.kind === "rule" && s.rule === "cutoff" && s.taken) {
		// What the galaxy would take, dashed in its color, and the cell it
		// would cut off, in red (with the center of its galaxy, if known).
		const color = galaxyColor(s.galaxy);
		for (const c of s.taken) {
			const [r, cc] = cellRC(c);
			cells += `<rect x="${PAD + cc * CS + 3}" y="${PAD + r * CS + 3}" width="${CS - 6}" height="${CS - 6}" style="fill:${color};fill-opacity:.35;stroke:${color};stroke-width:3;stroke-dasharray:5 4"/>`;
		}
		// The cell cut off: outlined in red and crossed out, over the rest.
		const [r, cc] = cellRC(s.cut);
		const [x0, y0, x1, y1] = [PAD + cc * CS + CS * 0.25, PAD + r * CS + CS * 0.25, PAD + cc * CS + CS * 0.75, PAD + r * CS + CS * 0.75];
		rings += cellOutline(s.cut, css("--tail")) +
			`<path d="M${x0} ${y0}L${x1} ${y1}M${x1} ${y0}L${x0} ${y1}" style="stroke:${css("--tail")};stroke-width:5;stroke-linecap:round"/>`;
		if (s.cut_galaxy !== null && s.cut_galaxy !== undefined) {
			const [x, y] = centerXY(s.cut_galaxy);
			rings += `<circle cx="${x}" cy="${y}" r="${CS * 0.27}" style="fill:none;stroke:${galaxyColor(s.cut_galaxy)};stroke-width:4"/>`;
		}
	}
	if (!s.edges.length || conflict) {
		for (const c of s.cells) cells += conflict ? cellRect(c, "rgba(224,49,49,.45)") : conclusionCell(c);
	}
	for (const e of s.premise_edges) edges += edgeMark(e, css("--accent"), true, 5);
	for (const e of s.edges) edges += edgeMark(e, conflict ? css("--tail") : css("--accent"), false, 7);
	for (const [e] of s.marks) edges += edgeMark(e, css("--used-mark"), false, 8);
	for (const [c] of s.paints) cells += cellOutline(c, css("--used-mark"));
	if (s.galaxy !== null && s.galaxy !== undefined) {
		const [x, y] = centerXY(s.galaxy);
		rings += `<circle class="ring" cx="${x}" cy="${y}" r="${CS * 0.34}"/>`;
		rings += `<circle cx="${x}" cy="${y}" r="${CS * 0.26}" style="fill:none;stroke:${galaxyColor(s.galaxy)};stroke-width:4"/>`;
	}
	// The facts this step follows from: their cells hatched (not the step's
	// own conclusion, which is filled), their galaxies ringed in their
	// colors; the facts listed with numbers carry them on each of their cells.
	const { numbered } = numberedFacts(o);
	const own = new Set(s.edges.length ? [] : s.cells);
	for (const e of premises) for (const c of (e.list[e.j] || { cells: [] }).cells) if (!own.has(c)) cells += cellRect(c, "url(#hatch)");
	const ringed = new Set([s.galaxy]);
	const numbers = new Map();
	numbered.forEach((e, i) => {
		const p = e.list[e.j];
		if (!p) return;
		const k = p.galaxy;
		if (k !== null && k !== undefined && !ringed.has(k)) {
			ringed.add(k);
			const [x, y] = centerXY(k);
			rings += `<circle cx="${x}" cy="${y}" r="${CS * 0.27}" style="fill:none;stroke:${galaxyColor(k)};stroke-width:4"/>`;
		}
		for (const c of p.cells) numbers.set(c, [...(numbers.get(c) || []), i + 1]);
	});
	for (const [c, nums] of numbers) rings += cellNumbers(c, nums);
	return { cells, edges, rings };
}

/** The numbers of the listed facts about a cell, in its top left corner
 * (clear of centers and of what is drawn in the middle). */
function cellNumbers(c, nums) {
	const label = nums.length > 3 ? nums.slice(0, 3).join(",") + "…" : nums.join(",");
	const [r, cc] = cellRC(c);
	const h = CS * 0.36;
	const w = Math.max(h, CS * 0.13 * label.length + CS * 0.16);
	const x = PAD + cc * CS + 2;
	const y = PAD + r * CS + 2;
	return `<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="${h / 2}" style="fill:#fff;stroke:${css("--accent")};stroke-width:1.5"/>` +
		`<text x="${x + w / 2}" y="${y + h * 0.74}" text-anchor="middle" style="font:bold ${CS * 0.25}px sans-serif;fill:${css("--accent")}">${label}</text>`;
}

// ---------------------------------------------------------------- input

function toBoard(ev) {
	const pt = svg.createSVGPoint();
	pt.x = ev.clientX;
	pt.y = ev.clientY;
	return pt.matrixTransform(svg.getScreenCTM().inverse());
}

/** The edge nearest to a board point within `lim` cells of it, or -1. */
function edgeAt(x, y, lim) {
	const { width: w, height: h } = S.p;
	const fx = (x - PAD) / CS;
	const fy = (y - PAD) / CS;
	const vx = Math.round(fx);
	const hy = Math.round(fy);
	const r = Math.floor(fy);
	const c = Math.floor(fx);
	const cand = [];
	if (vx > 0 && vx < w && r >= 0 && r < h) cand.push([Math.abs(fx - vx), edgeIndex(r * w + vx - 1, r * w + vx)]);
	if (hy > 0 && hy < h && c >= 0 && c < w) cand.push([Math.abs(fy - hy), edgeIndex((hy - 1) * w + c, hy * w + c)]);
	const best = cand.filter(([d]) => d < lim).sort((a, b) => a[0] - b[0])[0];
	// The nearest edge inside a center is not clickable: nothing happens.
	return best && !S.locked[best[1]] ? best[1] : -1;
}

/** The cell at a board point, or -1. */
function cellAt(x, y) {
	const c = Math.floor((x - PAD) / CS);
	const r = Math.floor((y - PAD) / CS);
	return r >= 0 && c >= 0 && r < S.p.height && c < S.p.width ? r * S.p.width + c : -1;
}

/** The center whose dot is at a board point, or -1: within a quarter of a
 * cell, but at least 10 screen pixels so that a finger can hit it. The rest
 * of a cell with a center is the cell. */
function centerAt(x, y) {
	let best = -1;
	let dist = Math.max(CS * 0.25, 10 / svg.getScreenCTM().a);
	S.p.centers.forEach((_, k) => {
		const [cx, cy] = centerXY(k);
		const d = Math.hypot(cx - x, cy - y);
		if (d < dist) [best, dist] = [k, d];
	});
	return best;
}

/** The cell symmetric to `c` about galaxy `k`'s center, or -1. */
function mirrorCell(c, k) {
	const [r2, c2] = S.p.centers[k];
	const [r, cc] = cellRC(c);
	const mr = r2 - r;
	const mc = c2 - cc;
	return mr >= 0 && mc >= 0 && mr < S.p.height && mc < S.p.width ? mr * S.p.width + mc : -1;
}

/** Changes painting `c` with `value` (a galaxy or -1), with its mirror. */
function paintChanges(c, value) {
	// Cells of centers keep their center's color.
	if (S.centerOf[c] >= 0) return [];
	const out = [{ c, to: value }];
	if (value === Q) return out;
	const k = value >= 0 ? value : S.paint[c];
	if (S.sym && k >= 0) {
		const m = mirrorCell(c, k);
		// Erasing clears the mirror only if it has the same color.
		if (m >= 0 && m !== c && S.centerOf[m] < 0 && (value >= 0 || S.paint[m] === k)) out.push({ c: m, to: value });
	}
	return out;
}

/** Symmetry tool: show (or hide) the mirrors of a cell. */
function symTap(x, y) {
	const c = cellAt(x, y);
	S.symCell = c < 0 || c === S.symCell ? null : c;
	render();
}

/** Galaxies whose region is closed and colored. */
function completedGalaxies(owner) {
	return new Set(owner.filter((k) => k >= 0));
}

/** Dashed lines from the symmetry tool's cell through each unfinished
 * galaxy's center to the mirror cell (if on the grid). A cell whose galaxy
 * is known (a center's cell, a painted cell, a closed area) shows only its
 * own galaxy. Mirrors that cannot be in the galaxy are crossed out, their
 * lines faint. Lines leaving the cell in nearly the same direction would run
 * together: the shortest goes straight, each longer one bends into an
 * S-curve that still passes through its center, the more lines it goes
 * around the more, all to the side away from other lines. */
function symOverlay(owner) {
	const c = S.symCell;
	if (S.tool !== "sym" || c === null) return "";
	const done = completedGalaxies(owner);
	const own = S.centerOf[c] >= 0 ? S.centerOf[c] : S.paint[c] >= 0 ? S.paint[c] : owner[c];
	const [r, cc] = cellRC(c);
	const x0 = PAD + (cc + 0.5) * CS;
	const y0 = PAD + (r + 0.5) * CS;
	const lines = [];
	S.p.centers.forEach((_, k) => {
		if (own >= 0 ? k !== own : done.has(k)) return;
		const m = mirrorCell(c, k);
		if (m < 0) return;
		// Mirrors that plainly cannot be in galaxy k: another center's cell, a
		// cell painted another color, or a closed area of another galaxy.
		const other = (g) => g >= 0 && g !== k;
		const dim = other(S.centerOf[m]) || other(S.paint[m]) || other(owner[m]);
		const [x, y] = centerXY(k);
		lines.push({ k, m, dim, x, y, angle: Math.atan2(y - y0, x - x0), dist: Math.hypot(x - x0, y - y0) });
	});
	// Bunches of lines in nearly one direction (within a few degrees of the
	// bunch's first line, going around the circle from a gap).
	lines.sort((a, b) => a.angle - b.angle || a.dist - b.dist);
	const apart = (a, b) => Math.abs(((b.angle - a.angle + 3 * Math.PI) % (2 * Math.PI)) - Math.PI);
	const NEAR = 0.12;
	let first = lines.findIndex((l, i) => apart(lines[(i + lines.length - 1) % lines.length], l) >= NEAR);
	if (first < 0) first = 0;
	const ring = [...lines.slice(first), ...lines.slice(0, first)];
	const bunches = [];
	for (const l of ring) {
		const last = bunches[bunches.length - 1];
		if (last && apart(last[0], l) < NEAR) last.push(l);
		else bunches.push([l]);
	}
	let out = cellRect(c, "rgba(47,111,223,.25)");
	// A line's curve: control points symmetric about the center, so that it
	// passes it; the more lines it goes around (`turns`), the more it bends
	// (a bend b strays about 0.3 b from the straight line; less on short
	// lines).
	const curve = ({ m, x, y, dist }, turns) => {
		const [mr, mc] = cellRC(m);
		const x1 = PAD + (mc + 0.5) * CS;
		const y1 = PAD + (mr + 0.5) * CS;
		const len = dist || 1;
		const bend = turns * CS * 1.2 * Math.min(1, len / (3 * CS));
		const ux = (x - x0) * 0.6 - ((y - y0) / len) * bend;
		const uy = (y - y0) * 0.6 + ((x - x0) / len) * bend;
		return [x0, y0, x0 + ux, y0 + uy, x1 - ux, y1 - uy, x1, y1];
	};
	const onBoard = (pts) => {
		const at = (t, i) => (1 - t) ** 3 * pts[i] + 3 * (1 - t) ** 2 * t * pts[i + 2] + 3 * (1 - t) * t * t * pts[i + 4] + t ** 3 * pts[i + 6];
		const [w, h] = [PAD + S.p.width * CS, PAD + S.p.height * CS];
		for (let t = 0.05; t < 1; t += 0.05) {
			const [x, y] = [at(t, 0), at(t, 1)];
			if (x < PAD || y < PAD || x > w || y > h) return false;
		}
		return true;
	};
	for (const bunch of bunches) {
		// The shortest line straight, the others bent away from the nearest
		// line outside the bunch (the other way if that leaves the board).
		bunch.sort((a, b) => a.dist - b.dist);
		const outside = lines.filter((l) => !bunch.includes(l));
		const nearest = outside.length ? outside.reduce((a, b) => (apart(bunch[0], b) < apart(bunch[0], a) ? b : a)) : null;
		let side = nearest && Math.sin(nearest.angle - bunch[0].angle) > 0 ? -1 : 1;
		const last = bunch.length - 1;
		if (last && !onBoard(curve(bunch[last], side * last)) && onBoard(curve(bunch[last], -side * last))) side = -side;
		bunch.forEach((line, i) => {
			const { k, dim } = line;
			const pts = curve(line, side * i);
			const [x1, y1] = [pts[6], pts[7]];
			const d = `M${pts[0]} ${pts[1]}C${pts[2]} ${pts[3]} ${pts[4]} ${pts[5]} ${x1} ${y1}`;
			const color = galaxyColor(k);
			const faint = dim ? ";opacity:.35" : "";
			out += `<path class="symline${dim ? " dim" : ""}" data-k="${k}" d="${d}" style="stroke:${color}${faint}"/>`;
			const h = CS * 0.2;
			out += dim
				? `<rect x="${x1 - h}" y="${y1 - h}" width="${2 * h}" height="${2 * h}" rx="4" style="fill:none;stroke:${color};stroke-width:2.5"/>` +
					`<path d="M${x1 - h * 0.6} ${y1 - h * 0.6}L${x1 + h * 0.6} ${y1 + h * 0.6}M${x1 + h * 0.6} ${y1 - h * 0.6}L${x1 - h * 0.6} ${y1 + h * 0.6}" style="stroke:${color};stroke-width:2.5;stroke-linecap:round"/>`
				: `<rect x="${x1 - h}" y="${y1 - h}" width="${2 * h}" height="${2 * h}" rx="4" style="fill:${color};stroke:#222;stroke-width:1"/>`;
		});
	}
	return out;
}

/** The cells of galaxy k the player sees: painted in its color, or its
 * center's cells. */
function regionCells(k) {
	const cells = new Set(centerCells(k));
	S.paint.forEach((p, c) => p === k && cells.add(c));
	return cells;
}

/** New walls symmetric to the walls around galaxy k's cells (`region`),
 * given walls (`wall(e)`). The border counts as a wall: the cell beyond it
 * is not in the galaxy, so neither is its mirror. */
function mirroredWalls(k, region, wall) {
	const { width: w, height: h } = S.p;
	const [r2, c2] = S.p.centers[k];
	const inside = (r, c) => r >= 0 && c >= 0 && r < h && c < w;
	const out = new Set();
	for (const x of region) {
		const [r, c] = cellRC(x);
		const [mr, mc] = [r2 - r, c2 - c];
		if (!inside(mr, mc)) continue;
		for (const [dr, dc] of [[-1, 0], [1, 0], [0, -1], [0, 1]]) {
			const [nr, nc] = [r + dr, c + dc];
			if (inside(nr, nc)) {
				const y = nr * w + nc;
				if (region.has(y) || !wall(edgeIndex(x, y))) continue;
			}
			// The neighbor (or the border beyond x) is outside the galaxy: so is its mirror.
			const [yr, yc] = [r2 - nr, c2 - nc];
			if (!inside(yr, yc)) continue;
			const me = edgeIndex(mr * w + mc, yr * w + yc);
			if (me >= 0 && !wall(me) && !S.locked[me]) out.add(me);
		}
	}
	return out;
}

/** Mirror walls for the brush's galaxy. */
function mirrorWalls() {
	const k = S.brush;
	if (k === null || k < 0) return toast(t("pick_color"));
	const added = mirroredWalls(k, regionCells(k), hasWall);
	if (!added.size) return toast(t("nothing_to_add"));
	applyChanges([...added].map((e) => ({ e, to: 1 })), false);
}

/** Walls between cells of different centers, then mirror walls for every
 * galaxy, again and again while walls get added; one move in all. */
function mirrorAll() {
	if (!S.p) return;
	const owner = galaxyFills();
	const regions = S.p.centers.map((_, k) => {
		const cells = regionCells(k);
		owner.forEach((o, c) => o === k && cells.add(c));
		return cells;
	});
	const added = new Set();
	const wall = (e) => hasWall(e) || added.has(e);
	// Walls between cells plainly in different galaxies: cells of different
	// centers, or a center's cell next to a cell painted another color.
	const known = (c) => (S.centerOf[c] >= 0 ? S.centerOf[c] : S.paint[c] >= 0 ? S.paint[c] : -1);
	S.p.edges.forEach(([a, b], e) => {
		const [ka, kb] = [known(a), known(b)];
		if (ka >= 0 && kb >= 0 && ka !== kb && !wall(e)) added.add(e);
	});
	for (let changed = true; changed; ) {
		changed = false;
		regions.forEach((region, k) => {
			for (const e of mirroredWalls(k, region, wall)) {
				added.add(e);
				changed = true;
			}
		});
	}
	if (!added.size) return toast(t("nothing_to_add"));
	applyChanges([...added].map((e) => ({ e, to: 1 })), false);
}

/** Walls along the whole border of galaxy k's painted cells, if they form
 * one connected region. */
function outlineRegion() {
	const k = S.brush;
	if (k === null || k < 0) return toast(t("pick_color"));
	const region = regionCells(k);
	const start = region.values().next().value;
	const seen = new Set([start]);
	const stack = [start];
	while (stack.length) {
		const c = stack.pop();
		for (const [a, b] of S.p.edges) {
			const q = a === c ? b : b === c ? a : -1;
			if (q >= 0 && region.has(q) && !seen.has(q)) {
				seen.add(q);
				stack.push(q);
			}
		}
	}
	if (seen.size !== region.size) return toast(t("not_connected"));
	const changes = [];
	S.p.edges.forEach(([a, b], e) => {
		if (region.has(a) !== region.has(b) && !hasWall(e)) changes.push({ e, to: 1 });
	});
	if (!changes.length) return toast(t("nothing_to_add"));
	applyChanges(changes, false);
}

$("brush-mirror").addEventListener("click", mirrorWalls);
$("btn-mirror-all").addEventListener("click", mirrorAll);
$("brush-outline").addEventListener("click", outlineRegion);

/** Picks a galaxy's color and paints its center cells (always that color). */
function pickBrush(k) {
	S.brush = k;
	applyChanges(centerCells(k).map((c) => ({ c, to: k })), false);
	render();
}

/** Brush tool: pick a color at a center or a colored cell, or paint (or
 * erase, with `erase`). */
function brushDown(x, y, erase) {
	const c = cellAt(x, y);
	if (c < 0) return null;
	// A cell of a center is never another color: a tap on it means the
	// center. Picking the chosen color again just repaints its cells.
	if (S.centerOf[c] >= 0) {
		pickBrush(S.centerOf[c]);
		return null;
	}
	if (erase) return S.paint[c] >= 0 ? { value: -1, last: c, first: paintChanges(c, -1) } : null;
	if (S.brush === null) {
		const owner = galaxyFills();
		const picked = S.paint[c] >= 0 ? S.paint[c] : owner[c];
		if (picked >= 0) pickBrush(picked);
		else toast(t("pick_color"));
		return null;
	}
	const value = S.paint[c] === S.brush ? -1 : S.brush;
	return { value, last: c, first: paintChanges(c, value) };
}

svg.addEventListener("pointerdown", (ev) => {
	if (!S.p) return;
	const { x, y } = toBoard(ev);
	if (ev.pointerType !== "mouse" && S.tool !== "wall" && S.tool !== "cross") {
		// Touch: a short tap acts; moving or pinching is left to the browser.
		S.tap = { x: ev.clientX, y: ev.clientY, id: ev.pointerId };
		return;
	}
	if (S.tool === "sym") {
		symTap(x, y);
		return;
	}
	if (S.tool === "brush") {
		ev.preventDefault();
		const drag = brushDown(x, y, ev.button === 2);
		if (drag) {
			S.drag = { value: drag.value, last: drag.last, id: ev.pointerId, brush: true, group: null };
			applyDrag(drag.first);
			try {
				svg.setPointerCapture(ev.pointerId);
			} catch (err) {
				/* not supported: dragging still works inside the board */
			}
		}
		return;
	}
	if (ev.pointerType !== "mouse") {
		// Touch: a short tap toggles; moving or pinching is left to the browser.
		S.tap = { x: ev.clientX, y: ev.clientY, id: ev.pointerId };
		return;
	}
	const e = edgeAt(x, y, 0.3);
	if (e < 0) return;
	ev.preventDefault();
	if (paintWall(e)) return toast(t("auto_wall"));
	// The right button (or Shift) places the other kind of mark.
	const other = ev.button === 2 || ev.shiftKey;
	const kind = (S.tool === "cross") !== other ? 2 : 1;
	const value = S.marks[e] === kind ? 0 : kind;
	S.drag = { value, last: e, id: ev.pointerId, group: null };
	try {
		svg.setPointerCapture(ev.pointerId);
	} catch (err) {
		/* not supported: dragging still works inside the board */
	}
	applyDrag([{ e, to: value }]);
});

/** Desktop: show what a click would act on (an edge or a cell). */
function hover(ev) {
	if (!S.p || ev.pointerType !== "mouse" || S.drag || isSolved()) return setHover("");
	const { x, y } = toBoard(ev);
	let key = "";
	let shape = "";
	if (S.tool === "wall" || S.tool === "cross") {
		const e = edgeAt(x, y, 0.3);
		if (e >= 0 && !paintWall(e)) {
			key = "e" + e;
			const [x1, y1, x2, y2] = edgeLine(e);
			shape = `<line class="hover" x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}"/>`;
		}
	} else if (S.tool === "brush" && cellAt(x, y) >= 0 && S.centerOf[cellAt(x, y)] >= 0) {
		const k = S.centerOf[cellAt(x, y)];
		key = "k" + k;
		const [cx, cy] = centerXY(k);
		shape = `<circle class="hover" cx="${cx}" cy="${cy}" r="${CS * 0.27}" style="stroke-width:4"/>`;
	} else {
		const c = cellAt(x, y);
		if (c >= 0) {
			key = "c" + c;
			const [r, cc] = cellRC(c);
			shape = `<rect class="hover" x="${PAD + cc * CS + 3}" y="${PAD + r * CS + 3}" width="${CS - 6}" height="${CS - 6}" style="stroke-width:3"/>`;
		}
	}
	if (key !== S.hoverKey) {
		S.hoverKey = key;
		setHover(shape);
	}
}

function setHover(shape) {
	const g = $("g-hover");
	if (g && g.innerHTML !== shape) g.innerHTML = shape;
	if (!shape) S.hoverKey = "";
}

svg.addEventListener("pointerleave", () => setHover(""));

svg.addEventListener("pointermove", (ev) => {
	hover(ev);
	if (!S.drag || ev.pointerId !== S.drag.id) return;
	const { x, y } = toBoard(ev);
	if (S.drag.brush) {
		const c = cellAt(x, y);
		if (c < 0 || c === S.drag.last) return;
		S.drag.last = c;
		applyDrag(paintChanges(c, S.drag.value));
		return;
	}
	// Near a vertex the perpendicular edge is as close: wait until past it.
	const fx = (x - PAD) / CS;
	const fy = (y - PAD) / CS;
	if (Math.abs(fx - Math.round(fx)) < 0.25 && Math.abs(fy - Math.round(fy)) < 0.25) return;
	const e = edgeAt(x, y, 0.25);
	if (e < 0 || e === S.drag.last) return;
	S.drag.last = e;
	if (!paintWall(e)) applyDrag([{ e, to: S.drag.value }]);
});

svg.addEventListener("pointerup", (ev) => {
	S.drag = null;
	const tap = S.tap;
	S.tap = null;
	if (!tap || tap.id !== ev.pointerId || Math.hypot(ev.clientX - tap.x, ev.clientY - tap.y) > 12) return;
	const { x, y } = toBoard(ev);
	if (S.tool === "sym") return symTap(x, y);
	if (S.tool === "brush") {
		const tapped = brushDown(x, y, false);
		if (tapped) applyChanges(tapped.first, false);
		return;
	}
	const e = edgeAt(x, y, 0.5);
	if (e < 0) return;
	if (paintWall(e)) return toast(t("auto_wall"));
	const kind = S.tool === "cross" ? 2 : 1;
	applyChanges([{ e, to: S.marks[e] === kind ? 0 : kind }], false);
});

svg.addEventListener("pointercancel", () => {
	S.drag = null;
	S.tap = null;
});

svg.addEventListener("contextmenu", (ev) => ev.preventDefault());

document.addEventListener("keydown", (ev) => {
	if (ev.target.tagName === "TEXTAREA" || ev.target.tagName === "INPUT") return;
	const mod = ev.ctrlKey || ev.metaKey;
	if (mod && ev.key.toLowerCase() === "z" && !ev.shiftKey) (undo(), ev.preventDefault());
	else if (mod && (ev.key.toLowerCase() === "y" || (ev.key.toLowerCase() === "z" && ev.shiftKey))) (redo(), ev.preventDefault());
	else if (!mod && ev.key.toLowerCase() === "h") onHint();
	else if (ev.key === "Escape" && !document.querySelector("dialog[open]") && (S.overlay || S.panel)) closePanel();
	else if (!mod && { w: 1, x: 1, b: 1, s: 1 }[ev.key.toLowerCase()]) setTool({ w: "wall", x: "cross", b: "brush", s: "sym" }[ev.key.toLowerCase()]);
});

// ---------------------------------------------------------------- panel

function setPanel(fn) {
	S.panel = fn;
	refreshPanel();
}

/** The panel, with a button that hides it and what it marks on the board. */
function refreshPanel() {
	const body = S.panel ? S.panel() : "";
	$("panel").innerHTML = body && `<button class="panel-close" data-act="close" title="${esc(t("close_panel"))}" aria-label="${esc(t("close_panel"))}">×</button>` + body;
}

/** Hides the panel and the hint, error tail or contradiction on the board. */
function closePanel() {
	S.overlay = null;
	renderOverlay();
	setPanel(null);
}

function busy(msg, fn) {
	setPanel(() => `<p class="muted">${esc(msg)}</p>`);
	setTimeout(fn, 30);
}

function levelName(d) {
	return t("level_name_" + d);
}

/** Whether a step is an exclusion seen at a glance: the cell's mirror is
 * another center's cell or a cell of another color, or walls cut it off. */
function isGlance(s) {
	return s.kind === "rule" && (s.rule === "symmetry" || s.rule === "unreachable") && s.in_sight;
}

/** Premises worth numbering, and those seen at a glance. */
function splitPremises(premises) {
	const main = premises.filter((e) => !isGlance(e.list[e.j]));
	const glance = premises.filter((e) => isGlance(e.list[e.j]));
	return { main, glance };
}

/** The "why?" button of a premise. */
function whyButton(e) {
	return `<button data-act="why" data-step="${e.j}"${e.outer ? ' data-outer="1"' : ""}>${esc(t("why"))}</button>`;
}

/** Navigation over an explanation: a stack of (list of steps, index). */
function explanation(steps) {
	return steps.length ? [{ list: steps, idx: steps.length - 1 }] : [];
}

/** Whether a cell touches the center of a galaxy other than `k`. */
function isOtherCenterCell(c, k) {
	return S.p.centers.some((_, j) => j !== k && centerCells(j).includes(c));
}

function stepText(s) {
	switch (s.kind) {
		case "rule":
			if (s.rule === "trial" && s.edges.length) return t(s.positive ? "r_trial_nowall" : "r_trial_wall");
			if (s.rule === "trial") return t(s.positive ? "r_trial_in" : "r_trial");
			if (s.rule === "assumption" && s.mark) return t(s.edges.length ? (s.positive ? "r_mark_nowall" : "r_mark_wall") : "r_mark_paint");
			if (s.rule === "assumption" && s.edges.length) return t(s.positive ? "r_assumption_nowall" : "r_assumption_wall");
			if (s.rule === "articulation" && s.cells.length > 1) return t("r_articulation_many");
			if (s.rule === "cutoff") {
				const corridor = s.taken && s.taken.length > s.cells.length;
				return t((corridor ? "r_cutoff" : "r_cutoff_pair") + (s.cut_galaxy !== null && s.cut_galaxy !== undefined ? "_known" : ""));
			}
			if (s.rule === "nowall" && !s.premise_cells.length) return t("r_nowall_geom");
			if (s.rule === "symmetry" && isOtherCenterCell(s.premise_cells[0], s.galaxy)) return t("r_symmetry_center");
			if (s.rule === "separate" && !s.premise_cells.length) return t("r_separate_geom");
			return t("r_" + s.rule);
		case "only":
			return t(s.premise_steps.length ? "r_only" : "r_only_geom");
		default:
			if (s.edges.length > 1) return t("r_contradiction_vertex");
			if (s.edges.length === 1) return t("r_contradiction_edge");
			return t("r_contradiction");
	}
}

/** A translated text with HTML put in for its placeholders. */
function tHtml(key, html) {
	let s = esc(t(key));
	for (const [k, v] of Object.entries(html)) s = s.replaceAll("{" + k + "}", v);
	return s;
}

/** A step as a fact in a list: its cells by number `i` (shown on them on
 * the board), its galaxy by color, and briefly what it rests on. */
function factHtml(s, i) {
	if (s.kind === "contradiction") return esc(stepText(s));
	const many = s.edges.length ? false : s.cells.length > 1;
	const key = s.edges.length ? (s.positive ? "f_nowall" : "f_wall") : (s.positive ? "f_in" : "f_out") + (many ? "_many" : "_one");
	let why;
	if (s.kind === "only") why = s.premise_steps.length ? "only" : "only_geom";
	else if (s.rule === "assumption") why = s.mark ? "mark" : "assumption";
	else if (s.rule === "symmetry" && isOtherCenterCell(s.premise_cells[0], s.galaxy)) why = "symmetry_center";
	else if (s.rule === "articulation" && many) why = "articulation_many";
	else if (s.rule === "nowall" && !s.premise_cells.length) why = "nowall_geom";
	else why = s.rule;
	return `${tHtml(key, { n: badge(i), g: galaxySwatch(s.galaxy) })} <span class="muted">(${esc(t("rs_" + why))})</span>.`;
}

/** What the marks on the board mean, for the step shown. */
function legend(o, s) {
	const sw = (cls, style) => `<span class="swatch ${cls}"${style ? ` style="${style}"` : ""}></span>`;
	const items = [
		[sw("concl", `background:${css("--concl")}`), "lg_concl"],
		[sw("hatch"), "lg_premise"],
		[sw("", `background:${css("--used-mark")}`), "lg_marks"],
		[sw("ring"), "lg_center"],
	];
	const top = o && o.nav[o.nav.length - 1];
	const rule = s && s.kind === "rule" ? s.rule : "";
	const others = o && o.nav && o.nav.length ? numberedFacts(o).numbered.some((e) => {
		const k = e.list[e.j] && e.list[e.j].galaxy;
		return k !== null && k !== undefined && k !== s.galaxy;
	}) : false;
	if (others) items.push([sw("ring other"), "lg_rings"]);
	if (["symmetry", "mirror_in", "cutoff"].includes(rule)) items.push([sw("axis"), "lg_axis"]);
	if (rule === "cutoff" || (top && top.story && top.idx > 0)) items.push([sw("dashed"), "lg_imagined"]);
	if (rule === "cutoff") items.push([sw("cross"), "lg_cut"]);
	if (top && top.story && top.idx < top.beats.length - 1 && top.list[top.list.length - 1].kind === "contradiction") items.push([sw("goal"), "lg_goal"]);
	return `<p class="muted legend">${items.map(([s, k]) => `<span>${s}${esc(t(k))}</span>`).join(" ")}</p>`;
}

/** A small square in a galaxy's color, naming the galaxy in texts. */
function galaxySwatch(k) {
	return k === null || k === undefined ? "" : `<span class="swatch" style="background:${galaxyColor(k)}"></span>`;
}

function stepsNav(o) {
	const { list, step, folded, premises, open } = current(o);
	const { told, main, glance } = numberedFacts(o);
	const top = o.nav[o.nav.length - 1];
	let html = "";
	const opened = open !== undefined;
	if (top.story) {
		// A trial, told beat by beat from the assumption to the contradiction.
		html += `<p class="muted">${esc(t("story_step", { i: top.idx + 1, n: top.beats.length }))}</p>`;
		if (top.idx === 0 && list[list.length - 1].kind === "contradiction") html += `<p class="muted">${esc(t(top.fromMarks ? "story_goal_marks" : "story_goal"))}</p>`;
		// The steps that lead to the main one in this beat (for an edge
		// assumed open, its text says it all).
		if (told.length) html += `<ul class="beat">${told.map((e, i) => `<li>${factHtml(e.list[e.j], i)}</li>`).join("")}</ul>`;
	}
	if (opened) html += `<p>${esc(stepText(step))}</p><p>⇒ ${galaxySwatch(open)}${esc(t("story_open"))}</p>`;
	else html += `<p>${top.story && folded.length ? "⇒ " : ""}${galaxySwatch(step.galaxy)}${esc(stepText(step))}</p>`;
	if (top.story) {
		html += `<p><button data-act="prev" title="${esc(t("story_prev"))}"${top.idx ? "" : " disabled"}>◀</button> ` +
			`<button data-act="next" class="primary"${top.idx + 1 < top.beats.length ? "" : " disabled"}>${esc(t("story_next"))} ▶</button></p>`;
	}
	if (premises.length) {
		// Each fact as a statement, its cells by the number they carry on the
		// board, its galaxy by its color; how it follows behind "why?".
		// Exclusions seen at a glance go in one line until shown.
		html += `<p class="muted">${esc(t("follows_from"))}</p><ol class="premises">`;
		const shown = o.showAll ? main.length : 5;
		main.slice(0, shown).forEach((e, i) => {
			html += `<li>${factHtml(e.list[e.j], told.length + i)} ${whyButton(e)}</li>`;
		});
		if (glance.length && !o.showGlance) {
			html += `<li class="glance">${esc(t("glance", { n: glance.length }))} <button data-act="glance">${esc(t("glance_show"))}</button></li>`;
		} else {
			glance.forEach((e, i) => {
				html += `<li class="glance">${factHtml(e.list[e.j], told.length + main.length + i)} ${whyButton(e)}</li>`;
			});
		}
		html += "</ol>";
		if (main.length > shown) {
			html += `<p><button data-act="all">${esc(t("show_all", { n: main.length - shown }))}</button></p>`;
		}
	}
	const isTrial = (p) => p.kind === "rule" && p.rule === "trial" && p.inner.length;
	if (isTrial(step)) {
		html += `<p><button data-act="inner">${esc(t("show_trial"))}</button></p>`;
	} else if (o.nav.length === 1) {
		// The trial deep in the chain, at hand.
		const j = list.findIndex(isTrial);
		if (j >= 0) html += `<p><button data-act="story" data-step="${j}">${esc(t("show_trial"))}</button></p>`;
	}
	if (o.nav.length > 1) html += `<p><button data-act="back">◀ ${esc(t("back"))}</button></p>`;
	return html + legend(o, step);
}

$("panel").addEventListener("click", (ev) => {
	const act = ev.target.closest("[data-act]")?.dataset.act;
	if (!act) return;
	const o = S.overlay;
	if (act === "close") closePanel();
	else if (act === "all" && o) {
		o.showAll = true;
		refreshPanel();
	} else if (act === "glance" && o) {
		o.showGlance = true;
		refreshPanel();
	} else if (["why", "inner", "story", "back", "prev", "next"].includes(act) && o && o.nav) {
		o.showAll = false;
		o.showGlance = false;
		const top = o.nav[o.nav.length - 1];
		if (act === "why") {
			const b = ev.target.closest("[data-step]");
			o.nav.push({ list: b.dataset.outer ? top.parent : top.list, idx: +b.dataset.step });
		} else if (act === "inner") {
			// From the assumption on, beat by beat.
			o.nav.push(story(current(o).step.inner, top.list));
		} else if (act === "story") {
			o.nav.push(story(top.list[+ev.target.closest("[data-step]").dataset.step].inner, top.list));
		} else if (act === "prev") top.idx = Math.max(0, top.idx - 1);
		else if (act === "next") top.idx = Math.min(top.beats.length - 1, top.idx + 1);
		else o.nav.pop();
		renderOverlay();
		refreshPanel();
	} else if (act === "hint-next") {
		nextHintLevel(o);
		renderOverlay();
		refreshPanel();
	} else if (act === "hint-apply") {
		const tg = o.hint.target;
		if (tg.type === "wall") applyChanges([{ e: tg.edge, to: 1 }], false);
		else applyChanges(paintChanges(tg.cell, tg.galaxy), false);
	} else if (act === "rollback") {
		const first = o.first;
		while (S.pos > first) undo();
	} else if (act === "tail") onTail();
	else if (act === "contra") onContra();
});

// ---------------------------------------------------------------- help

/** Shows the next level of a hint. A hint that is a trial itself explains
 * itself by the trial, told step by step: its premises alone say little. */
function nextHintLevel(o) {
	o.level++;
	const root = o.nav.length === 1 && o.nav[0].list[o.nav[0].idx];
	if (o.level === 3 && root && root.kind === "rule" && root.rule === "trial" && root.inner.length) o.nav.push(story(root.inner, o.nav[0].list));
}

function onHint() {
	if (!S.p) return;
	const o = S.overlay;
	if (o && o.type === "hint" && o.level < 3) {
		nextHintLevel(o);
		renderOverlay();
		refreshPanel();
		return;
	}
	const r = api(withMarks({ cmd: "hint" }));
	if (r.error) return setPanel(() => `<p class="error">${esc(t("err_wasm", { msg: r.error }))}</p>`);
	if (r.status === "errors") {
		S.overlay = null;
		renderOverlay();
		return setPanel(
			() => `<p>${esc(t("hint_errors"))}</p><p><button data-act="tail">${esc(t("tail"))}</button> <button data-act="contra">${esc(t("contra"))}</button></p>`,
		);
	}
	if (r.status === "done") return setPanel(() => `<p>${esc(t("hint_done"))}</p>`);
	S.overlay = { type: "hint", hint: r, level: 1, nav: explanation(r.steps) };
	renderOverlay();
	setPanel(hintPanel);
}

function hintPanel() {
	const o = S.overlay;
	if (!o || o.type !== "hint") return "";
	const h = o.hint;
	let html = `<p class="muted">${esc(t("hint_level", { level: levelName(h.difficulty) }))}</p>`;
	if (o.level === 1) {
		html += `<p>${esc(t("hint_area"))}</p><p><button data-act="hint-next">${esc(t("hint_what"))}</button></p>`;
	} else {
		// The fact, while its cell or edge is the one marked on the board.
		if (o.level === 2 || o.nav.length <= 1) html += `<p><b>${esc(t(h.target.type === "wall" ? "hint_wall" : "hint_paint"))}</b></p>`;
		if (o.level === 2) {
			html += `<p><button data-act="hint-next">${esc(t("hint_why"))}</button> <button data-act="hint-apply">${esc(t("hint_apply"))}</button></p>`;
		} else {
			html += o.nav.length ? stepsNav(o) : `<p>${esc(t("hint_search"))}</p>`;
			html += `<p><button data-act="hint-apply">${esc(t("hint_apply"))}</button></p>`;
		}
	}
	return html;
}

function onTail() {
	if (!S.p) return;
	// Wrong marks and wrong painted cells, as changes' keys.
	const wrong = [];
	S.marks.forEach((_, e) => isWrong(e) && wrong.push((ch) => ch.e === e));
	S.paint.forEach((_, c) => isWrongCell(c) && wrong.push((ch) => ch.c === c));
	if (!wrong.length) {
		S.overlay = null;
		renderOverlay();
		return setPanel(() => `<p>${esc(t("tail_none"))}</p>`);
	}
	// The move that set each wrong mark; imported marks count as before move 1.
	let first = S.pos;
	for (const is of wrong) {
		let i = S.pos - 1;
		while (i >= 0 && !S.history[i].some(is)) i--;
		first = Math.min(first, Math.max(i, 0));
	}
	const edges = new Set();
	const cells = new Set();
	for (let i = first; i < S.pos; i++) for (const ch of S.history[i]) ("e" in ch ? edges : cells).add("e" in ch ? ch.e : ch.c);
	S.marks.forEach((_, e) => isWrong(e) && !S.history.slice(0, S.pos).some((m) => m.some((ch) => ch.e === e)) && edges.add(e));
	S.overlay = { type: "tail", edges: [...edges], cells: [...cells], first };
	renderOverlay();
	setPanel(
		() =>
			`<p>${esc(t("tail_found", { first: first + 1, total: S.pos, count: S.pos - first }))}</p>` +
			(S.pos > first ? `<p><button data-act="rollback">${esc(t("tail_rollback"))}</button></p>` : ""),
	);
}

function onContra() {
	if (!S.p) return;
	busy(t("thinking"), () => {
		const r = api(withMarks({ cmd: "contradiction" }));
		if (r.error) return setPanel(() => `<p class="error">${esc(t("err_wasm", { msg: r.error }))}</p>`);
		if (r.status === "consistent") {
			S.overlay = null;
			renderOverlay();
			return setPanel(() => `<p>${esc(t("contra_none"))}</p>`);
		}
		// Told from the marks on, as a story, when it can be.
		const nav = r.story && r.story.length ? [story(r.story, r.steps, true)] : explanation(r.steps);
		S.overlay = { type: "contra", marks: r.marks, paints: r.paints, nav, difficulty: r.difficulty };
		renderOverlay();
		setPanel(() => {
			const o = S.overlay;
			if (!o || o.type !== "contra") return "";
			let html = `<p>${esc(t("contra_found", { n: o.marks.length + o.paints.length }))}</p><p class="muted">${esc(t("hint_level", { level: levelName(o.difficulty) }))}</p>`;
			html += o.nav.length ? stepsNav(o) : `<p>${esc(t("contra_search"))}</p>`;
			return html;
		});
	});
}

// ---------------------------------------------------------------- dialogs

function openDialog(id) {
	const d = $(id);
	if (d.showModal) d.showModal();
	else d.setAttribute("open", "");
}

function closeDialog(d) {
	if (d.close) d.close();
	else d.removeAttribute("open");
}

for (const d of document.querySelectorAll("dialog")) {
	d.addEventListener("click", (ev) => {
		if (ev.target.closest("[data-close]") || ev.target === d) closeDialog(d);
	});
}

function showTab(name) {
	for (const b of document.querySelectorAll("#dlg-new [data-tab]")) b.classList.toggle("on", b.dataset.tab === name);
	for (const p of document.querySelectorAll("#dlg-new [data-pane]")) p.hidden = p.dataset.pane !== name;
}

for (const b of document.querySelectorAll("#dlg-new [data-tab]")) b.addEventListener("click", () => showTab(b.dataset.tab));

$("btn-new").addEventListener("click", () => {
	showTab("gen");
	$("import-error").textContent = "";
	openDialog("dlg-new");
});

$("gen-size").addEventListener("change", () => ($("gen-custom").hidden = $("gen-size").value !== "custom"));

// The generator's settings are kept between visits.
const GEN_STORE = "galaxies.gen.v1";
const GEN_FIELDS = { "gen-size": "value", "gen-w": "value", "gen-h": "value", "gen-level": "value", "gen-holes": "checked" };

function saveGenSettings() {
	const settings = {};
	for (const [id, prop] of Object.entries(GEN_FIELDS)) settings[id] = $(id)[prop];
	try {
		localStorage.setItem(GEN_STORE, JSON.stringify(settings));
	} catch (e) {
		// Storage may be unavailable; the settings just are not kept.
	}
}

function loadGenSettings() {
	let settings = null;
	try {
		settings = JSON.parse(localStorage.getItem(GEN_STORE) || "null");
	} catch (e) {
		settings = null;
	}
	if (!settings) return;
	for (const [id, prop] of Object.entries(GEN_FIELDS)) {
		const v = settings[id];
		if (v === undefined) continue;
		// A select keeps only a value it offers.
		if (prop === "value" && $(id).tagName === "SELECT" && ![...$(id).options].some((o) => o.value === v)) continue;
		$(id)[prop] = v;
	}
	$("gen-custom").hidden = $("gen-size").value !== "custom";
}

for (const id of Object.keys(GEN_FIELDS)) {
	$(id).addEventListener("change", saveGenSettings);
	$(id).addEventListener("input", saveGenSettings);
}
$("gen-go").addEventListener("click", saveGenSettings);
loadGenSettings();

$("gen-go").addEventListener("click", () => {
	let [w, h] = $("gen-size").value.split("x").map(Number);
	if ($("gen-size").value === "custom") {
		w = Math.max(2, Math.min(30, +$("gen-w").value || 10));
		h = Math.max(2, Math.min(30, +$("gen-h").value || 10));
	}
	const difficulty = $("gen-level").value;
	closeDialog($("dlg-new"));
	busy(t("generating"), () => {
		const r = api({ cmd: "generate", width: w, height: h, difficulty, holes: $("gen-holes").checked, seed: Date.now() % 1e9 });
		if (r.error) return setPanel(() => `<p class="error">${esc(t("err_wasm", { msg: r.error }))}</p>`);
		setPuzzle(r);
		const want = { local: "easy", connectivity: "medium", advanced: "advanced", trial: "hard", search: "very_hard" }[difficulty];
		if (r.grade !== want) setPanel(() => `<p>${esc(t("gen_missed", { want: gradeName(want), got: gradeName(r.grade) }))}</p>`);
	});
});

$("import-go").addEventListener("click", () => {
	const err = loadInput($("import-text").value);
	if (err) $("import-error").textContent = t("err_load", { msg: err });
	else closeDialog($("dlg-new"));
});

$("bm-copy").addEventListener("click", () => copy(BOOKMARKLET));

$("btn-more").addEventListener("click", () => {
	$("more-info").textContent = S.p ? S.p.code : "";
	$("more-difficulty").textContent = S.p
		? t("difficulty_about", { grade: gradeName().toLowerCase() }) + (S.p.trials ? " " + t("difficulty_trials", { n: S.p.trials }) : "")
		: "";
	openDialog("dlg-more");
});

$("more-solution").addEventListener("click", () => {
	closeDialog($("dlg-more"));
	if (!confirm(t("confirm_solution"))) return;
	applyChanges(S.p.walls.map((w, e) => ({ e, to: w ? 1 : 0 })), false);
});

$("more-reset").addEventListener("click", () => {
	closeDialog($("dlg-more"));
	if (!confirm(t("confirm_reset"))) return;
	applyChanges([...S.p.walls.map((_, e) => ({ e, to: 0 })), ...Array.from(S.paint, (_, c) => ({ c, to: -1 }))], false);
});

$("more-link").addEventListener("click", () => copy(S.p.puzzlink));
$("more-code").addEventListener("click", () => copy(S.p.code));

function toast(msg) {
	const el = $("toast");
	el.textContent = msg;
	el.classList.add("show");
	clearTimeout(toast.timer);
	toast.timer = setTimeout(() => el.classList.remove("show"), 1600);
}

function copy(text) {
	const fallback = () => {
		const ta = document.createElement("textarea");
		ta.value = text;
		document.body.appendChild(ta);
		ta.select();
		try {
			document.execCommand("copy");
			toast(t("copied"));
		} catch (e) {
			prompt("", text);
		}
		ta.remove();
	};
	if (navigator.clipboard && window.isSecureContext) navigator.clipboard.writeText(text).then(() => toast(t("copied")), fallback);
	else fallback();
}

// ---------------------------------------------------------------- buttons

$("btn-undo").addEventListener("click", undo);
$("btn-redo").addEventListener("click", redo);
$("btn-hint").addEventListener("click", onHint);
$("btn-tail").addEventListener("click", onTail);
$("btn-contra").addEventListener("click", onContra);
function setTool(tool) {
	S.tool = tool;
	S.symCell = null;
	applyTexts();
	render();
	save();
}

for (const b of document.querySelectorAll("#tools [data-tool]")) b.addEventListener("click", () => setTool(b.dataset.tool));

$("brush-sym").addEventListener("change", () => {
	S.sym = $("brush-sym").checked;
	save();
});

$("btn-rules").addEventListener("click", () => openDialog("dlg-rules"));

function updateBrushBar() {
	$("brushbar").hidden = S.tool !== "brush";
	svg.classList.toggle("brush", S.tool === "brush");
	const color = S.brush !== null && S.brush >= 0;
	const sw = $("brush-color");
	sw.style.background = color ? galaxyColor(S.brush) : "transparent";
	sw.style.borderStyle = color ? "solid" : "dashed";
	$("brush-q").classList.toggle("on", S.brush === Q);
	$("brush-mirror").disabled = $("brush-outline").disabled = !color;
	$("symbar").hidden = S.tool !== "sym";
	$("brush-hint").textContent = t(S.brush === Q ? "brush_question" : color ? "brush_chosen" : "pick_color");
}

$("brush-q").addEventListener("click", () => {
	S.brush = S.brush === Q ? null : Q;
	render();
});

$("btn-lang").addEventListener("click", () => {
	S.lang = S.lang === "ru" ? "en" : "ru";
	applyTexts();
	save();
});

function applyTexts() {
	document.documentElement.lang = S.lang;
	for (const el of document.querySelectorAll("[data-t]")) el.textContent = t(el.dataset.t);
	for (const el of document.querySelectorAll("[data-t-title]")) el.title = t(el.dataset.tTitle);
	$("btn-lang").textContent = S.lang === "ru" ? "EN" : "RU";
	for (const b of document.querySelectorAll("#tools [data-tool]")) b.classList.toggle("on", b.dataset.tool === S.tool);
	$("rules-text").innerHTML = t("rules_html", { puzzle: exampleSvg(false), solution: exampleSvg(true) });
	$("brush-sym").checked = S.sym;
	if (S.p) updateBrushBar();
	$("bm-code").value = BOOKMARKLET;
	updateInfo();
	refreshPanel();
}

// ---------------------------------------------------------------- start

async function main() {
	await initWasm();
	let saved = null;
	try {
		saved = JSON.parse(localStorage.getItem(STORE) || "null");
	} catch (e) {
		saved = null;
	}
	if (saved) {
		S.lang = saved.lang || "ru";
		S.tool = ["wall", "cross", "brush", "sym"].includes(saved.tool) ? saved.tool : saved.mode === "cross" ? "cross" : "wall";
		S.sym = saved.sym !== false;
	} else if (!(navigator.language || "ru").startsWith("ru")) {
		S.lang = "en";
	}
	applyTexts();
	const fromHash = decodeURIComponent(location.hash.replace(/^#/, ""));
	if (fromHash && !loadInput(fromHash)) {
		history.replaceState(null, "", location.pathname);
	} else if (saved && saved.code && !loadInput(saved.code)) {
		S.base = (saved.base || []).filter(([e]) => !S.locked[e]);
		for (const [e, k] of S.base) S.marks[e] = k;
		// An older version could mark edges inside centers: drop those changes.
		const kept = (saved.history || []).map((m) => m.filter((ch) => !("e" in ch) || !S.locked[ch.e]));
		const pos = kept.slice(0, saved.pos || 0).filter((m) => m.length).length;
		S.history = kept.filter((m) => m.length);
		S.pos = 0;
		while (S.pos < Math.min(pos, S.history.length)) {
			for (const ch of S.history[S.pos]) setValue(ch, ch.to);
			S.pos++;
		}
		render();
		updateInfo();
	} else {
		const r = api({ cmd: "generate", width: 7, height: 7, difficulty: "connectivity", seed: Date.now() % 1e9 });
		if (!r.error) setPuzzle(r);
	}
	if (!saved) openDialog("dlg-rules");
	document.body.dataset.ready = "1";
}

main();
