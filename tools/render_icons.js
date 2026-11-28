// Renders web/pwa/icon.svg to the PNG icons of the installable page.
// Usage: node tools/render_icons.js
const { chromium } = require("./browser/node_modules/playwright");
const fs = require("fs");
const path = require("path");

(async () => {
	const dir = path.resolve(__dirname, "../web/pwa");
	const svg = fs.readFileSync(path.join(dir, "icon.svg"), "utf8");
	const browser = await chromium.launch();
	const page = await browser.newPage();
	for (const [name, size, maskable] of [
		["icon-192.png", 192, false],
		["icon-512.png", 512, false],
		["icon-maskable-512.png", 512, true],
	]) {
		await page.setViewportSize({ width: size, height: size });
		// A maskable icon fills the square; its content stays in the safe 80% circle.
		const body = maskable
			? `<div style="width:${size}px;height:${size}px;background:#f6f4ef;display:flex;align-items:center;justify-content:center"><div style="width:${size * 0.8}px;height:${size * 0.8}px">${svg.replace('rx="22"', 'rx="0"')}</div></div>`
			: `<div style="width:${size}px;height:${size}px">${svg}</div>`;
		await page.setContent(`<html><body style="margin:0;background:transparent">${body}<style>svg{width:100%;height:100%;display:block}</style></body></html>`);
		await page.screenshot({ path: path.join(dir, name), omitBackground: !maskable });
		console.log(name);
	}
	await browser.close();
})();
