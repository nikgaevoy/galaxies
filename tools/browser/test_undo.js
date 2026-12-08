// Undo/redo and edges inside centers, in headless Chromium.
// Usage: node tools/browser/test_undo.js
const { chromium, devices } = require("playwright");
const path = require("path");

const page_url = "file://" + path.resolve(__dirname, "../../dist/galaxies.html");
let failures = 0;
const Q_VALUE = -2;
function check(cond, what) {
	console.log((cond ? "ok   " : "FAIL ") + what);
	if (!cond) failures++;
}

async function run(browser, name, contextOptions) {
	const context = await browser.newContext(contextOptions);
	const page = await context.newPage();
	const errors = [];
	page.on("pageerror", (e) => errors.push(String(e)));
	page.on("dialog", (d) => d.accept());
	await page.goto(page_url + "#" + encodeURIComponent("cdcntdwd 5 5"));
	await page.waitForSelector("body[data-ready='1']");
	// The rules open on the first visit; close them.
	const rulesOpen = await page.evaluate(() => $("dlg-rules").open);
	await page.evaluate(() => document.querySelectorAll("dialog[open]").forEach((d) => d.close()));
	const touch = !!contextOptions.hasTouch;

	const toScreen = (x, y) =>
		page.evaluate(([x, y]) => {
			const pt = svg.createSVGPoint();
			pt.x = x;
			pt.y = y;
			const p = pt.matrixTransform(svg.getScreenCTM());
			return { x: p.x, y: p.y };
		}, [x, y]);
	const edgePt = async (e) => {
		const [x1, y1, x2, y2] = await page.evaluate((e) => edgeLine(e), e);
		return toScreen((x1 + x2) / 2, (y1 + y2) / 2);
	};
	const cellPt = async (c) => {
		const [x, y] = await page.evaluate((c) => [PAD + ((c % S.p.width) + 0.5) * CS, PAD + (Math.floor(c / S.p.width) + 0.5) * CS], c);
		return toScreen(x, y);
	};
	const centerPt = async (k) => {
		const [x, y] = await page.evaluate((k) => centerXY(k), k);
		return toScreen(x, y);
	};
	const tap = async (pt, opts) => (touch ? page.touchscreen.tap(pt.x, pt.y) : page.mouse.click(pt.x, pt.y, opts));
	const drag = async (points) => {
		await page.mouse.move(points[0].x, points[0].y);
		await page.mouse.down();
		for (const p of points.slice(1)) await page.mouse.move(p.x, p.y, { steps: 8 });
		await page.mouse.up();
	};
	const snap = () => page.evaluate(() => JSON.stringify({ m: Array.from(S.marks), p: Array.from(S.paint) }));
	const hist = () => page.evaluate(() => [S.history.length, S.pos]);

	// Edges inside centers: computed independently from the centers.
	const { locked, expected, gridSegments } = await page.evaluate(() => {
		const expected = new Array(S.p.edges.length).fill(0);
		S.p.centers.forEach((_, k) => {
			const cells = centerCells(k);
			S.p.edges.forEach(([a, b], e) => cells.includes(a) && cells.includes(b) && (expected[e] = 1));
		});
		const grid = svg.querySelector(".grid").getAttribute("d");
		return { locked: Array.from(S.locked), expected, gridSegments: (grid.match(/M/g) || []).length };
	});
	const nLocked = expected.filter(Boolean).length;
	check(JSON.stringify(locked) === JSON.stringify(expected) && nLocked > 0, `${name}: ${nLocked} edges inside centers are locked`);
	check(gridSegments === locked.length - nLocked, `${name}: no grid line inside centers`);
	const empty = await snap();
	for (let e = 0; e < locked.length; e++) {
		if (!locked[e]) continue;
		await tap(await edgePt(e));
		if (!touch) await page.mouse.click((await edgePt(e)).x, (await edgePt(e)).y, { button: "right" });
	}
	check((await snap()) === empty && (await hist())[0] === 0, `${name}: clicks on locked edges change nothing and add no move`);

	// A sequence of moves of every kind; each must be exactly one move.
	const walls = await page.evaluate(() => S.p.walls);
	const free = walls.map((_, e) => e).filter((e) => !locked[e]);
	const snaps = [await snap()];
	const expectMove = async (what) => {
		snaps.push(await snap());
		const [len, pos] = await hist();
		check(len === snaps.length - 1 && pos === len && snaps.at(-1) !== snaps.at(-2), `${name}: ${what} is one move (${len}/${pos})`);
	};
	const rightWall = free.find((e) => walls[e]);
	const rightCross = free.find((e) => !walls[e]);
	await tap(await edgePt(rightWall));
	await expectMove("a wall");
	if (touch) {
		await page.click("[data-tool='cross']");
		await tap(await edgePt(rightCross));
		await page.click("[data-tool='wall']");
	} else await tap(await edgePt(rightCross), { button: "right" });
	await expectMove("a cross");
	for (let l = 0; l < 3; l++) await page.click("#btn-hint");
	check((await page.locator("#panel [data-act='hint-apply']").count()) === 1, `${name}: a hint to apply`);
	await page.click("#panel [data-act='hint-apply']");
	await expectMove("applying a hint");
	if (!touch) {
		// Three walls in a row along the line between rows 3 and 4.
		const row = await page.evaluate(() => [0, 1, 2].map((c) => edgeIndex(3 * S.p.width + c, 4 * S.p.width + c)));
		const pts = [];
		for (const e of row) pts.push(await edgePt(e));
		const countWalls = () => page.evaluate(() => S.marks.reduce((n, k) => n + (k === 1), 0));
		const before = await countWalls();
		const fresh = await page.evaluate((row) => row.filter((e) => S.marks[e] !== 1).length, row);
		await drag(pts);
		const marked = await page.evaluate((row) => row.map((e) => S.marks[e]), row);
		check(marked.every((k) => k === 1), `${name}: dragging marks three walls (${marked})`);
		const after = await countWalls();
		check(after === before + fresh, `${name}: and nothing else (${before} + ${fresh} -> ${after} walls)`);
		await expectMove("a dragged line");
	}
	// Brush: pick a color, paint a cell with its mirror, then a stroke.
	await page.click("[data-tool='brush']");
	const plan = await page.evaluate(() => {
		for (let c = 0; c < S.p.owner.length; c++) {
			const k = S.p.owner[c];
			const m = mirrorCell(c, k);
			if (S.centerOf[c] < 0 && m >= 0 && m !== c && S.paint[c] < 0 && S.paint[m] < 0) return { k, c, m };
		}
	});
	await tap(await centerPt(plan.k));
	const centerPainted = await page.evaluate((k) => centerCells(k).every((c) => S.paint[c] === k), plan.k);
	check(centerPainted, `${name}: picking a color paints the center's cells`);
	await expectMove("picking a color");
	// Picking it again keeps it and changes nothing.
	await tap(await centerPt(plan.k));
	await tap(await centerPt(plan.k));
	check((await hist())[0] === snaps.length - 1 && (await page.evaluate(() => S.brush)) === plan.k, `${name}: picking the color again keeps it and is not a move`);
	await tap(await cellPt(plan.c));
	await expectMove("painting a cell and its mirror");
	{
		const stroke = await page.evaluate((pl) => {
			// Two neighboring cells free to paint (not of a center).
			const w = S.p.width;
			const free = (c) => c !== pl.c && c !== pl.m && S.paint[c] < 0 && S.centerOf[c] < 0;
			const n = S.p.owner.length;
			for (let c = 0; c < n; c++) {
				if (c % w < w - 1 && free(c) && free(c + 1)) return [c, c + 1];
				if (c + w < n && free(c) && free(c + w)) return [c, c + w];
			}
			// Two free cells in one row: the drag skips the centers' cells between.
			for (let c = 0; c < n; c++) for (let d = c + 2; d < n && Math.floor(d / w) === Math.floor(c / w); d++) if (free(c) && free(d)) return [c, d];
		}, plan);
		const pts = [];
		for (const c of stroke) pts.push(await cellPt(c));
		if (touch) {
			// One finger moving over the board: real touch events.
			const cdp = await context.newCDPSession(page);
			const tp = (p) => [{ x: p.x, y: p.y }];
			await cdp.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: tp(pts[0]) });
			for (let i = 1; i <= 8; i++) {
				const f = i / 8;
				const p = { x: pts[0].x + (pts[1].x - pts[0].x) * f, y: pts[0].y + (pts[1].y - pts[0].y) * f };
				await cdp.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: tp(p) });
			}
			await cdp.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
		} else await drag(pts);
		const painted = await page.evaluate((cs) => cs.map((c) => S.paint[c]), stroke);
		if (touch) {
			// A finger moving over the board scrolls; only taps paint.
			check(painted.every((k) => k < 0) && (await hist())[0] === snaps.length - 1, `${name}: a finger stroke does not paint (${painted})`);
			await tap(await cellPt(stroke[0]));
			check((await page.evaluate((c) => S.paint[c], stroke[0])) >= 0, `${name}: a tap paints`);
			await expectMove("a tap with the brush");
		} else {
			check(painted.every((k) => k >= 0), `${name}: the stroke paints every cell it passes (${painted})`);
			await expectMove("a brush stroke");
		}
	}
	await tap(await cellPt(plan.c));
	const erased = await page.evaluate((pl) => [S.paint[pl.c], S.paint[pl.m]], plan);
	check(erased[0] === -1 && erased[1] === -1, `${name}: tapping a painted cell erases it and its mirror`);
	await expectMove("erasing");
	await page.click("[data-tool='wall']");
	await page.click("#btn-more");
	await page.click("#more-solution");
	await expectMove("showing the solution");
	await page.click("#btn-more");
	await page.click("#more-reset");
	await expectMove("starting over");

	// Undo everything, then redo everything, state by state.
	const n = snaps.length - 1;
	let ok = true;
	for (let i = n; i > 0; i--) {
		await page.click("#btn-undo");
		ok &&= (await snap()) === snaps[i - 1];
	}
	check(ok && (await page.locator("#btn-undo").isDisabled()), `${name}: undo walks back through all ${n} states`);
	ok = true;
	for (let i = 1; i <= n; i++) {
		await page.click("#btn-redo");
		ok &&= (await snap()) === snaps[i];
	}
	check(ok && (await page.locator("#btn-redo").isDisabled()), `${name}: redo walks forward through all ${n} states`);
	if (!touch) {
		await page.keyboard.press("Control+z");
		check((await snap()) === snaps[n - 1], `${name}: Ctrl+Z undoes`);
		await page.keyboard.press("Control+y");
		check((await snap()) === snaps[n], `${name}: Ctrl+Y redoes`);
	}

	// Undo some, reload: the position and the redo tail survive.
	for (let i = 0; i < 3; i++) await page.click("#btn-undo");
	await page.reload();
	await page.waitForSelector("body[data-ready='1']");
	const [len, pos] = await hist();
	check(len === n && pos === n - 3 && (await snap()) === snaps[n - 3], `${name}: reload keeps history and position (${len}/${pos})`);
	await page.click("#btn-redo");
	check((await snap()) === snaps[n - 2], `${name}: redo works after reload`);
	// A new move drops the redo tail.
	// (an edge with no wall, not even one from painting)
	const unwalled = await page.evaluate((free) => free.filter((e) => !hasWall(e)), free);
	const another = unwalled.find((e) => !(JSON.parse(snaps[n - 2]).m[e]));
	await tap(await edgePt(another));
	const [len2, pos2] = await hist();
	check(len2 === n - 1 && pos2 === n - 1 && (await page.locator("#btn-redo").isDisabled()), `${name}: a new move after undo drops the redo tail (${len2}/${pos2})`);
	await page.click("#btn-undo");
	check((await snap()) === snaps[n - 2], `${name}: and can itself be undone`);

	// Walls between colors: they come and go with the paint; hand-made walls stay.
	await page.evaluate(() => loadInput("dizaunmhezzileygwmnzvdhezh 10 10"));
	const oneMove = async (what, fn) => {
		const before = (await hist())[0];
		await fn();
		const [len, pos] = await hist();
		check(len === before + 1 && pos === len, `${name}: ${what} is one move`);
	};
	const pw = await page.evaluate(() => {
		const w = S.p.width;
		const usable = (c) => S.centerOf[c] < 0 && S.paint[c] < 0;
		const neighbors = (c) =>
			[c - w, c + w, c % w ? c - 1 : -1, c % w < w - 1 ? c + 1 : -1].filter((q) => q >= 0 && q < S.p.owner.length);
		for (let x = 0; x < S.p.owner.length; x++) {
			if (!usable(x)) continue;
			const ns = neighbors(x).filter((q) => usable(q) && !S.marks[edgeIndex(x, q)]);
			if (ns.length < 2) continue;
			const [y, z] = ns;
			const a = S.p.owner[x];
			const b = S.p.centers.findIndex((_, k) => k !== a);
			return { x, y, z, a, b, exy: edgeIndex(x, y), exz: edgeIndex(x, z) };
		}
	});
	check(!!pw, `${name}: cells for the painted walls test`);
	await page.click("[data-tool='wall']");
	await oneMove("a hand-made wall", async () => tap(await edgePt(pw.exz)));
	await page.click("[data-tool='brush']");
	if (await page.evaluate(() => S.sym)) await page.click("#brush-sym");
	const pick = async (k) => {
		if ((await page.evaluate(() => S.brush)) === k) return;
		await tap(await centerPt(k));
	};
	await pick(pw.a);
	await oneMove("painting x", async () => tap(await cellPt(pw.x)));
	await pick(pw.b);
	await oneMove("painting y in another color", async () => tap(await cellPt(pw.y)));
	const autoWall = () => page.evaluate((pw) => [hasWall(pw.exy), S.marks[pw.exy], document.querySelectorAll("#board .wall.auto").length], pw);
	let [has, mark, drawn] = await autoWall();
	check(has && mark === 0 && drawn > 0, `${name}: a wall appears between different colors (${has}, mark ${mark}, drawn ${drawn})`);
	await oneMove("painting z in that other color", async () => tap(await cellPt(pw.z)));
	await page.click("[data-tool='wall']");
	const movesBefore = (await hist())[0];
	await tap(await edgePt(pw.exy));
	check((await hist())[0] === movesBefore && (await autoWall())[0], `${name}: clicking a painted wall changes nothing`);
	await page.click("[data-tool='brush']");
	await oneMove("erasing y", async () => tap(await cellPt(pw.y)));
	[has, mark] = await autoWall();
	check(!has && mark === 0, `${name}: the wall goes away with the paint`);
	await oneMove("erasing z", async () => tap(await cellPt(pw.z)));
	check((await page.evaluate((pw) => S.marks[pw.exz] === 1 && hasWall(pw.exz), pw)), `${name}: the hand-made wall stays`);
	await page.click("#btn-undo");
	await page.click("#btn-undo");
	check((await autoWall())[0], `${name}: undoing the erasing brings the wall back`);
	await page.click("#btn-redo");
	await page.click("#btn-redo");
	check(!(await autoWall())[0], `${name}: redoing removes it again`);

	// Question marks: a move each, drawn, not a claim, sent to hints as questions.
	await page.click("[data-tool='brush']");
	await page.click("#brush-q");
	const qc = await page.evaluate(() => S.paint.findIndex((k, c) => k < 0 && S.centerOf[c] < 0));
	const qMoves = (await hist())[0];
	await tap(await cellPt(qc));
	const q = await page.evaluate((c) => ({
		value: S.paint[c],
		drawn: document.querySelectorAll("#board text.q").length,
		paints: withMarks({}).paints.some(([x]) => x === c),
		questions: withMarks({}).questions,
	}), qc);
	check(q.value === Q_VALUE && q.drawn === 1 && !q.paints && q.questions.includes(qc), `${name}: a question mark is drawn and asked, not claimed (${JSON.stringify(q)})`);
	check((await hist())[0] === qMoves + 1, `${name}: a question mark is one move`);
	await page.click("#btn-tail");
	check((await page.locator("#panel").innerText()).length > 0 && (await page.evaluate(() => !S.overlay)), `${name}: a question mark is not an error`);
	await tap(await cellPt(qc));
	check((await page.evaluate((c) => S.paint[c], qc)) === -1 && (await hist())[0] === qMoves + 2, `${name}: tapping it again erases it in one move`);
	await page.click("#btn-undo");
	check((await page.evaluate((c) => S.paint[c], qc)) === Q_VALUE, `${name}: undo brings it back`);
	await page.click("[data-tool='wall']");

	// Painting every cell right solves the puzzle without hand-made walls.
	await page.click("#btn-more");
	await page.click("#more-reset");
	await page.evaluate(() => applyChanges(S.p.owner.map((k, c) => ({ c, to: k })), false));
	check((await page.evaluate(() => isSolved())) && (await page.locator("#panel").innerText()).includes("🎉"), `${name}: painting every cell right solves it`);

	check(errors.length === 0, `${name}: no page errors ${errors.join(" | ")}`);
	await context.close();
}

(async () => {
	const browser = await chromium.launch();
	await run(browser, "desktop", { viewport: { width: 1000, height: 1100 } });
	await run(browser, "phone", { ...devices["Pixel 7"] });
	await browser.close();
	console.log(failures ? `${failures} FAILED` : "all passed");
	process.exit(failures ? 1 : 0);
})();
