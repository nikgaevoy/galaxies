const { chromium } = require('playwright');
(async () => { const b = await chromium.launch(); const p = await b.newPage(); await p.setContent('<h1>hi</h1>'); console.log('browser ok', await p.innerText('h1'), b.version()); await b.close(); })().catch(e => { console.error(String(e).slice(0, 600)); process.exit(1); });
