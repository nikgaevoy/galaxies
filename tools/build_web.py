"""Builds dist/galaxies.html: the web helper with CSS, JS and WASM inlined.

Usage: python3 tools/build_web.py   (from the repository root)
"""
import base64
import hashlib
import json
import shutil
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

# The single file to send around.
out = root / 'dist/galaxies.html'
out.parent.mkdir(exist_ok=True)
out.write_text(html.replace('<!--PWA-->', ''))
print(f'{out}: {len(html) / 1024:.0f} KiB (wasm {len(wasm) / 1024:.0f} KiB)')

# The installable site (GitHub Pages): manifest, icons, offline service worker.
pwa = web / 'pwa'
site = root / 'dist/site'
site.mkdir(exist_ok=True)
head = '\n'.join([
    '<link rel="manifest" href="manifest.webmanifest">',
    '<meta name="theme-color" content="#2f6fdf">',
    '<link rel="icon" href="icon-192.png">',
    '<link rel="apple-touch-icon" href="icon-192.png">',
    '<script>if ("serviceWorker" in navigator && (location.protocol === "https:" || location.hostname === "localhost")) navigator.serviceWorker.register("sw.js");</script>',
])
page = html.replace('<!--PWA-->', head)
(site / 'index.html').write_text(page)
version = hashlib.sha256(page.encode()).hexdigest()[:12]
(site / 'sw.js').write_text((pwa / 'sw.js').read_text().replace('/*VERSION*/', version))
for name in ['manifest.webmanifest', 'icon-192.png', 'icon-512.png', 'icon-maskable-512.png']:
    shutil.copyfile(pwa / name, site / name)
print(f'{site}/: index.html, sw.js (version {version}), manifest and icons')
