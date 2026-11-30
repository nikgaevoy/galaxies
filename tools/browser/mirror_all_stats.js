// One "Mirror all" on an empty board, for puzzles of the old and the new
// generator and of the site corpus: the share of cells colored (closed areas),
// of the solution's walls placed and of galaxies closed.
// Usage: node tools/browser/mirror_all_stats.js
const { chromium } = require("playwright");
const fs = require("fs");
const path = require("path");
const url = "file://" + path.resolve(__dirname, "../../dist/galaxies.html");
(async () => {
	const browser = await chromium.launch();
	const page = await browser.newPage();
	page.on("pageerror", (e) => console.log("page error", String(e)));
	await page.goto(url + "#" + encodeURIComponent("cdcntdwd 5 5"));
	await page.waitForSelector("body[data-ready='1']");
	await page.evaluate(() => document.querySelectorAll("dialog[open]").forEach((d) => d.close()));
	// Measures the puzzle `req` (a generate or load request).
	const measure = (reqs) =>
		page.evaluate((reqs) => {
			const rows = [];
			for (const req of reqs) {
				const r = api(req);
				if (r.error) return r.error;
				setPuzzle(r);
				mirrorAll();
				const owner = galaxyFills();
				const n = S.p.width * S.p.height;
				const sizes = new Map();
				S.p.owner.forEach((k) => sizes.set(k, (sizes.get(k) || 0) + 1));
				const closed = completedGalaxies(owner);
				const walls = S.p.walls.filter(Boolean).length;
				const placed = S.p.walls.filter((w, e) => w && hasWall(e)).length;
				const wrong = S.p.walls.filter((w, e) => !w && hasWall(e)).length;
				const big = [...sizes.keys()].filter((k) => sizes.get(k) > 1);
				rows.push({
					cells: owner.filter((k) => k >= 0).length / n,
					walls: placed / walls,
					galaxies: closed.size / S.p.centers.length,
					bigClosed: big.filter((k) => closed.has(k)).length / Math.max(1, big.length),
					singles: (S.p.centers.length - big.length) / S.p.centers.length,
					wrong,
				});
			}
			return rows;
		}, reqs);
	const pct = (rows, key) => (100 * rows.reduce((a, r) => a + r[key], 0) / rows.length).toFixed(0).padStart(3) + "%";
	const show = (label, rows) =>
		console.log(
			`${label.padEnd(30)} n=${String(rows.length).padStart(2)}  cells ${pct(rows, "cells")}  walls ${pct(rows, "walls")}  galaxies ${pct(rows, "galaxies")}` +
				`  (galaxies >1 cell ${pct(rows, "bigClosed")}; singles ${pct(rows, "singles")} of galaxies)  wrong walls ${rows.reduce((a, r) => a + r.wrong, 0)}`,
		);
	const name = { local: "лёгкий", connectivity: "средний", trial: "сложный", search: "очень сложный" };
	for (const [size, difficulty, n] of [[10, "local", 20], [10, "connectivity", 20], [10, "trial", 20], [10, "search", 20], [15, "trial", 10], [15, "search", 10], [20, "search", 6], [30, "search", 4]]) {
		for (const merge of [false, true]) {
			const reqs = [];
			for (let seed = 1; seed <= n; seed++) reqs.push({ cmd: "generate", width: size, height: size, difficulty, merge, seed });
			const rows = await measure(reqs);
			if (typeof rows === "string") throw new Error(rows);
			show(`${size}x${size} ${name[difficulty]} ${merge ? "новый" : "старый"}`, rows);
		}
	}
	// The site's puzzles, by label.
	const byLabel = new Map();
	for (const file of ["corpus.txt", "corpus_site2.txt"]) {
		for (const line of fs.readFileSync(path.resolve(__dirname, "../..", file), "utf8").split("\n")) {
			const f = line.trim().split(/\s+/);
			if (f.length < 4 || !/^(\d+x\d+)-/.test(f[0])) continue;
			const label = "сайт " + f[0];
			if (!byLabel.has(label)) byLabel.set(label, []);
			byLabel.get(label).push({ cmd: "load", input: `${f[3]} ${f[1]} ${f[2]}` });
		}
	}
	for (const [label, reqs] of byLabel) show(label, await measure(reqs));
	await browser.close();
})();
