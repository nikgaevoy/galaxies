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
const CS = 40;
const PAD = 8;

const S = {
	p: null, // loaded puzzle (response of "load")
	marks: null, // per edge: 0 none, 1 wall, 2 cross
	base: [], // imported marks, not in the history
	history: [], // moves: arrays of {e, from, to}
	pos: 0, // moves applied
	lang: "ru",
	mode: "wall", // what a tap places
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
			JSON.stringify({ code: S.p.code, base: S.base, history: S.history, pos: S.pos, lang: S.lang, mode: S.mode }),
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

// ---------------------------------------------------------------- puzzle

function setPuzzle(r) {
	S.p = r;
	S.marks = new Uint8Array(r.edges.length);
	S.base = r.marks || [];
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
	const level = t("level_" + S.p.difficulty);
	$("info").textContent = t("info", { w: S.p.width, h: S.p.height, level }) + (isSolved() ? " · ✓" : "");
}

function edgeIndex(a, b) {
	const w = S.p.width;
	if (a > b) [a, b] = [b, a];
	if (b === a + w) return a;
	if (b === a + 1 && b % w !== 0) return (S.p.height - 1) * w + Math.floor(a / w) * (w - 1) + (a % w);
	return -1;
}

function isSolved() {
	return S.p.walls.every((wall, e) => (wall ? S.marks[e] === 1 : S.marks[e] !== 1));
}

function isWrong(e) {
	return (S.marks[e] === 1 && !S.p.walls[e]) || (S.marks[e] === 2 && S.p.walls[e]);
}

// ---------------------------------------------------------------- moves

function applyChanges(changes, extendLast) {
	const real = changes.filter((c) => S.marks[c.e] !== c.to).map((c) => ({ e: c.e, from: S.marks[c.e], to: c.to }));
	if (!real.length) return;
	if (extendLast && S.pos > 0 && S.pos === S.history.length) {
		S.history[S.pos - 1].push(...real);
	} else {
		S.history.length = S.pos;
		S.history.push(real);
		S.pos++;
	}
	for (const c of real) S.marks[c.e] = c.to;
	afterChange();
}

function undo() {
	if (S.pos === 0) return;
	S.pos--;
	for (const c of [...S.history[S.pos]].reverse()) S.marks[c.e] = c.from;
	afterChange();
}

function redo() {
	if (S.pos >= S.history.length) return;
	for (const c of S.history[S.pos]) S.marks[c.e] = c.to;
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

function buildBoard() {
	const { width: w, height: h } = S.p;
	const W = w * CS + 2 * PAD;
	const H = h * CS + 2 * PAD;
	svg.setAttribute("viewBox", `0 0 ${W} ${H}`);
	let grid = "";
	for (let r = 1; r < h; r++) grid += `M${PAD} ${PAD + r * CS}H${PAD + w * CS}`;
	for (let c = 1; c < w; c++) grid += `M${PAD + c * CS} ${PAD}V${PAD + h * CS}`;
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
		`<g id="g-fill">${cells}</g><path class="grid" d="${grid}"/><g id="g-over-cells"></g>` +
		`<g id="g-marks"></g><rect class="border" x="${PAD}" y="${PAD}" width="${w * CS}" height="${h * CS}"/>` +
		`<g id="g-over-edges"></g><g id="g-centers">${centers}</g><g id="g-rings"></g>`;
}

/** Colors of completed galaxies: closed symmetric regions with one center. */
function galaxyFills() {
	const n = S.p.width * S.p.height;
	const parent = Array.from({ length: n }, (_, i) => i);
	const find = (x) => (parent[x] === x ? x : (parent[x] = find(parent[x])));
	S.p.edges.forEach(([a, b], e) => {
		if (S.marks[e] !== 1) parent[find(a)] = find(b);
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

function galaxyColor(k) {
	return `hsl(${(k * 137.508) % 360} 65% 62%)`;
}

function render() {
	if (!S.p) return;
	const owner = galaxyFills();
	const rects = $("g-fill").children;
	for (let c = 0; c < rects.length; c++) {
		rects[c].style.fill = owner[c] >= 0 ? galaxyColor(owner[c]) : "transparent";
		rects[c].style.fillOpacity = owner[c] >= 0 ? 0.42 : 0;
	}
	let marks = "";
	S.marks.forEach((k, e) => {
		if (!k) return;
		const [x1, y1, x2, y2] = edgeLine(e);
		if (k === 1) marks += `<line class="wall" x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}"/>`;
		else {
			const mx = (x1 + x2) / 2;
			const my = (y1 + y2) / 2;
			const d = CS * 0.09;
			marks += `<path class="cross" d="M${mx - d} ${my - d}L${mx + d} ${my + d}M${mx + d} ${my - d}L${mx - d} ${my + d}"/>`;
		}
	});
	$("g-marks").innerHTML = marks;
	renderOverlay();
	$("btn-undo").disabled = S.pos === 0;
	$("btn-redo").disabled = S.pos >= S.history.length;
}

function cellRect(c, color) {
	const [r, cc] = cellRC(c);
	return `<rect x="${PAD + cc * CS}" y="${PAD + r * CS}" width="${CS}" height="${CS}" style="fill:${color}"/>`;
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
		if (o.level >= 2) {
			edges += h.kind === 1 ? edgeMark(h.edge, css("--hint-edge"), true) : crossMark(h.edge, css("--hint-edge"));
		}
		if (o.level >= 3 && o.nav.length) ({ cells, edges, rings } = stepOverlay(o, cells, edges, rings));
	} else if (o && o.type === "tail") {
		for (const e of o.edges) edges += edgeMark(e, css("--tail"), false, 9);
	} else if (o && o.type === "contra") {
		for (const e of o.marks) edges += edgeMark(e, css("--contra"), false, 9);
		if (o.nav.length) ({ cells, edges, rings } = stepOverlay(o, cells, edges, rings));
	} else if (o && o.type === "solution") {
		S.p.walls.forEach((w, e) => w && S.marks[e] !== 1 && (edges += edgeMark(e, css("--accent"), true, 4)));
	}
	$("g-over-cells").innerHTML = cells;
	$("g-over-edges").innerHTML = edges;
	$("g-rings").innerHTML = rings;
}

function current(o) {
	const top = o.nav[o.nav.length - 1];
	return { list: top.list, step: top.list[top.idx] };
}

function badge(i) {
	return `<span class="badge">${i + 1}</span>`;
}

function stepOverlay(o, cells, edges, rings) {
	const { list, step: s } = current(o);
	for (const c of s.premise_cells) cells += cellRect(c, css("--premise"));
	for (const c of s.cells) cells += cellRect(c, s.kind === "contradiction" ? "rgba(224,49,49,.45)" : css("--concl"));
	for (const e of s.marks) edges += edgeMark(e, css("--used-mark"), false, 8);
	if (s.galaxy !== null && s.galaxy !== undefined) {
		const [x, y] = centerXY(s.galaxy);
		rings += `<circle class="ring" cx="${x}" cy="${y}" r="${CS * 0.32}"/>`;
	}
	// Number the facts this step follows from at their cells (one number per cell).
	const numbered = new Set();
	s.premise_steps.forEach((j, i) => {
		const p = list[j];
		if (!p || !p.cells.length) return;
		for (const c of p.cells) cells += cellRect(c, css("--premise"));
		if (numbered.has(p.cells[0])) return;
		numbered.add(p.cells[0]);
		const [r, cc] = cellRC(p.cells[0]);
		const x = PAD + (cc + 0.5) * CS;
		const y = PAD + (r + 0.5) * CS;
		rings += `<circle cx="${x}" cy="${y}" r="${CS * 0.22}" style="fill:#fff;stroke:${css("--accent")};stroke-width:2"/>` +
			`<text x="${x}" y="${y + CS * 0.09}" text-anchor="middle" style="font:bold ${CS * 0.26}px sans-serif;fill:${css("--accent")}">${i + 1}</text>`;
	});
	return { cells, edges, rings };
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
	return best ? best[1] : -1;
}

svg.addEventListener("pointerdown", (ev) => {
	if (!S.p) return;
	if (ev.pointerType !== "mouse") {
		// Touch: a short tap toggles; moving or pinching is left to the browser.
		S.tap = { x: ev.clientX, y: ev.clientY, id: ev.pointerId };
		return;
	}
	const { x, y } = toBoard(ev);
	const e = edgeAt(x, y, 0.3);
	if (e < 0) return;
	ev.preventDefault();
	const kind = ev.button === 2 || ev.shiftKey ? 2 : 1;
	const value = S.marks[e] === kind ? 0 : kind;
	S.drag = { value, last: e, id: ev.pointerId };
	try {
		svg.setPointerCapture(ev.pointerId);
	} catch (err) {
		/* not supported: dragging still works inside the board */
	}
	applyChanges([{ e, to: value }], false);
});

svg.addEventListener("pointermove", (ev) => {
	if (!S.drag || ev.pointerId !== S.drag.id) return;
	const { x, y } = toBoard(ev);
	const e = edgeAt(x, y, 0.25);
	if (e < 0 || e === S.drag.last) return;
	S.drag.last = e;
	applyChanges([{ e, to: S.drag.value }], true);
});

svg.addEventListener("pointerup", (ev) => {
	S.drag = null;
	const tap = S.tap;
	S.tap = null;
	if (!tap || tap.id !== ev.pointerId || Math.hypot(ev.clientX - tap.x, ev.clientY - tap.y) > 12) return;
	const { x, y } = toBoard(ev);
	const e = edgeAt(x, y, 0.5);
	if (e < 0) return;
	const kind = S.mode === "cross" ? 2 : 1;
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
});

// ---------------------------------------------------------------- panel

function setPanel(fn) {
	S.panel = fn;
	$("panel").innerHTML = fn ? fn() : "";
}

function refreshPanel() {
	$("panel").innerHTML = S.panel ? S.panel() : "";
}

function busy(msg, fn) {
	setPanel(() => `<p class="muted">${esc(msg)}</p>`);
	setTimeout(fn, 30);
}

function levelName(d) {
	return t("level_name_" + d);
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
			if (s.rule === "trial") return t(s.positive ? "r_trial_in" : "r_trial");
			if (s.rule === "nowall" && !s.premise_cells.length) return t("r_nowall_geom");
			if (s.rule === "symmetry" && isOtherCenterCell(s.premise_cells[0], s.galaxy)) return t("r_symmetry_center");
			return t("r_" + s.rule);
		case "only":
			return t(s.premise_steps.length ? "r_only" : "r_only_geom");
		case "edge":
			return t(s.rule === "wall" ? "r_edge_wall" : "r_edge_nowall");
		default:
			return t("r_contradiction");
	}
}

function legend() {
	const sw = (c) => `<span class="swatch" style="background:${c}"></span>`;
	const lab = S.lang === "ru" ? ["вывод", "из чего следует", "ваши отметки", "центр"] : ["conclusion", "follows from", "your marks", "center"];
	return `<p class="muted">${sw(css("--concl"))}${lab[0]} &nbsp;${sw(css("--premise"))}${lab[1]} &nbsp;${sw(css("--used-mark"))}${lab[2]} &nbsp;${sw(css("--accent"))}${lab[3]}</p>`;
}

function stepsNav(o) {
	const { list, step } = current(o);
	let html = `<p>${esc(stepText(step))}</p>`;
	if (step.premise_steps.length) {
		html += `<p class="muted">${esc(t("follows_from"))}</p><ol class="premises">`;
		const shown = o.showAll ? step.premise_steps.length : 5;
		step.premise_steps.slice(0, shown).forEach((j, i) => {
			const p = list[j];
			html += `<li>${badge(i)} ${esc(stepText(p))} <button data-act="why" data-step="${j}">${esc(t("why"))}</button></li>`;
		});
		html += "</ol>";
		if (step.premise_steps.length > shown) {
			html += `<p><button data-act="all">${esc(t("show_all", { n: step.premise_steps.length - shown }))}</button></p>`;
		}
	}
	if (step.kind === "rule" && step.rule === "trial" && step.inner.length) {
		html += `<p><button data-act="inner">${esc(t("show_trial"))}</button></p>`;
	}
	if (o.nav.length > 1) html += `<p><button data-act="back">◀ ${esc(t("back"))}</button></p>`;
	return html + legend();
}

$("panel").addEventListener("click", (ev) => {
	const act = ev.target.closest("[data-act]")?.dataset.act;
	if (!act) return;
	const o = S.overlay;
	if (act === "all" && o) {
		o.showAll = true;
		refreshPanel();
	} else if (["why", "inner", "back"].includes(act) && o && o.nav) {
		o.showAll = false;
		const top = o.nav[o.nav.length - 1];
		if (act === "why") o.nav.push({ list: top.list, idx: +ev.target.closest("[data-step]").dataset.step });
		else if (act === "inner") {
			const inner = top.list[top.idx].inner;
			o.nav.push({ list: inner, idx: inner.length - 1 });
		} else o.nav.pop();
		renderOverlay();
		refreshPanel();
	} else if (act === "hint-next") {
		o.level++;
		renderOverlay();
		refreshPanel();
	} else if (act === "hint-apply") {
		const h = o.hint;
		applyChanges([{ e: h.edge, to: h.kind }], false);
	} else if (act === "rollback") {
		const first = o.first;
		while (S.pos > first) undo();
	} else if (act === "tail") onTail();
	else if (act === "contra") onContra();
});

// ---------------------------------------------------------------- help

function onHint() {
	if (!S.p) return;
	const o = S.overlay;
	if (o && o.type === "hint" && o.level < 3) {
		o.level++;
		renderOverlay();
		refreshPanel();
		return;
	}
	const r = api({ cmd: "hint", marks: currentMarks() });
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
		html += `<p><b>${esc(t(h.kind === 1 ? "hint_wall" : "hint_nowall"))}</b></p>`;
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
	const wrong = [];
	S.marks.forEach((_, e) => isWrong(e) && wrong.push(e));
	if (!wrong.length) {
		S.overlay = null;
		renderOverlay();
		return setPanel(() => `<p>${esc(t("tail_none"))}</p>`);
	}
	// The move that set each wrong mark; imported marks count as before move 1.
	let first = S.pos;
	for (const e of wrong) {
		let i = S.pos - 1;
		while (i >= 0 && !S.history[i].some((c) => c.e === e)) i--;
		first = Math.min(first, Math.max(i, 0));
	}
	const edges = new Set();
	for (let i = first; i < S.pos; i++) for (const c of S.history[i]) edges.add(c.e);
	for (const e of wrong) if (![...S.history.slice(0, S.pos)].some((m) => m.some((c) => c.e === e))) edges.add(e);
	S.overlay = { type: "tail", edges: [...edges], first };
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
		const r = api({ cmd: "contradiction", marks: currentMarks() });
		if (r.error) return setPanel(() => `<p class="error">${esc(t("err_wasm", { msg: r.error }))}</p>`);
		if (r.status === "consistent") {
			S.overlay = null;
			renderOverlay();
			return setPanel(() => `<p>${esc(t("contra_none"))}</p>`);
		}
		S.overlay = { type: "contra", marks: r.marks, nav: explanation(r.steps), difficulty: r.difficulty };
		renderOverlay();
		setPanel(() => {
			const o = S.overlay;
			if (!o || o.type !== "contra") return "";
			let html = `<p>${esc(t("contra_found", { n: o.marks.length }))}</p><p class="muted">${esc(t("hint_level", { level: levelName(o.difficulty) }))}</p>`;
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

$("gen-go").addEventListener("click", () => {
	let [w, h] = $("gen-size").value.split("x").map(Number);
	if ($("gen-size").value === "custom") {
		w = Math.max(2, Math.min(30, +$("gen-w").value || 10));
		h = Math.max(2, Math.min(30, +$("gen-h").value || 10));
	}
	const difficulty = $("gen-level").value;
	closeDialog($("dlg-new"));
	busy(t("generating"), () => {
		const r = api({ cmd: "generate", width: w, height: h, difficulty, seed: Date.now() % 1e9 });
		if (r.error) return setPanel(() => `<p class="error">${esc(t("err_wasm", { msg: r.error }))}</p>`);
		setPuzzle(r);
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
	applyChanges(S.p.walls.map((_, e) => ({ e, to: 0 })), false);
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
$("btn-mode").addEventListener("click", () => {
	S.mode = S.mode === "wall" ? "cross" : "wall";
	applyTexts();
	save();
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
	$("btn-mode").textContent = t(S.mode === "wall" ? "mode_wall" : "mode_cross");
	$("btn-mode").classList.toggle("on", S.mode === "cross");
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
		S.mode = saved.mode || "wall";
	} else if (!(navigator.language || "ru").startsWith("ru")) {
		S.lang = "en";
	}
	applyTexts();
	const fromHash = decodeURIComponent(location.hash.replace(/^#/, ""));
	if (fromHash && !loadInput(fromHash)) {
		history.replaceState(null, "", location.pathname);
	} else if (saved && saved.code && !loadInput(saved.code)) {
		S.base = saved.base || [];
		for (const [e, k] of S.base) S.marks[e] = k;
		S.history = saved.history || [];
		S.pos = 0;
		while (S.pos < Math.min(saved.pos || 0, S.history.length)) {
			for (const c of S.history[S.pos]) S.marks[c.e] = c.to;
			S.pos++;
		}
		render();
		updateInfo();
	} else {
		const r = api({ cmd: "generate", width: 7, height: 7, difficulty: "connectivity", seed: Date.now() % 1e9 });
		if (!r.error) setPuzzle(r);
	}
	document.body.dataset.ready = "1";
}

main();
