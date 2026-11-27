# Fixpoint of simple static pruning: singleton domains, symmetry, reachability.
import sys
from collections import deque
exec(open(__file__.rsplit('/', 1)[0] + '/stats.py').read().split('for line in open')[0])

def run(w, h, cen):
    inb = lambda r, c: 0 <= r < h and 0 <= c < w
    K = len(cen)
    mir = lambda k, p: (cen[k][0] - p[0], cen[k][1] - p[1])
    dom = {(r, c): set(k for k in range(K) if inb(*mir(k, (r, c)))) for r in range(h) for c in range(w)}
    for k, (cr, cc) in enumerate(cen):
        for p in center_cells(cr, cc): dom[p] &= {k}
    rounds = 0
    while True:
        rounds += 1; changed = False
        for p, d in dom.items():           # symmetry: k in D(p) iff k in D(mirror)
            for k in list(d):
                if k not in dom[mir(k, p)]: d.discard(k); changed = True
        for k in range(K):                 # reachability from center within cells allowing k
            st = deque(center_cells(*cen[k])); seen = set(st)
            while st:
                r, c = st.popleft()
                for n in ((r+1,c),(r-1,c),(r,c+1),(r,c-1)):
                    if n in dom and k in dom[n] and n not in seen: seen.add(n); st.append(n)
            for p, d in dom.items():
                if k in d and p not in seen: d.discard(k); changed = True
        if not changed: break
    regions = [sum(1 for d in dom.values() if k in d) for k in range(K)]
    solved = sum(1 for d in dom.values() if len(d) == 1)
    return rounds, solved, max(regions), sorted(regions)[len(regions)//2], sum(len(d) for d in dom.values()), regions

for line in open(sys.argv[1]):
    label, w, h, task, _ = line.split(); w, h = int(w), int(h)
    cen = decode(task, w, h)
    rounds, solved, mx, med, tot, regions = run(w, h, cen)
    est = sum(n * ((n - 1) // 2) * 4 for n in regions)
    print(f"{label:11s} cells={w*h} fixed_by_fixpoint={solved} ({100*solved/(w*h):.0f}%) rounds={rounds} "
          f"sum|D|={tot} candidate_region_size: median={med} max={mx} layered_est={est}")
