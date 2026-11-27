# Estimate SAT instance sizes: domain sizes before/after static pruning.
import sys
from collections import deque
sys.path.insert(0, __file__.rsplit('/', 1)[0])

def decode(task, w, h):
    W = 2 * w - 1; pos, e = [], 0
    for ch in task:
        if ch == 'z': e += 25; continue
        e += ord(ch) - 97
        r, c = divmod(e, W)
        if r >= 2 * h - 1: break
        pos.append((r, c)); e += 1
    return pos

def center_cells(cr, cc):
    rs = [cr // 2] if cr % 2 == 0 else [cr // 2, cr // 2 + 1]
    cs = [cc // 2] if cc % 2 == 0 else [cc // 2, cc // 2 + 1]
    return [(r, c) for r in rs for c in cs]

for line in open(sys.argv[1]):
    label, w, h, task, _ = line.split(); w, h = int(w), int(h)
    cen = decode(task, w, h); K = len(cen)
    inb = lambda r, c: 0 <= r < h and 0 <= c < w
    fixed = {}
    for k, (cr, cc) in enumerate(cen):
        for p in center_cells(cr, cc): fixed[p] = k
    D0 = sum(1 for r in range(h) for c in range(w) for (cr, cc) in cen if inb(cr - r, cc - c))
    # allowed[k]: cells p where p and mirror are in grid and not fixed to another galaxy
    allowed = []
    for k, (cr, cc) in enumerate(cen):
        a = set()
        for r in range(h):
            for c in range(w):
                m = (cr - r, cc - c)
                if inb(*m) and fixed.get((r, c), k) == k and fixed.get(m, k) == k:
                    a.add((r, c))
        allowed.append(a)
    D1 = sum(len(a) for a in allowed)
    reach = []
    for k, (cr, cc) in enumerate(cen):
        a = allowed[k]; st = deque(center_cells(cr, cc)); seen = set(st)
        while st:
            r, c = st.popleft()
            for n in ((r+1,c),(r-1,c),(r,c+1),(r,c-1)):
                if n in a and n not in seen: seen.add(n); st.append(n)
        reach.append(seen)
    D2 = sum(len(s) for s in reach)
    dom = {}
    for k, s in enumerate(reach):
        for p in s: dom.setdefault(p, []).append(k)
    ds = sorted(len(v) for v in dom.values())
    orbits = sum((len(s) + sum(1 for (r, c) in s if (cen[k][0]-r, cen[k][1]-c) == (r, c))) // 2 for k, s in enumerate(reach))
    pairwise = sum(d*(d-1)//2 for d in ds)
    print(f"{label:11s} {w}x{h} cells={w*h} K={K} avg_galaxy={w*h/K:.1f} | "
          f"sum|D|: raw={D0} -center={D1} -reach={D2} | orbit_vars={orbits} | "
          f"|D(p)| median={ds[len(ds)//2]} max={ds[-1]} | AMO pairwise clauses={pairwise}")
