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
	const touch = !!contextOptions.hasTouch;
	const click = async (e, opts) => {
		const p = await edgePoint(page, e);
		if (touch) await page.touchscreen.tap(p.x, p.y);
		else await page.mouse.click(p.x, p.y, opts);
	};

	check((await page.locator("#board circle.center").count()) === 8, `${name}: 8 centers drawn`);
	const walls = await page.evaluate(() => S.p.walls);
	const wallEdge = walls.indexOf(true);
	const openEdge = walls.indexOf(false);

	// Place a wall by clicking, then undo it.
	await click(wallEdge);
	check((await page.evaluate((e) => S.marks[e], wallEdge)) === 1, `${name}: click places a wall`);
	await page.click("#btn-undo");
	check((await page.evaluate((e) => S.marks[e], wallEdge)) === 0, `${name}: undo removes it`);

	// Cross: right click on desktop, mode button on touch.
	if (touch) {
		await page.click("#btn-mode");
		await click(openEdge);
		await page.click("#btn-mode");
	} else {
		await click(openEdge, { button: "right" });
	}
	check((await page.evaluate((e) => S.marks[e], openEdge)) === 2, `${name}: cross placed`);

	// Hint: three levels.
	await page.click("#btn-hint");
	check((await page.locator("#g-over-cells rect").count()) > 0, `${name}: hint level 1 highlights an area`);
	await page.screenshot({ path: `${out}/${name}-hint1.png` });
	await page.click("#btn-hint");
	check((await page.locator("#g-over-edges *").count()) > 0, `${name}: hint level 2 shows the edge`);
	await page.click("#btn-hint");
	check((await page.locator("#panel").innerText()).length > 20, `${name}: hint level 3 explains`);
	await page.screenshot({ path: `${out}/${name}-hint3.png` });
	const hint = await page.evaluate(() => S.overlay.hint);
	await page.click("#panel [data-act='hint-apply']");
	check((await page.evaluate((h) => S.marks[h.edge] === h.kind, hint)), `${name}: applying the hint places it`);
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
	const wrongEdge = walls.findIndex((w, e) => !w && e !== openEdge && e !== hint.edge);
	await click(wrongEdge);
	const rightEdges = walls.map((w, e) => (w && e !== hint.edge ? e : -1)).filter((e) => e >= 0).slice(0, 3);
	for (const e of rightEdges) await click(e);
	await page.click("#btn-tail");
	const tail = await page.evaluate(() => S.overlay && S.overlay.type === "tail" && S.overlay.edges.length);
	check(tail === 1 + rightEdges.length, `${name}: tail has the wrong move and the ${rightEdges.length} after it (got ${tail})`);
	await page.screenshot({ path: `${out}/${name}-tail.png` });

	await page.click("#btn-contra");
	await page.waitForFunction(() => S.overlay && S.overlay.type === "contra", null, { timeout: 10000 });
	const contra = await page.evaluate(() => S.overlay.marks);
	check(contra.length >= 1 && contra.includes(await page.evaluate(() => 0) + wrongEdge), `${name}: contradiction includes the wrong mark (${contra})`);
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
	await page.fill("#import-text", "galaxies:5:5:cdcntdwd:1");
	await page.click("#import-go");
	check((await page.evaluate(() => S.p.width === 5 && S.marks[0] === 1)), `${name}: import with progress`);

	// Reload keeps the state.
	await page.reload();
	await page.waitForSelector("body[data-ready='1']");
	check((await page.evaluate(() => S.p.width === 5 && S.marks[0] === 1)), `${name}: state survives reload`);

	// A 30x30 puzzle: hint speed.
	const monthly = fs.readFileSync(path.resolve(__dirname, "../../samples.txt"), "utf8").split("\n").find((l) => l.startsWith("monthly"));
	await page.evaluate((m) => loadInput(m), monthly);
	const t0 = Date.now();
	await page.click("#btn-hint");
	await page.waitForFunction(() => S.overlay && S.overlay.type === "hint");
	console.log(`     ${name}: 30x30 hint in ${Date.now() - t0} ms`);
	await page.screenshot({ path: `${out}/${name}-30x30.png` });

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
