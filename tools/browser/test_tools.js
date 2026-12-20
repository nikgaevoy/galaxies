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
	// Mirrors of the tops of 10 and 12, and of 10's left border.
	const expected = await page.evaluate(() => [edgeIndex(15, 20), edgeIndex(17, 22), edgeIndex(17, 18)]);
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

	// The border counts as a wall: cell 10 touches the left border, so its
	// mirror 17 gets a wall on its right (towards 18), and only that.
	await page.evaluate(() => {
		applyChanges([...Array.from(S.marks, (_, e) => ({ e, to: 0 })), ...Array.from(S.paint, (_, c) => ({ c, to: -1 }))], false);
		pickBrush(5);
		applyChanges([{ c: 10, to: 5 }], false);
	});
	before = await moves();
	await page.click("#brush-mirror");
	const fromBorder = await page.evaluate(() => [S.marks[edgeIndex(17, 18)], S.marks.reduce((n, k) => n + (k === 1), 0)]);
	check(fromBorder[0] === 1 && fromBorder[1] === 1 && (await moves()) === before + 1, `${name}: mirror walls treats the border as a wall (${fromBorder})`);

	// A tap in a cell with a center, away from the dot, paints the cell; a tap
	// on the dot picks the color. Cell 1 holds galaxy 0's center.
	const offDot = await page.evaluate(() => {
		const pt = svg.createSVGPoint();
		pt.x = PAD + (1 + 0.85) * CS;
		pt.y = PAD + 0.85 * CS;
		const p = pt.matrixTransform(svg.getScreenCTM());
		return { x: p.x, y: p.y };
	});
	await page.evaluate(() => pickBrush(5));
	await tap(offDot);
	check((await page.evaluate(() => [S.paint[1], S.brush].join())) === "0,0", `${name}: a tap anywhere in a center's cell picks that center's color`);
	// Painting never recolors a center's cell, directly or as a mirror.
	await page.evaluate(() => {
		pickBrush(5);
		applyChanges(paintChanges(1, 5), false);
	});
	check((await page.evaluate(() => S.paint[1])) === 0, `${name}: a center's cell keeps its color`);
	const dot = await page.evaluate(() => {
		const [x, y] = centerXY(0);
		const pt = svg.createSVGPoint();
		pt.x = x;
		pt.y = y;
		const p = pt.matrixTransform(svg.getScreenCTM());
		return { x: p.x, y: p.y };
	});
	await tap(dot);
	check((await page.evaluate(() => [S.paint[1], S.brush].join())) === "0,0", `${name}: a tap on the dot picks its color too`);
	await page.click("#btn-undo");
	await page.evaluate(() => pickBrush(5));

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
	// Mirrors that cannot be in the galaxy are dim: another center's cell
	// (its area still open; paint is lifted for a while), not a free one. A
	// closed area of another galaxy: at the end, on a roomier puzzle.
	const dims = await page.evaluate(() => {
		const keep = S.symCell;
		const painted = Int32Array.from(S.paint);
		S.paint.fill(-1);
		const owner = galaxyFills();
		const done = completedGalaxies(owner);
		const find = (pred) => {
			for (let c = 0; c < S.paint.length; c++) {
				if (S.paint[c] >= 0 || owner[c] >= 0) continue;
				for (let k = 0; k < S.p.centers.length; k++) {
					if (S.centerOf[c] >= 0 && S.centerOf[c] !== k) continue;
					const m = mirrorCell(c, k);
					if (!done.has(k) && m >= 0 && S.paint[m] < 0 && pred(m, k)) return [c, k];
				}
			}
			return null;
		};
		// The tapped cell painted in the galaxy for a moment: the tool then
		// shows just that galaxy's line.
		const dim = (ck) => {
			if (!ck) return null;
			S.symCell = ck[0];
			S.paint[ck[0]] = ck[1];
			render();
			const line = document.querySelector(`#board .symline[data-k="${ck[1]}"]`);
			S.paint[ck[0]] = -1;
			return { at: ck, dim: !!line && /opacity/.test(line.getAttribute("style")) };
		};
		const r = {
			center: dim(find((m, k) => S.centerOf[m] >= 0 && S.centerOf[m] !== k && owner[m] < 0)),
			free: dim(find((m) => owner[m] < 0 && S.centerOf[m] < 0)),
		};
		S.paint.set(painted);
		S.symCell = keep;
		render();
		return r;
	});
	check(dims.center?.dim === true, `${name}: a mirror on another center's cell is dim (${JSON.stringify(dims.center)})`);
	check(dims.free?.dim === false, `${name}: a free mirror is not dim (${JSON.stringify(dims.free)})`);
	// A center's cell shows only its own galaxy, like a painted cell.
	const centerLines = await page.evaluate(() => {
		const keep = S.symCell;
		const owner = galaxyFills();
		const k = S.p.centers.findIndex((_, j) => owner[centerCells(j)[0]] < 0);
		S.symCell = centerCells(k)[0];
		render();
		const lines = [...document.querySelectorAll("#board .symline")].map((l) => +l.dataset.k);
		S.symCell = keep;
		render();
		return { k, lines };
	});
	check(centerLines.lines.length === 1 && centerLines.lines[0] === centerLines.k, `${name}: a center's cell shows only its own galaxy (${JSON.stringify(centerLines)})`);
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

	// The generator merges single cells into galaxies; the older one, kept
	// for comparison, is not offered on the page.
	check((await page.locator("#gen-merge").count()) === 0, `${name}: no choice of generator on the page`);
	const singles = await page.evaluate(() => {
		const count = (merge) => {
			let n = 0;
			for (let seed = 1; seed <= 3; seed++) {
				const r = api({ cmd: "generate", width: 10, height: 10, difficulty: "trial", merge, seed });
				const size = new Map();
				r.owner.forEach((k) => size.set(k, (size.get(k) || 0) + 1));
				n += [...size.values()].filter((x) => x === 1).length;
				if (!r.unique) return -1;
			}
			return n;
		};
		return { old: count(false), new: count(true) };
	});
	const plain = await page.evaluate(() => {
		const r = api({ cmd: "generate", width: 10, height: 10, difficulty: "trial", seed: 1 });
		return api({ cmd: "generate", width: 10, height: 10, difficulty: "trial", merge: true, seed: 1 }).code === r.code;
	});
	check(singles.new >= 0 && singles.new * 2 < singles.old && plain, `${name}: the generator leaves fewer single cells than the old one (${JSON.stringify(singles)})`);

	// Mirror all: from an empty board the borders and centers already give
	// walls, all of them right, in one move; again adds nothing.
	await page.evaluate(() => {
		loadInput("cdcntdwd 5 5");
		setTool("wall");
	});
	await page.click("#btn-mirror-all");
	const all = await page.evaluate(() => ({
		walls: S.marks.reduce((n, k) => n + (k === 1), 0),
		right: S.marks.every((k, e) => k !== 1 || S.p.walls[e]),
		moves: S.history.length,
	}));
	check(all.walls > 0 && all.right && all.moves === 1, `${name}: mirror all adds right walls in one move (${JSON.stringify(all)})`);
	const between = await page.evaluate(() =>
		S.p.edges.filter(([a, b]) => S.centerOf[a] >= 0 && S.centerOf[b] >= 0 && S.centerOf[a] !== S.centerOf[b]).map((_, i) => i).length > 0 &&
		S.p.edges.every(([a, b], e) => !(S.centerOf[a] >= 0 && S.centerOf[b] >= 0 && S.centerOf[a] !== S.centerOf[b]) || hasWall(e)),
	);
	check(between, `${name}: walls between cells of different centers`);
	await page.click("#btn-mirror-all");
	check((await moves()) === 1, `${name}: mirror all again adds nothing`);
	await page.click("#btn-undo");
	check((await page.evaluate(() => S.marks.every((k) => k === 0))), `${name}: undo removes them all`);
	// A center's cell next to a cell painted another color gets a wall too,
	// even where mirroring alone would not give it (found on a 10x10).
	const painted = await page.evaluate(() => {
		loadInput("dizaunmhezzileygwmnzvdhezh 10 10");
		const { owner } = S.p;
		for (const [a, b] of S.p.edges) {
			for (const [x, y] of [[a, b], [b, a]]) {
				if (S.centerOf[x] >= 0 || S.centerOf[y] < 0 || owner[x] === S.centerOf[y]) continue;
				const e = edgeIndex(x, y);
				mirrorAll();
				const without = S.marks[e] === 1;
				if (S.history.length) undo();
				if (without) continue;
				applyChanges([{ c: x, to: owner[x] }], false);
				mirrorAll();
				return { e, with: S.marks[e] === 1 };
			}
		}
		return null;
	});
	check(painted && painted.with, `${name}: a wall between a center's cell and a cell of another color (${JSON.stringify(painted)})`);
	await page.evaluate(() => loadInput("cdcntdwd 5 5"));
	// A wall next to a center's cell is mirrored through that center: the
	// top of cell 11 (galaxy 5) gives the bottom of cell 16.
	await page.evaluate(() => applyChanges([{ e: edgeIndex(6, 11), to: 1 }], false));
	await page.click("#btn-mirror-all");
	check((await page.evaluate(() => S.marks[edgeIndex(16, 21)])) === 1, `${name}: a wall at a center's cell is mirrored through the center`);
	// Walls from painting look like the others.
	await page.evaluate(() => {
		// Two neighbors without a hand-made wall, painted differently.
		const e = S.p.edges.findIndex((_, e) => S.marks[e] === 0 && !S.locked[e]);
		const [a, b] = S.p.edges[e];
		applyChanges([{ c: a, to: 0 }, { c: b, to: 1 }], false);
	});
	const style = await page.evaluate(() => {
		const auto = document.querySelector("#board .wall.auto");
		const hand = document.querySelector("#board .wall:not(.auto)");
		const st = (el) => getComputedStyle(el);
		return auto && hand ? [st(auto).opacity, st(auto).stroke === st(hand).stroke] : null;
	});
	check(style && style[0] === "1" && style[1], `${name}: walls from painting look like the others (${style})`);

	// The header shows the grade only, in the interface's language.
	await page.evaluate(() => loadInput("cdcntdwd 5 5"));
	for (const lang of ["ru", "en"]) {
		await page.evaluate((lang) => {
			S.lang = lang;
			applyTexts();
		}, lang);
		const info = await page.locator("#info").innerText();
		const cyrillic = /[а-яё]/i.test(info);
		check(lang === "ru" ? cyrillic : !cyrillic, `${name}: info line in ${lang} ("${info}")`);
	}
	// A puzzle that needs trials shows how many after its grade; one that
	// needs none shows none.
	check(!/\(/.test(await page.locator("#info").innerText()), `${name}: no number for a puzzle without trials`);
	await page.evaluate(() => loadInput("kzqucimzvfzjzfvnheczzbkeh 10 10"));
	const trialsInfo = await page.evaluate(() => [$("info").textContent, S.p.trials]);
	check(trialsInfo[1] > 0 && trialsInfo[0].includes(`(${trialsInfo[1]})`), `${name}: the trials a puzzle needs, after its grade (${JSON.stringify(trialsInfo)})`);
	await page.evaluate(() => loadInput("cdcntdwd 5 5"));

	// The generator's settings are kept: set them, reload, find them again.
	await page.click("#btn-new");
	await page.selectOption("#gen-size", "custom");
	await page.fill("#gen-w", "9");
	await page.fill("#gen-h", "11");
	await page.selectOption("#gen-level", "trial");
	await page.check("#gen-holes");
	await page.evaluate(() => document.querySelectorAll("dialog[open]").forEach((d) => d.close()));
	await page.reload();
	await page.waitForSelector("body[data-ready='1']");
	await page.evaluate(() => document.querySelectorAll("dialog[open]").forEach((d) => d.close()));
	const kept = await page.evaluate(() => ({
		size: $("gen-size").value,
		w: $("gen-w").value,
		h: $("gen-h").value,
		level: $("gen-level").value,
		holes: $("gen-holes").checked,
		custom: !$("gen-custom").hidden,
	}));
	check(JSON.stringify(kept) === JSON.stringify({ size: "custom", w: "9", h: "11", level: "trial", holes: true, custom: true }), `${name}: the generator's settings are kept (${JSON.stringify(kept)})`);
	await page.evaluate(() => {
		$("gen-holes").checked = false;
		saveGenSettings();
	});

	// Asking for a very hard 5x5 cannot succeed: the page says so.
	await page.evaluate(() => {
		$("gen-size").value = "5x5";
		$("gen-level").value = "search";
	});
	const oldCode = await page.evaluate(() => S.p.code);
	await page.click("#btn-new");
	await page.click("#gen-go");
	await page.waitForFunction((old) => S.p.code !== old && !/…|\.\.\./.test($("panel").innerText), oldCode, { timeout: 30000 });
	const grade = await page.evaluate(() => S.p.grade);
	const said = await page.locator("#panel").innerText();
	check(grade === "very_hard" || /very hard|no .* puzzle/i.test(said), `${name}: a missed difficulty is reported (${grade}: "${said}")`);

	if (!touch) {
		// Hovering over an edge shows it; leaving the board hides it.
		await page.click("[data-tool='wall']");
		const pt = await page.evaluate(() => {
			const e = S.p.walls.findIndex((_, e) => !S.locked[e]);
			const [x1, y1, x2, y2] = edgeLine(e);
			const p = svg.createSVGPoint();
			p.x = (x1 + x2) / 2;
			p.y = (y1 + y2) / 2;
			const q = p.matrixTransform(svg.getScreenCTM());
			return { x: q.x, y: q.y };
		});
		await page.mouse.move(pt.x, pt.y);
		check((await page.locator("#g-hover line").count()) === 1, `${name}: hovering an edge highlights it`);
		await page.mouse.move(5, 5);
		check((await page.locator("#g-hover *").count()) === 0, `${name}: leaving the board removes it`);
	}

	// A mirror in another galaxy's closed area is dim: on a 10x10 puzzle, one
	// galaxy at a time walled in along its border in the solution, until a
	// cell (painted for a moment, so that one line shows) mirrors into it.
	const closedDim = await page.evaluate(() => {
		setPuzzle(api({ cmd: "load", input: "bhzdnzqwkznzgzihzokomcri 10 10" }));
		setTool("sym");
		for (let g = 0; g < S.p.centers.length; g++) {
			S.marks.fill(0);
			S.p.edges.forEach(([a, b], e) => {
				if ((S.p.owner[a] === g) !== (S.p.owner[b] === g)) S.marks[e] = 1;
			});
			const owner = galaxyFills();
			for (let c = 0; c < S.paint.length; c++) {
				if (owner[c] >= 0) continue;
				for (let k = 0; k < S.p.centers.length; k++) {
					if (S.centerOf[c] >= 0 && S.centerOf[c] !== k) continue;
					const m = mirrorCell(c, k);
					if (m < 0 || owner[m] !== g || g === k || S.centerOf[m] >= 0) continue;
					S.symCell = c;
					S.paint[c] = k;
					render();
					const line = document.querySelector(`#board .symline[data-k="${k}"]`);
					return { g, c, k, dim: !!line && /opacity/.test(line.getAttribute("style")) };
				}
			}
		}
		return null;
	});
	check(closedDim?.dim === true, `${name}: a mirror in another galaxy's closed area is dim (${JSON.stringify(closedDim)})`);

	// Lines to centers in one direction from the cell do not run together:
	// they bend apart, and each still passes through its center.
	const fan = await page.evaluate(() => {
		loadInput("ozczizficrmzpcdzzazbrnpttrsqjirbbcipzzdfcg 12 13");
		S.tool = "sym";
		const keep = S.symCell;
		const owner = galaxyFills();
		const done = completedGalaxies(owner);
		const g = (a, b) => (b ? g(b, a % b) : Math.abs(a));
		for (let c = 0; c < S.p.width * S.p.height; c++) {
			if (S.centerOf[c] >= 0 || S.paint[c] >= 0 || owner[c] >= 0) continue;
			const [r, cc] = cellRC(c);
			const dirs = new Map();
			S.p.centers.forEach(([r2, c2], k) => {
				if (done.has(k) || mirrorCell(c, k) < 0) return;
				const [dr, dc] = [r2 - 2 * r, c2 - 2 * cc];
				const d = g(dr, dc) || 1;
				const key = `${dr / d},${dc / d}`;
				dirs.set(key, [...(dirs.get(key) || []), k]);
			});
			const same = [...dirs.values()].find((ks) => ks.length > 1);
			if (!same) continue;
			S.symCell = c;
			render();
			const paths = same.map((k) => document.querySelector(`#board .symline[data-k="${k}"]`));
			// Each curve's middle point is its center.
			const through = paths.every((p, i) => {
				const pt = p.getPointAtLength(p.getTotalLength() / 2);
				const [x, y] = centerXY(same[i]);
				return Math.hypot(pt.x - x, pt.y - y) < 2;
			});
			const ds = new Set(paths.map((p) => p.getAttribute("d").split("C")[1].split(" ").slice(0, 2).join(" ")));
			S.symCell = keep;
			render();
			return { cell: c, galaxies: same, apart: ds.size === paths.length, through };
		}
		S.symCell = keep;
		render();
		return null;
	});
	check(fan && fan.apart && fan.through, `${name}: lines in one direction bend apart, each through its center (${JSON.stringify(fan)})`);
	// A new puzzle starts with nothing chosen: no axes' cell, no brush color.
	const fresh = await page.evaluate(() => {
		S.symCell = 5;
		S.brush = 0;
		render();
		const before = document.querySelectorAll("#board .symline").length;
		loadInput("cdcntdwd 5 5");
		return { before, symCell: S.symCell, brush: S.brush, lines: document.querySelectorAll("#board .symline").length };
	});
	check(fresh.before > 0 && fresh.symCell === null && fresh.brush === null && fresh.lines === 0, `${name}: a new puzzle drops the chosen cell and color (${JSON.stringify(fresh)})`);

	check(errors.length === 0, `${name}: no page errors ${errors.join(" | ")}`);
	await context.close();
}

/** Narrow phones with large text: nothing wraps or overflows. */
async function layout(browser) {
	for (const [label, opts, zoom] of [
		["Pixel 7", devices["Pixel 7"], 1],
		["Galaxy S8", devices["Galaxy S8"], 1],
		["Galaxy S8, large text", devices["Galaxy S8"], 1.2],
	]) {
		const context = await browser.newContext(opts);
		const page = await context.newPage();
		await page.goto(page_url + "#" + encodeURIComponent("cdcntdwd 5 5"));
		await page.waitForSelector("body[data-ready='1']");
		for (const lang of ["ru", "en"]) {
			const r = await page.evaluate(
				([lang, zoom]) => {
					document.querySelectorAll("dialog[open]").forEach((d) => d.close());
					document.documentElement.style.zoom = zoom;
					S.lang = lang;
					setTool("brush");
					applyTexts();
					const top = (id) => document.getElementById(id).getBoundingClientRect().top;
					const tools = document.querySelector("#tools").getBoundingClientRect();
					const help = [...document.querySelectorAll(".helprow button")].map((b) => b.getBoundingClientRect());
					return {
						oneRow: top("btn-undo") === top("btn-redo") && Math.abs(top("btn-undo") - tools.top) < 4,
						overflow: document.documentElement.scrollWidth - document.documentElement.clientWidth,
						helpFits: help.every((r) => r.right <= document.documentElement.clientWidth + 1),
					};
				},
				[lang, zoom],
			);
			check(r.oneRow && r.overflow <= 0 && r.helpFits, `layout ${label} ${lang}: tools and undo/redo on one row, help fits, no overflow (${JSON.stringify(r)})`);

			// The New game dialog: tabs on one row, uncut; width × height
			// never split, and next to the size unless the text is large.
			await page.click("#btn-new");
			await page.selectOption("#gen-size", "custom");
			const d = await page.evaluate(() => {
				const box = (el) => (typeof el === "string" ? document.querySelector(el) : el).getBoundingClientRect();
				const tabs = [...document.querySelectorAll("#dlg-new [data-tab] span")];
				const dlg = box("#dlg-new");
				return {
					tabsRow: new Set(tabs.map((s) => Math.round(box(s).top))).size === 1,
					tabsUncut: tabs.every((s) => s.scrollWidth <= s.clientWidth),
					whTogether: Math.abs(box("#gen-w").top - box("#gen-h").top) < 2,
					whNextToSize: Math.abs(box("#gen-w").top - box("#gen-size").top) < 6,
					inside: ["#gen-size", "#gen-h", "#gen-level", "#gen-go"].every((id) => box(id).right <= dlg.right),
				};
			});
			check(d.tabsRow && d.tabsUncut && d.whTogether && d.inside && (zoom > 1 || d.whNextToSize), `layout ${label} ${lang}: New game dialog fits (${JSON.stringify(d)})`);
			if (lang === "ru") await page.screenshot({ path: `/tmp/galaxies-ui/new-${label.replace(/[ ,]+/g, "-")}.png` });
			await page.evaluate(() => document.querySelectorAll("dialog[open]").forEach((dl) => dl.close()));

			// The rules: a picture of the example, the details folded.
			await page.click("#btn-rules");
			const rules = await page.evaluate(() => ({
				pictures: document.querySelectorAll("#rules-text .example svg").length,
				folded: !document.querySelector("#rules-text details").open,
				fits: document.querySelector("#dlg-rules").scrollWidth <= document.querySelector("#dlg-rules").clientWidth,
			}));
			check(rules.pictures === 2 && rules.folded && rules.fits, `layout ${label} ${lang}: rules show the example and fold the details (${JSON.stringify(rules)})`);
			await page.evaluate(() => document.querySelectorAll("dialog[open]").forEach((dl) => dl.close()));
		}
		await page.screenshot({ path: `/tmp/galaxies-ui/layout-${label.replace(/[ ,]+/g, "-")}.png` });
		await context.close();
	}
}

(async () => {
	const browser = await chromium.launch();
	await run(browser, "desktop", { viewport: { width: 1000, height: 1100 } });
	await run(browser, "phone", { ...devices["Pixel 7"] });
	await layout(browser);
	await browser.close();
	console.log(failures ? `${failures} FAILED` : "all passed");
	process.exit(failures ? 1 : 0);
})();
