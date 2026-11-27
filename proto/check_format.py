# Quick format check: decode task, brute-force solve, compare md5 with hashedSolution.
import hashlib, sys

def decode(task, w, h):
    W = 2 * w - 1
    pos, e = [], 0
    for ch in task:
        if ch == 'z':
            e += 25
            continue
        e += ord(ch) - 97
        r, c = divmod(e, W)
        if r >= 2 * h - 1:
            break
        pos.append((r, c))
        e += 1
    return pos

def solve(w, h, centers):
    owner = [[-1] * w for _ in range(h)]
    cells = [(r, c) for r in range(h) for c in range(w)]
    sols = []
    def connected(g):
        cs = {(r, c) for r, c in cells if owner[r][c] == g}
        if not cs: return False
        st = [next(iter(cs))]; seen = {st[0]}
        while st:
            r, c = st.pop()
            for dr, dc in ((1,0),(-1,0),(0,1),(0,-1)):
                n = (r+dr, c+dc)
                if n in cs and n not in seen:
                    seen.add(n); st.append(n)
        return len(seen) == len(cs)
    def rec(i):
        while i < len(cells) and owner[cells[i][0]][cells[i][1]] != -1:
            i += 1
        if i == len(cells):
            if all(connected(g) for g in range(len(centers))):
                sols.append([row[:] for row in owner])
            return
        r, c = cells[i]
        for g, (cr, cc) in enumerate(centers):
            mr, mc = cr - r, cc - c   # cell (r,c) is (2r,2c) in doubled coords; mirror = 2*center - cell
            if not (0 <= mr < h and 0 <= mc < w): continue
            if (mr, mc) != (r, c) and owner[mr][mc] != -1: continue
            owner[r][c] = owner[mr][mc] = g
            rec(i + 1)
            owner[r][c] = owner[mr][mc] = -1
    rec(0)
    return sols

def serialize(owner, w, h):
    s = ''
    for e in range(1, h):
        for c in range(w):
            s += 'y' if owner[e-1][c] != owner[e][c] else 'n'
    for r in range(h):
        for c in range(1, w):
            s += 'y' if owner[r][c-1] != owner[r][c] else 'n'
    return s

task, w, h, hashed = sys.argv[1], int(sys.argv[2]), int(sys.argv[3]), sys.argv[4]
centers = decode(task, w, h)
print('centers (doubled coords):', centers)
sols = solve(w, h, centers)
print('solutions found:', len(sols))
for sol in sols:
    for row in sol:
        print(' '.join('%x' % g for g in row))
    md = hashlib.md5((task + serialize(sol, w, h)).encode()).hexdigest()
    print('md5', md, 'MATCH' if md == hashed else 'no match')
