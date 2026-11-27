# puzzle-galaxies.com: puzzle format (verified 2026-11-26)

The page source has `var task = '...'`, `puzzleWidth: W`, `puzzleHeight: H`, `hashedSolution: '...'`.
Sizes: `/?size=0..7` → 5x5/7x7/10x10/15x15 Normal/Hard; size=8 daily 20x20, 9 weekly 25x25, 10 monthly 30x30.

## task → centers
The grid has (2W-1) x (2H-1) positions in doubled coordinates: (2r, 2c) is the center of cell (r, c),
odd coordinates are edges/vertices. Decoding (from galaxies-*.js `parseTask`):

    e = 0
    for ch in task:
        if ch == 'z': e += 25; continue          # skip 25 positions, no center
        e += ord(ch) - ord('a')                  # 'a' = 0 skipped positions
        r, c = divmod(e, 2*W - 1)
        if r >= 2*H - 1: break
        center at (r, c); e += 1

## Solution check (offline)
`hashedSolution == md5(task + S)`, where S is a 'y'/'n' string (y = wall):
1. for each row boundary e = 1..H-1, for each column c = 0..W-1: wall between cells (e-1, c) and (e, c);
2. for each row r = 0..H-1, for each c = 1..W-1: wall between cells (r, c-1) and (r, c).

Verified on 5x5 `cdcntdwd` (proto/check_format.py): the brute-force solution matches the hash.
A galaxy may be a single cell (one occurs in that puzzle).
