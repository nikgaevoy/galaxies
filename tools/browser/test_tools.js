// Region actions, the mirror tool, the solved view and the generator's
// holes option, in headless Chromium.
// Usage: node tools/browser/test_tools.js
const { chromium, devices } = require("playwright");
const path = require("path");

const page_url = "file://" + path.resolve(__dirname, "../../dist/galaxies.html");
let failures = 0;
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
	await page.evaluate(() => document.querySelectorAll("dialog[open]").forEach((d) => d.close()));
	const touch = !!contextOptions.hasTouch;
	const cellPt = (c) =>
		page.evaluate((c) => {
			const pt = svg.createSVGPoint();
			pt.x = PAD + ((c % S.p.width) + 0.5) * CS;
			pt.y = PAD + (Math.floor(c / S.p.width) + 0.5) * CS;
			const p = pt.matrixTransform(svg.getScreenCTM());
			return { x: p.x, y: p.y };
		}, c);
	const tap = async (pt) => (touch ? page.touchscreen.tap(pt.x, pt.y) : page.mouse.click(pt.x, pt.y));
	const moves = () => page.evaluate(() => S.history.length);

	// Galaxy 5 is the 2x3 block of rows 2-3, columns 0-2, centered on the
	// edge between cells 11 and 16.
	await page.click("[data-tool='brush']");
	await page.evaluate(() => {
		S.sym = false;
		pickBrush(5);
		// Paint cells 10 and 12 and wall their tops; the mirrors are the
		// bottoms of 17 and 15.
		applyChanges([{ c: 10, to: 5 }, { c: 12, to: 5 }], false);
		applyChanges([{ e: edgeIndex(5, 10), to: 1 }, { e: edgeIndex(7, 12), to: 1 }], false);
	});
	const expected = await page.evaluate(() => [edgeIndex(15, 20), edgeIndex(17, 22)]);
	let before = await moves();
	await page.click("#brush-mirror");
	const mirrored = await page.evaluate((es) => es.map((e) => S.marks[e]), expected);
	check(mirrored.every((k) => k === 1) && (await moves()) === before + 1, `${name}: mirror walls adds the symmetric walls in one move (${mirrored})`);
	const extra = await page.evaluate((es) => S.marks.reduce((n, k, e) => n + (k === 1 && !es.includes(e) ? 1 : 0), 0), expected);
	check(extra === 2, `${name}: and nothing else (${extra} other walls)`);
	await page.click("#brush-mirror");
	check((await moves()) === before + 1, `${name}: mirroring again adds nothing`);
	await page.click("#btn-undo");
	check((await page.evaluate((es) => es.every((e) => S.marks[e] === 0), expected)), `${name}: undo removes the mirrored walls`);

	// Outline: refused while the cells are not connected, then walls the border.
	// A cell far from the center in color 5 makes the cells disconnected.
	await page.evaluate(() => applyChanges([{ c: 24, to: 5 }], false));
	before = await moves();
	await page.click("#brush-outline");
	check((await moves()) === before, `${name}: outline refuses disconnected cells`);
	await page.evaluate(() => applyChanges([{ c: 24, to: -1 }, ...[10, 11, 12, 15, 16, 17].map((c) => ({ c, to: 5 }))], false));
	before = await moves();
	await page.click("#brush-outline");
	const border = await page.evaluate(() => {
		const inside = new Set([10, 11, 12, 15, 16, 17]);
		return S.p.edges.map(([a, b], e) => [e, inside.has(a) !== inside.has(b)]).filter(([, x]) => x).map(([e]) => hasWall(e));
	});
	check(border.every(Boolean) && (await moves()) === before + 1, `${name}: outline walls the whole border in one move (${border.length} edges)`);
	await page.screenshot({ path: `/tmp/galaxies-ui/${name}-outline.png` });

	// The mirror tool.
	await page.click("[data-tool='sym']");
	check(await page.locator("#symbar").isVisible(), `${name}: the mirror tool explains itself`);
	const cell = 2;
	await tap(await cellPt(cell));
	const lines = await page.evaluate((c) => {
		const done = completedGalaxies(galaxyFills());
		const want = S.p.centers.map((_, k) => k).filter((k) => !done.has(k) && mirrorCell(c, k) >= 0).length;
		return [document.querySelectorAll("#board .symline").length, want];
	}, cell);
	check(lines[0] === lines[1] && lines[0] > 0, `${name}: dashed lines to every mirror on the grid (${lines})`);
	await page.screenshot({ path: `/tmp/galaxies-ui/${name}-mirror.png` });
	await tap(await cellPt(cell));
	check((await page.locator("#board .symline").count()) === 0, `${name}: tapping the cell again hides them`);
	await tap(await cellPt(cell));
	await page.click("[data-tool='wall']");
	check((await page.locator("#board .symline").count()) === 0, `${name}: switching tools hides them`);

	// The solved view: full walls and colors only.
	await page.evaluate(() => {
		const cross = S.p.walls.findIndex((w, e) => !w && !S.locked[e]);
		applyChanges([{ e: cross, to: 2 }, { c: 2, to: Q }], false);
	});
	await page.click("#btn-more");
	await page.click("#more-solution");
	const view = await page.evaluate(() => ({
		solved: svg.classList.contains("solved"),
		grid: getComputedStyle(svg.querySelector(".grid")).display,
		crosses: document.querySelectorAll("#board .cross").length,
		questions: document.querySelectorAll("#board text.q").length,
		faint: document.querySelectorAll("#board .wall.auto").length,
		walls: document.querySelectorAll("#board .wall").length,
		want: S.p.walls.filter(Boolean).length,
	}));
	check(
		view.solved && view.grid === "none" && !view.crosses && !view.questions && !view.faint && view.walls === view.want,
		`${name}: solved view shows only colors and full walls (${JSON.stringify(view)})`,
	);
	await page.screenshot({ path: `/tmp/galaxies-ui/${name}-solved-view.png` });
	await page.click("#btn-undo");
	check(!(await page.evaluate(() => svg.classList.contains("solved"))), `${name}: undo leaves the solved view`);

	// Generated puzzles without holes (the default).
	let holes = 0;
	for (let seed = 1; seed <= 4; seed++) {
		holes += await page.evaluate((seed) => {
			setPuzzle(api({ cmd: "generate", width: 12, height: 12, difficulty: "trial", holes: false, seed }));
			const { width: w, height: h, owner } = S.p;
			let count = 0;
			S.p.centers.forEach((_, k) => {
				// Cells outside galaxy k that reach the border 8-connectedly.
				const seen = new Uint8Array(w * h);
				const stack = [];
				owner.forEach((o, c) => {
					const r = Math.floor(c / w);
					const col = c % w;
					if (o !== k && (r === 0 || col === 0 || r === h - 1 || col === w - 1)) {
						seen[c] = 1;
						stack.push(c);
					}
				});
				while (stack.length) {
					const c = stack.pop();
					const r = Math.floor(c / w);
					const col = c % w;
					for (let dr = -1; dr <= 1; dr++)
						for (let dc = -1; dc <= 1; dc++) {
							const nr = r + dr;
							const nc = col + dc;
							if (nr < 0 || nc < 0 || nr >= h || nc >= w) continue;
							const q = nr * w + nc;
							if (!seen[q] && owner[q] !== k) {
								seen[q] = 1;
								stack.push(q);
							}
						}
				}
				if (owner.some((o, c) => o !== k && !seen[c])) count++;
			});
			return count;
		}, seed);
	}
	check(holes === 0, `${name}: generated puzzles have no galaxies with holes (${holes})`);
	check((await page.locator("#gen-holes").isChecked()) === false, `${name}: holes are off by default`);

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
