# Galaxies: plan of the player helper

Goal agreed with the user (2026-11-27): a standalone, self-contained HTML page (Rust core compiled to
WASM, embedded) to play Galaxies with a helper. It must work on Android phones (opened as a file from
Telegram, touch input) and on desktop (mouse, keyboard). UI is bilingual: RU/EN with a switch.

Features the user asked for:
- **Errors, by button, two kinds:**
  1. "tail": the first wrong move in the history and every move after it, highlighted *without*
     singling out which of them are wrong (fewer spoilers); plus "roll back to before the error".
  2. "contradiction by the rules": a minimal set of the player's marks that together violate the
     rules, and the chain of deductions leading to the contradiction.
- **Stepped hints:** 1) where to look (highlight an area), 2) what follows (a wall / no-wall),
  3) why (highlight the premises + short text). Each level on request.
- **Puzzle sources:** paste a puzzle-galaxies.com task (+ size) or a puzz.link URL; a bookmarklet that
  grabs the puzzle (and progress) on puzzle-galaxies.com; an own generator with unique solutions.

The user returns around 2026-11-27 07:40 UTC. When the final result is ready earlier, send it with
`tg-send dist/galaxies.html -c "..."` (tg-send only sends files) and stop the loop.

## Architecture

- `src/` core, pure Rust (must build for wasm32-unknown-unknown): puzzle + formats, propagation
  engine with recorded reasons, search-based solver (uniqueness), hints, error analysis, generator.
- CaDiCaL (pindakaas) stays as a native-only cargo feature `sat` for cross-checking and benches.
- `wasm/` cdylib with a tiny C-ABI + JSON API (no wasm-bindgen needed).
- `web/` HTML/CSS/JS; `tools/build_web.py` inlines JS, CSS and the base64 WASM into
  `dist/galaxies.html`.
- UI tests with Playwright: `tools/browser/` (npm playwright + headless chromium are installed).

## Steps (update the status as you go)

1. [x] Split features: `sat` (pindakaas) optional; core builds for wasm32.
2. [x] Propagation engine with reasons (domains per cell; rules: centers, symmetry, mirror of fixed
       cells, reachability, articulation points, player's walls / X). Shared by preprocessing,
       solver, hints and errors. Tests against the corpus.
3. [x] Pure-Rust solver: propagation + DFS; count solutions up to 2. Cross-check with CaDiCaL.
4. [x] Hint engine: from a player state (walls/X), find the easiest derivable unmarked wall/X with
       level (local rules < connectivity < trial) and an explanation (premises, text RU/EN).
5. [x] Error analysis: tail (first wrong move in history) and minimal contradiction (deletion-based
       MUS over marks, deduction chain).
6. [x] Formats: puzz.link tentaisho import/export; bookmarklet code format.
7. [x] WASM API + web UI (board, input, undo/redo, buttons, highlights, RU/EN, localStorage, win).
8. [x] Bookmarklet for puzzle-galaxies.com, tested with Playwright on the real site (sparingly).
9. [x] Generator (unique solution, size, difficulty by hint levels).
10. [x] Polish: mobile layout, screenshots checked, README with usage; send to Telegram.

## Log
- 02:14 step 1 done: feature `sat` optional, `wasm/` crate builds for wasm32.
- 02:19 steps 2-3 done: `engine.rs` (bitset domains, reasons, undo; rules incl. reachability and
  articulation points), `search.rs` (binary DFS). Corpus: local rules solve 14/83, + connectivity
  73/83; search solves all 83 uniquely with matching hashes in 0.12 s total.
- 02:22 steps 4-5 done: `assist.rs`. Playing all 80 corpus puzzles up to 15x15 by hints only: 14200
  hints, all right (local 12915, connectivity 1258, trial 27, search 0), slowest 23 ms native.
  Contradictions: deletion-based minimal mark sets, checked by search. The tail is done in JS.
- 02:31 step 6 done: `formats.rs`: site task encode/decode, puzz.link tentaisho decode/encode
  (mirrors pzprjs decodeDot/encodeDot; empty cells rejected), code `galaxies:W:H:TASK[:PROGRESS]`.
- 02:36 step 7 done (and a first generator, step 9): `wasm/` JSON API, `web/` UI, `tools/build_web.py`
  -> dist/galaxies.html (371 KiB). Playwright test `tools/browser/test_ui.js` (desktop + Pixel 7) passes.
  Fixed an engine bug found by the UI test: cells fixed by geometry never triggered the wall rule.
- 02:40 step 8 done: bookmarklet checked on the real site (`tools/browser/test_bookmarklet.js`, one
  page load, third-party requests blocked). Contradiction fallback no longer searches: with a unique
  solution a single wrong mark is already contradictory.
- 02:46 generator: more attempts, galaxy sizes cycle per difficulty (wasm: 20x20 hard in ~60 ms).
  Explanations: closed-region rule, center steps hidden, steps link to premise steps; the UI shows
  an explanation as a tree (conclusion, numbered premises with "why?", back). Median 6 steps.
- 02:50 step 9 done: generator prefers fewer single-cell galaxies; wall explanations use 2 premises when
  a cell is known; long premise lists fold; README.md written.
- 02:52 step 10 done: contradictions explained as "the cell can only be in X, yet not in X" (two
  premises), dialog layout fixed, RU/EN and dark-mode screenshots checked. All tests pass. Sent to Telegram.
