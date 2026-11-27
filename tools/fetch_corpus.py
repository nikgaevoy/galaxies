"""Fetch random puzzles from puzzle-galaxies.com into a corpus file.

Each output line: label width height task hashedSolution
Usage: python3 -I fetch_corpus.py OUT [PER_SIZE [SIZES]]
SIZES is a comma-separated list of the site's size numbers (0-10), all by default.
"""
import re
import sys
import time
import urllib.request

LABELS = ['5x5-normal', '5x5-hard', '7x7-normal', '7x7-hard', '10x10-normal', '10x10-hard',
          '15x15-normal', '15x15-hard', 'daily', 'weekly', 'monthly']


def fetch(size):
    req = urllib.request.Request(f'https://www.puzzle-galaxies.com/?size={size}',
                                 headers={'User-Agent': 'galaxies-solver-research'})
    page = urllib.request.urlopen(req, timeout=30).read().decode()
    task = re.search(r"var task = '([^']*)'", page).group(1)
    w = re.search(r'puzzleWidth: (\d+)', page).group(1)
    h = re.search(r'puzzleHeight: (\d+)', page).group(1)
    hashed = re.search(r"hashedSolution: '([^']*)'", page).group(1)
    return w, h, task, hashed


def main():
    out, per_size = sys.argv[1], int(sys.argv[2]) if len(sys.argv) > 2 else 10
    wanted = set(map(int, sys.argv[3].split(','))) if len(sys.argv) > 3 else set(range(len(LABELS)))
    seen = set()
    with open(out, 'a') as f:
        for size, label in enumerate(LABELS):
            if size not in wanted:
                continue
            # Specials are one puzzle per day/week/month.
            for _ in range(1 if size >= 8 else per_size):
                w, h, task, hashed = fetch(size)
                if task not in seen:
                    seen.add(task)
                    f.write(f'{label} {w} {h} {task} {hashed}\n')
                    f.flush()
                time.sleep(2)


main()
