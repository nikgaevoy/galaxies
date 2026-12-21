// UI test of dist/galaxies.html with headless Chromium.
// Usage: node tools/browser/test_ui.js [OUTDIR]   (screenshots go to OUTDIR)
const { chromium, devices } = require("playwright");
const path = require("path");
const fs = require("fs");

const page_url = "file://" + path.resolve(__dirname, "../../dist/galaxies.html");
const out = process.argv[2] || "/tmp/galaxies-ui";
fs.mkdirSync(out, { recursive: true });

let failures = 0;
function check(cond, what) {
	console.log((cond ? "ok   " : "FAIL ") + what);
	if (!cond) failures++;
}

async function edgePoint(page, e) {
	// Screen point of the middle of edge e.
	return page.evaluate((e) => {
		const [x1, y1, x2, y2] = edgeLine(e);
		const pt = svg.createSVGPoint();
		pt.x = (x1 + x2) / 2;
		pt.y = (y1 + y2) / 2;
		const p = pt.matrixTransform(svg.getScreenCTM());
		return { x: p.x, y: p.y };
	}, e);
}

async function run(browser, name, contextOptions, scale) {
	const context = await browser.newContext({ ...contextOptions, deviceScaleFactor: scale });
	const page = await context.newPage();
	const errors = [];
	page.on("pageerror", (e) => errors.push(String(e)));
	page.on("console", (m) => m.type() === "error" && errors.push(m.text()));
	page.on("dialog", (d) => d.accept());
	await page.goto(page_url + "#" + encodeURIComponent("cdcntdwd 5 5"));
	await page.waitForSelector("body[data-ready='1']", { timeout: 20000 });
	// The rules open on the first visit; close them.
	const rulesOpen = await page.evaluate(() => $("dlg-rules").open);
	await page.evaluate(() => document.querySelectorAll("dialog[open]").forEach((d) => d.close()));
	const touch = !!contextOptions.hasTouch;
	const click = async (e, opts) => {
		const p = await edgePoint(page, e);
		if (touch) await page.touchscreen.tap(p.x, p.y);
		else await page.mouse.click(p.x, p.y, opts);
	};

	check(rulesOpen, `${name}: the rules open on the first visit`);
	check((await page.locator("#board circle.center").count()) === 8, `${name}: 8 centers drawn`);
	const walls = await page.evaluate(() => S.p.walls);
	const lockedEdges = await page.evaluate(() => Array.from(S.locked));
	const wallEdge = walls.findIndex((w, e) => w && !lockedEdges[e]);
	const openEdge = walls.findIndex((w, e) => !w && !lockedEdges[e]);

	check(!(await page.locator("#brushbar").isVisible()), `${name}: brush bar hidden with the line tool`);

	// Place a wall by clicking, then undo it.
	await click(wallEdge);
	check((await page.evaluate((e) => S.marks[e], wallEdge)) === 1, `${name}: click places a wall`);
	await page.click("#btn-undo");
	check((await page.evaluate((e) => S.marks[e], wallEdge)) === 0, `${name}: undo removes it`);

	// Cross: right click on desktop, mode button on touch.
	if (touch) {
		await page.click("[data-tool='cross']");
		await click(openEdge);
		await page.click("[data-tool='wall']");
	} else {
		await click(openEdge, { button: "right" });
	}
	check((await page.evaluate((e) => S.marks[e], openEdge)) === 2, `${name}: cross placed`);

	// Hint: three levels.
	await page.click("#btn-hint");
	check((await page.locator("#g-over-cells rect").count()) > 0, `${name}: hint level 1 highlights an area`);
	await page.screenshot({ path: `${out}/${name}-hint1.png` });
	await page.click("#btn-hint");
	check((await page.locator("#g-over-edges *, #g-over-cells rect").count()) > 0, `${name}: hint level 2 shows the target`);
	await page.click("#btn-hint");
	check((await page.locator("#panel").innerText()).length > 20, `${name}: hint level 3 explains`);
	await page.screenshot({ path: `${out}/${name}-hint3.png` });
	// The hint can be hidden, by its button or by Esc, with its marks.
	await page.click("#panel [data-act='close']");
	const hidden = () => page.evaluate(() => S.overlay === null && !$("panel").innerHTML && !$("g-over-cells").innerHTML && !$("g-over-edges").innerHTML);
	check(await hidden(), `${name}: the hint hides with its button`);
	await page.click("#btn-hint");
	await page.keyboard.press("Escape");
	check(await hidden(), `${name}: and with Esc`);
	for (let l = 0; l < 3; l++) await page.click("#btn-hint");
	const hint = await page.evaluate(() => S.overlay.hint);
	await page.click("#panel [data-act='hint-apply']");
	const applied = await page.evaluate((h) => (h.target.type === "wall" ? S.marks[h.target.edge] === 1 : S.paint[h.target.cell] === h.target.galaxy), hint);
	check(applied, `${name}: applying the hint places it (${hint.target.type})`);
	const kinds = await page.evaluate(() => {
		// No hint suggests a cross, and no hint is about a cell the player already sees.
		const seen = new Set();
		const marks = currentMarks();
		for (let i = 0; i < 40; i++) {
			const h = api({ cmd: "hint", marks, paints: [] });
			if (h.status !== "hint") break;
			seen.add(h.target.type);
			if (h.target.type === "paint" && S.centerOf[h.target.cell] === h.target.galaxy) return "center";
			if (h.target.type === "wall") marks.push([h.target.edge, 1]);
			else break;
		}
		return [...seen].join(",");
	});
	check(kinds !== "center" && !kinds.includes("cross"), `${name}: hints are walls or paints, never visible cells (${kinds})`);
	// Take hints until one follows from earlier facts, and open one of them.
	let why = 0;
	for (let i = 0; i < 25 && !why; i++) {
		for (let l = 0; l < 3; l++) await page.click("#btn-hint");
		why = await page.locator("#panel [data-act='why']").count();
		if (!why) await page.click("#panel [data-act='hint-apply']");
	}
	check(why >= 1, `${name}: a hint lists the facts it follows from`);
	await page.screenshot({ path: `${out}/${name}-hint3-tree.png` });
	await page.click("#panel [data-act='why']");
	check((await page.evaluate(() => S.overlay.nav.length)) === 2, `${name}: "why" opens a premise`);
	await page.screenshot({ path: `${out}/${name}-hint3-why.png` });
	await page.click("#panel [data-act='back']");
	check((await page.evaluate(() => S.overlay.nav.length)) === 1, `${name}: "back" returns`);
	// Undo the hints taken in the loop.
	while (await page.evaluate(() => S.pos > 2)) await page.click("#btn-undo");

	// A wrong mark, then more marks: the tail starts at the wrong one.
	const markedNow = await page.evaluate(() => Array.from(S.marks));
	const S_marked = (e) => markedNow[e] !== 0;
	const hintEdge = hint.target.type === "wall" ? hint.target.edge : -1;
	const wrongEdge = walls.findIndex((w, e) => !w && !lockedEdges[e] && e !== openEdge && e !== hintEdge && !S_marked(e));
	await click(wrongEdge);
	const rightEdges = walls.map((w, e) => (w && e !== hintEdge && !S_marked(e) ? e : -1)).filter((e) => e >= 0).slice(0, 3);
	for (const e of rightEdges) await click(e);
	await page.click("#btn-tail");
	const tail = await page.evaluate(() => S.overlay && S.overlay.type === "tail" && S.overlay.edges.length);
	check(tail === 1 + rightEdges.length, `${name}: tail has the wrong move and the ${rightEdges.length} after it (got ${tail})`);
	await page.screenshot({ path: `${out}/${name}-tail.png` });

	await page.click("#btn-contra");
	await page.waitForFunction(() => S.overlay && S.overlay.type === "contra", null, { timeout: 10000 });
	const contra = await page.evaluate(() => S.overlay.marks.map(([e]) => e));
	check(contra.length >= 1 && contra.includes(await page.evaluate(() => 0) + wrongEdge), `${name}: contradiction includes the wrong mark (${contra})`);
	// Told from the marks on: the first beat is the player's mark.
	const contraStory = await page.evaluate(() => {
		const top = S.overlay.nav[S.overlay.nav.length - 1];
		return { story: !!top.story, first: top.story ? top.beats[0].steps.some((j) => top.list[j].mark) : false, text: $("panel").innerText };
	});
	check(contraStory.story && contraStory.first && /(Ваша отметка|Your mark)/.test(contraStory.text), `${name}: the contradiction is told from the player's mark on`);
	await page.screenshot({ path: `${out}/${name}-contra.png` });

	// Hint with errors says so.
	await page.click("#btn-hint");
	check((await page.locator("#panel [data-act='tail']").count()) === 1, `${name}: hint asks to fix errors first`);

	// Roll back via the tail.
	await page.click("#btn-tail");
	await page.click("#panel [data-act='rollback']");
	check(!(await page.evaluate((e) => S.marks[e], wrongEdge)), `${name}: rollback removes the wrong mark`);

	// Solve with the solution, win message.
	await page.click("#btn-more");
	await page.click("#more-solution");
	check((await page.evaluate(() => isSolved())), `${name}: solution solves`);
	check((await page.locator("#panel").innerText()).includes("🎉"), `${name}: win message`);
	await page.screenshot({ path: `${out}/${name}-solved.png` });

	// Brush: pick a color at a center, paint a cell and its mirror, see crosses.
	await page.click("#btn-more");
	await page.click("#more-reset");
	await page.click("[data-tool='brush']");
	check(await page.locator("#brushbar").isVisible(), `${name}: brush bar shown`);
	const plan = await page.evaluate(() => {
		// A galaxy with a non-center cell whose mirror is another cell.
		for (let c = 0; c < S.p.owner.length; c++) {
			const k = S.p.owner[c];
			const m = mirrorCell(c, k);
			if (S.centerOf[c] < 0 && m >= 0 && m !== c) return { k, c, m };
		}
		return null;
	});
	const pointOf = (what) =>
		page.evaluate((w) => {
			const [x, y] = w.center !== undefined ? centerXY(w.center) : [PAD + ((w.cell % S.p.width) + 0.5) * CS, PAD + (Math.floor(w.cell / S.p.width) + 0.5) * CS];
			const pt = svg.createSVGPoint();
			pt.x = x;
			pt.y = y;
			const p = pt.matrixTransform(svg.getScreenCTM());
			return { x: p.x, y: p.y };
		}, what);
	const tapAt = async (pt) => (touch ? page.touchscreen.tap(pt.x, pt.y) : page.mouse.click(pt.x, pt.y));
	await tapAt(await pointOf({ center: plan.k }));
	check((await page.evaluate(() => S.brush)) === plan.k, `${name}: tapping a center picks its color`);
	await tapAt(await pointOf({ cell: plan.c }));
	const painted = await page.evaluate((pl) => [S.paint[pl.c], S.paint[pl.m]], plan);
	check(painted[0] === plan.k && painted[1] === plan.k, `${name}: painting also paints the mirror cell (${painted})`);
	check((await page.locator("#board .cross").count()) === 0, `${name}: no crosses drawn by painting`);
	await page.screenshot({ path: `${out}/${name}-brush.png` });
	// A wrong paint shows up in the tail and the contradiction.
	const wrongPaint = await page.evaluate(() => {
		for (let c = 0; c < S.p.owner.length; c++) {
			if (S.paint[c] >= 0 || S.centerOf[c] >= 0) continue;
			for (let k = 0; k < S.p.centers.length; k++) if (k !== S.p.owner[c] && mirrorCell(c, k) >= 0) return { c, k };
		}
		return null;
	});
	await tapAt(await pointOf({ center: wrongPaint.k }));
	await page.click("#brush-sym");
	await tapAt(await pointOf({ cell: wrongPaint.c }));
	check((await page.evaluate((w) => S.paint[w.c] === w.k, wrongPaint)), `${name}: wrong paint placed`);
	await page.click("#btn-tail");
	check((await page.evaluate((w) => S.overlay && S.overlay.cells.includes(w.c), wrongPaint)), `${name}: the tail shows the wrong paint`);
	await page.click("#btn-contra");
	await page.waitForFunction(() => S.overlay && S.overlay.type === "contra", null, { timeout: 10000 });
	check((await page.evaluate((w) => S.overlay.paints.some(([c]) => c === w.c), wrongPaint)), `${name}: the contradiction includes the wrong paint`);
	await page.screenshot({ path: `${out}/${name}-brush-contra.png` });
	await page.click("#brush-sym");
	await page.click("[data-tool='wall']");
	await page.click("#btn-more");
	await page.click("#more-solution");

	// Language switch.
	const before = await page.locator("#btn-hint").innerText();
	await page.click("#btn-lang");
	const after = await page.locator("#btn-hint").innerText();
	check(["Hint", "Подсказка"].includes(after) && after !== before, `${name}: language switch (${before} -> ${after})`);
	await page.click("#btn-lang");

	// Generate a puzzle.
	await page.click("#btn-new");
	await page.selectOption("#gen-size", "10x10");
	await page.click("#gen-go");
	await page.waitForFunction(() => S.p && S.p.width === 10, null, { timeout: 30000 });
	check(true, `${name}: generated 10x10`);
	await page.screenshot({ path: `${out}/${name}-generated.png` });

	// Import a code with progress.
	await page.click("#btn-new");
	await page.click("[data-tab='import']");
	await page.fill("#import-text", "galaxies:5:5:cdcntdwd:01");
	await page.click("#import-go");
	check((await page.evaluate(() => S.p.width === 5 && S.marks[1] === 1 && S.marks[0] === 0)), `${name}: import with progress`);

	// Reload keeps the state.
	await page.reload();
	await page.waitForSelector("body[data-ready='1']");
	check((await page.evaluate(() => S.p.width === 5 && S.marks[1] === 1 && S.marks[0] === 0)), `${name}: state survives reload`);

	// A 30x30 puzzle: hint speed.
	const monthly = fs.readFileSync(path.resolve(__dirname, "../../samples.txt"), "utf8").split("\n").find((l) => l.startsWith("monthly"));
	await page.evaluate((m) => loadInput(m), monthly);
	const t0 = Date.now();
	await page.click("#btn-hint");
	await page.waitForFunction(() => S.overlay && S.overlay.type === "hint");
	console.log(`     ${name}: 30x30 hint in ${Date.now() - t0} ms`);
	await page.screenshot({ path: `${out}/${name}-30x30.png` });

	// A site puzzle played by hints up to a cut-off: the galaxy's imagined
	// cells dashed, the cell cut off outlined in red.
	const cutHint = await page.evaluate(() => {
		setPuzzle(api({ cmd: "load", input: "bhzdnzqwkznzgzihzokomcri 10 10" }));
		for (let i = 0; i < 300; i++) {
			const h = api(withMarks({ cmd: "hint" }));
			if (h.status !== "hint") return null;
			if (h.difficulty === "advanced") return { info: $("info").textContent };
			const tg = h.target;
			if (tg.type === "wall") applyChanges([{ e: tg.edge, to: 1 }], false);
			else applyChanges(paintChanges(tg.cell, tg.galaxy), false);
		}
		return null;
	});
	check(cutHint !== null && /Продвинутый|Advanced/.test(cutHint.info), `${name}: a hint is a cut-off, the puzzle advanced (${JSON.stringify(cutHint)})`);
	for (let l = 0; l < 3; l++) await page.click("#btn-hint");
	const cut = await page.evaluate(() => {
		// The cut-off step itself (the last step, or a premise on the way).
		const o = S.overlay;
		const list = o.nav[0].list;
		const j = list.findIndex((s) => s.rule === "cutoff");
		if (j < 0) return null;
		// The facts the hint follows from (exclusions seen at a glance shown
		// too), each by its number, the same on the board.
		o.showGlance = true;
		renderOverlay();
		refreshPanel();
		const numbers = [...document.querySelectorAll("#panel ol.premises .badge")].map((b) => b.textContent);
		const onBoard = [...document.querySelectorAll("#g-rings text")].map((x) => x.textContent);
		o.nav.push({ list, idx: j });
		renderOverlay();
		refreshPanel();
		return {
			numbers,
			onBoard,
			text: document.querySelector("#panel").innerText,
			taken: list[j].taken.length,
			imagined: document.querySelectorAll("#g-over-cells rect[style*='dasharray']").length,
			cut: document.querySelectorAll(`#g-rings rect[style*='${css("--tail")}']`).length,
		};
	});
	check(cut && /(красным крестом|red cross)/.test(cut.text) && cut.imagined === cut.taken && cut.cut === 1, `${name}: the cut-off is told and drawn (${JSON.stringify(cut && { taken: cut.taken, imagined: cut.imagined, cut: cut.cut })})`);
	check(cut && cut.numbers.length > 0 && cut.numbers.every((n) => cut.onBoard.some((b) => b.split(",").includes(n))), `${name}: each fact listed has its number on the board (${JSON.stringify(cut && [cut.numbers, cut.onBoard])})`);
	await page.screenshot({ path: `${out}/${name}-cutoff.png` });
	await page.evaluate(() => { S.overlay = null; renderOverlay(); });

	// A generated puzzle that needs trials, played by hints up to one that
	// needs a trial: the trial is told step by step, from the assumption to
	// the contradiction.
	const trialHint = await page.evaluate(() => {
		setPuzzle(api({ cmd: "load", input: "kzqucimzvfzjzfvnheczzbkeh 10 10" }));
		for (let i = 0; i < 300; i++) {
			const t0 = performance.now();
			const h = api(withMarks({ cmd: "hint" }));
			if (h.status !== "hint") return null;
			if (h.difficulty === "trial") return { ms: Math.round(performance.now() - t0) };
			const tg = h.target;
			if (tg.type === "wall") applyChanges([{ e: tg.edge, to: 1 }], false);
			else applyChanges(paintChanges(tg.cell, tg.galaxy), false);
		}
		return null;
	});
	check(trialHint !== null, `${name}: a hint needs a trial (${JSON.stringify(trialHint)})`);
	for (let l = 0; l < 3; l++) await page.click("#btn-hint");
	// A hint that is a trial opens as the story at once; else, by the button.
	if (!(await page.evaluate(() => !!S.overlay.nav[S.overlay.nav.length - 1].story))) {
		await page.locator("#panel [data-act='story'], #panel [data-act='inner']").first().click();
	}
	const story = () =>
		page.evaluate(() => {
			const top = S.overlay.nav[S.overlay.nav.length - 1];
			const { step } = current(S.overlay);
			return {
				story: !!top.story,
				idx: top.idx,
				n: top.beats.length,
				steps: top.list.length,
				kind: step.kind,
				rule: step.rule,
				text: document.querySelector("#panel").innerText,
				imagined: document.querySelectorAll("#g-over-cells rect[style*='dasharray'], #g-over-edges line[style*='dasharray']").length,
				goal: document.querySelectorAll(`#g-over-cells rect[style*='${css("--tail")}']`).length,
			};
		});
	let st = await story();
	const first = await page.evaluate(() => {
		const top = S.overlay.nav[S.overlay.nav.length - 1];
		return top.beats[0].steps.some((j) => top.list[j].rule === "assumption");
	});
	check(st.story && st.idx === 0 && first, `${name}: the trial starts with the assumption (${st.idx + 1} of ${st.n})`);
	check(st.n <= st.steps && st.goal > 0, `${name}: told in beats (${st.n} for ${st.steps} steps), the contradiction's cell outlined from the start`);
	check(/(Шаг|Step) 1 (из|of) \d+/.test(st.text), `${name}: the step counter shows`);
	await page.click("#panel [data-act='next']");
	st = await story();
	check(st.idx === 1 && st.imagined > 0, `${name}: "next" goes on, the assumption stays on the board (${st.imagined})`);
	await page.click("#panel [data-act='prev']");
	check((await story()).idx === 0, `${name}: "previous" goes back`);
	while (!(await page.locator("#panel [data-act='next']").isDisabled())) await page.click("#panel [data-act='next']");
	st = await story();
	check(st.idx === st.n - 1 && st.kind === "contradiction", `${name}: the last step is the contradiction`);
	await page.screenshot({ path: `${out}/${name}-trial-story.png` });

	// An edge assumed open: the first beat says both cells are in the one
	// galaxy they can share.
	const opening = await page.evaluate(() => {
		const step = (o) => ({ kind: "rule", rule: "", positive: false, edges: [], cells: [], premise_steps: [], galaxy: null, inner: [], ...o });
		const list = [
			step({ rule: "assumption", positive: true, edges: [5], cells: [1, 2] }),
			step({ rule: "nowall", cells: [2], premise_steps: [0], galaxy: 3 }),
			step({ kind: "only", cells: [2], premise_steps: [1], galaxy: 4 }),
			step({ kind: "only", cells: [1], premise_steps: [0], galaxy: 4 }),
			step({ rule: "mirror_in", positive: true, cells: [9], premise_steps: [2], galaxy: 4 }),
			step({ kind: "contradiction", cells: [9], premise_steps: [3, 4] }),
		];
		const beats = beatsOf(list);
		return { open: beats[0].open, first: beats[0].steps, n: beats.length };
	});
	check(opening.open === 4 && [0, 1, 2, 3].every((j) => opening.first.includes(j)), `${name}: an edge assumed open puts both cells in their one shared galaxy first (${JSON.stringify(opening)})`);

	// Exclusions seen at a glance (the mirror is another center's cell) go in
	// one line, shown on request.
	const glance = await page.evaluate(() => {
		S.overlay = null;
		setPuzzle(api({ cmd: "load", input: "egzccdhzedjzafzifjjfzkzolpdxf 10 10" }));
		for (let i = 0; i < 300; i++) {
			const h = api(withMarks({ cmd: "hint" }));
			if (h.status !== "hint") return 0;
			const top = h.steps[h.steps.length - 1];
			const n = top ? top.premise_steps.filter((j) => isGlance(h.steps[j])).length : 0;
			if (n >= 3) return n;
			const tg = h.target;
			if (tg.type === "wall") applyChanges([{ e: tg.edge, to: 1 }], false);
			else applyChanges(paintChanges(tg.cell, tg.galaxy), false);
		}
		return 0;
	});
	check(glance >= 3, `${name}: a hint rests on obvious exclusions (${glance})`);
	for (let l = 0; l < 3; l++) await page.click("#btn-hint");
	check((await page.locator("#panel li.glance").count()) === 1, `${name}: they show as one line`);
	await page.click("#panel [data-act='glance']");
	check((await page.locator("#panel li.glance").count()) === glance, `${name}: and each on request`);

	check(errors.length === 0, `${name}: no page errors ${errors.join(" | ")}`);
	await context.close();
}

(async () => {
	const browser = await chromium.launch();
	await run(browser, "desktop", { viewport: { width: 1000, height: 1100 } }, 1);
	await run(browser, "phone", { ...devices["Pixel 7"] }, undefined);
	await browser.close();
	console.log(failures ? `${failures} FAILED` : "all passed");
	process.exit(failures ? 1 : 0);
})();
