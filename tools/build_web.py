"""Builds dist/galaxies.html: the web helper with CSS, JS and WASM inlined.

Usage: python3 tools/build_web.py   (from the repository root)
"""
import base64
import json
import pathlib
import re
import subprocess

root = pathlib.Path(__file__).resolve().parent.parent
subprocess.run(['cargo', 'build', '-p', 'galaxies-wasm', '--target', 'wasm32-unknown-unknown', '--profile', 'wasm'],
               cwd=root, check=True)
wasm = (root / 'target/wasm32-unknown-unknown/wasm/galaxies_wasm.wasm').read_bytes()
web = root / 'web'

bookmarklet = (web / 'bookmarklet.js').read_text()
bookmarklet = re.sub(r'/\*.*?\*/', '', bookmarklet, flags=re.S)
bookmarklet = 'javascript:' + re.sub(r'\s+', ' ', bookmarklet).strip()

html = (web / 'index.html').read_text()
parts = {
    '/*STYLE*/': (web / 'style.css').read_text(),
    '/*WASM*/': base64.b64encode(wasm).decode(),
    '/*BOOKMARKLET*/""': json.dumps(bookmarklet),
    '/*APP*/': (web / 'i18n.js').read_text() + '\n' + (web / 'app.js').read_text(),
}
for key, value in parts.items():
    assert key in html, key
    html = html.replace(key, value, 1)

out = root / 'dist/galaxies.html'
out.parent.mkdir(exist_ok=True)
out.write_text(html)
print(f'{out}: {len(html) / 1024:.0f} KiB (wasm {len(wasm) / 1024:.0f} KiB)')
