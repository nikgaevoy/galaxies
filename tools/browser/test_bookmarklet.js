// Runs the bookmarklet on the real puzzle-galaxies.com page (one page load,
// third-party requests blocked) and checks the code it produces.
// Usage: node tools/browser/test_bookmarklet.js
const { chromium } = require("playwright");
const fs = require("fs");
const path = require("path");

(async () => {
	const html = fs.readFileSync(path.resolve(__dirname, "../../dist/galaxies.html"), "utf8");
	const bookmarklet = JSON.parse(html.match(/const BOOKMARKLET = (".*?");\n/)[1]);
	const browser = await chromium.launch();
	const page = await browser.newPage();
	await page.route("**/*", (route) => {
		const u = route.request().url();
		if (u.includes("puzzle-galaxies.com") || u.includes("cloudfront.net")) route.continue();
		else route.abort();
	});
	await page.goto("https://www.puzzle-galaxies.com/?size=4", { waitUntil: "domcontentloaded" });
	await page.waitForFunction(() => window.Game && window.Game.currentState && window.Game.currentState.cellHorizontalStatus, null, { timeout: 30000 });
	const info = await page.evaluate(() => ({ task: window.task, w: Game.getSetting("puzzleWidth"), h: Game.getSetting("puzzleHeight") }));
	console.log("page:", JSON.stringify(info));
	// Two marks: a line above cell (1,0) and a cross left of cell (0,1).
	await page.evaluate(() => {
		Game.currentState.cellHorizontalStatus[1][0] = 1;
		Game.currentState.cellVerticalStatus[0][1] = 2;
	});
	const code = await page.evaluate((src) => {
		let got = null;
		window.prompt = (_, v) => (got = v);
		window.alert = () => {};
		Object.defineProperty(navigator, "clipboard", { value: { writeText: (v) => ((got = v), Promise.resolve()) } });
		new Function(decodeURIComponent(src.replace(/^javascript:/, "")))();
		return new Promise((r) => setTimeout(() => r(got), 200));
	}, bookmarklet);
	console.log("code:", code && code.slice(0, 80) + "...");
	const [, w, h, task, progress] = code.split(":");
	let ok = +w === info.w && +h === info.h && task === info.task;
	// Edge 0 is between cells (0,0) and (1,0); the first horizontal-pair edge is between (0,0) and (0,1).
	const firstPair = (info.h - 1) * info.w;
	ok = ok && progress[0] === "1" && progress[firstPair] === "2" && progress.replace(/0/g, "").length === 2;
	console.log(ok ? "bookmarklet ok" : "bookmarklet FAILED");
	await browser.close();
	process.exit(ok ? 0 : 1);
})();
