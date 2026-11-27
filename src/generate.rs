//! Generating puzzles with a unique solution.
//!
//! A random partition of the grid into symmetric galaxies gives the centers.
//! While the puzzle has another solution, a galaxy of the intended solution
//! is split where the two solutions differ. Attempts are repeated to hit the
//! requested difficulty.

use crate::{
	assist::{self, Difficulty},
	puzzle::{Puzzle, Solution},
	search,
};

/// A small xorshift generator.
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
	pub fn new(seed: u64) -> Self {
		Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
	}

	pub fn next_u64(&mut self) -> u64 {
		let mut x = self.0;
		x ^= x << 13;
		x ^= x >> 7;
		x ^= x << 17;
		self.0 = x;
		x.wrapping_mul(0x2545_F491_4F6C_DD1D)
	}

	/// A number in `0..n`.
	pub fn below(&mut self, n: usize) -> usize {
		(self.next_u64() % n as u64) as usize
	}
}

/// The difficulty of a puzzle with known solution (see [`assist::rate`]).
pub fn rate(p: &Puzzle, _solution: &Solution) -> Difficulty {
	assist::rate(p)
}

/// Generates a `width` x `height` puzzle with a unique solution, as close to
/// `target` difficulty as a bounded number of attempts gets.
pub fn generate(width: usize, height: usize, target: Difficulty, seed: u64) -> Puzzle {
	let mut rng = Rng::new(seed);
	// Attempts take milliseconds; bound them by the size of the grid.
	let mut attempts = (60_000 / (width * height)).clamp(20, 300);
	if target == Difficulty::Local && width * height > 200 {
		// Big puzzles almost always need connectivity somewhere.
		attempts = 10;
	}
	let sizes: &[usize] = match target {
		Difficulty::Local => &[3, 4, 5, 6],
		Difficulty::Connectivity => &[6, 8, 10],
		_ => &[10, 14, 18, 24],
	};
	// Ranked by distance from the target, then by single-cell galaxies.
	let mut best: Option<((u32, usize), Puzzle)> = None;
	let mut extra = attempts / 4;
	for attempt in 0..attempts {
		let max_size = sizes[attempt % sizes.len()];
		let partition = random_partition(width, height, max_size, &mut rng);
		let Some((p, owner)) = make_unique(width, height, partition, &mut rng) else {
			continue;
		};
		let d = assist::rate(&p);
		let miss = (d as i32 - target as i32).unsigned_abs();
		let mut sizes_of = vec![0usize; p.num_galaxies()];
		for &k in &owner {
			sizes_of[k] += 1;
		}
		let singles = sizes_of.iter().filter(|&&n| n == 1).count();
		let score = (miss, singles);
		if best.as_ref().is_none_or(|(b, _)| score < *b) {
			best = Some((score, p));
		}
		if best.as_ref().is_some_and(|((m, _), _)| *m == 0) {
			// On target: a few more tries for nicer galaxies.
			if extra == 0 {
				break;
			}
			extra -= 1;
		}
	}
	best.map(|(_, p)| p).unwrap_or_else(|| {
		// Every cell its own galaxy: always unique.
		let centers = (0..height).flat_map(|r| (0..width).map(move |c| (2 * r, 2 * c))).collect();
		Puzzle::new(width, height, centers).unwrap()
	})
}

/// A random partition into symmetric connected galaxies; returns the
/// galaxy centers (doubled coordinates) and the owner of each cell.
fn random_partition(width: usize, height: usize, max_size: usize, rng: &mut Rng) -> (Vec<(usize, usize)>, Vec<usize>) {
	let n = width * height;
	let mut owner = vec![usize::MAX; n];
	let mut centers = Vec::new();
	let free = |owner: &[usize], r: usize, c: usize| r < height && c < width && owner[r * width + c] == usize::MAX;
	let mut order: Vec<usize> = (0..n).collect();
	for i in (1..n).rev() {
		order.swap(i, rng.below(i + 1));
	}
	for &start in &order {
		if owner[start] != usize::MAX {
			continue;
		}
		let (r, c) = (start / width, start % width);
		// Candidate centers touching the start cell, whose cells are free.
		let mut options: Vec<(usize, usize)> = vec![(2 * r, 2 * c)];
		for (dr, dc) in [(0, 1), (1, 0)] {
			for back in [false, true] {
				let (r2, c2) = if back { (r.wrapping_sub(dr), c.wrapping_sub(dc)) } else { (r + dr, c + dc) };
				if free(&owner, r2, c2) {
					options.push((r + r2, c + c2));
				}
			}
		}
		for (dr, dc) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
			let (r0, c0) = (r.wrapping_sub(dr), c.wrapping_sub(dc));
			if free(&owner, r0, c0) && free(&owner, r0 + 1, c0) && free(&owner, r0, c0 + 1) && free(&owner, r0 + 1, c0 + 1) {
				options.push((2 * r0 + 1, 2 * c0 + 1));
			}
		}
		let center = options[rng.below(options.len())];
		let k = centers.len();
		centers.push(center);
		let (cr, cc) = center;
		let mirror = |cell: usize| -> Option<usize> {
			let (r, c) = (cell / width, cell % width);
			let (mr, mc) = (cr.checked_sub(r)?, cc.checked_sub(c)?);
			(mr < height && mc < width).then_some(mr * width + mc)
		};
		let mut region: Vec<usize> = Vec::new();
		let rows = if cr % 2 == 0 { cr / 2..cr / 2 + 1 } else { cr / 2..cr / 2 + 2 };
		for rr in rows {
			let cols = if cc % 2 == 0 { cc / 2..cc / 2 + 1 } else { cc / 2..cc / 2 + 2 };
			for ccol in cols {
				region.push(rr * width + ccol);
			}
		}
		for &cell in &region {
			owner[cell] = k;
		}
		let target = 1 + rng.below(max_size);
		while region.len() < target {
			let mut frontier: Vec<usize> = Vec::new();
			for &cell in &region {
				let (r, c) = (cell / width, cell % width);
				for (nr, nc) in [(r.wrapping_sub(1), c), (r + 1, c), (r, c.wrapping_sub(1)), (r, c + 1)] {
					if free(&owner, nr, nc) {
						let x = nr * width + nc;
						if let Some(m) = mirror(x)
							&& owner[m] == usize::MAX
							&& !frontier.contains(&x)
						{
							frontier.push(x);
						}
					}
				}
			}
			if frontier.is_empty() {
				break;
			}
			let x = frontier[rng.below(frontier.len())];
			let m = mirror(x).unwrap();
			owner[x] = k;
			owner[m] = k;
			region.push(x);
			if m != x {
				region.push(m);
			}
		}
	}
	(centers, owner)
}

/// Adds centers until the puzzle with the partition's centers has a unique
/// solution (the partition itself).
fn make_unique(width: usize, height: usize, partition: (Vec<(usize, usize)>, Vec<usize>), rng: &mut Rng) -> Option<(Puzzle, Vec<usize>)> {
	let (mut centers, mut owner) = partition;
	for _ in 0..4 * width * height {
		let p = Puzzle::new(width, height, centers.clone()).ok()?;
		let found = search::solve(&p, &[], 2);
		let other = found.solutions.into_iter().find(|s| s.owner != owner);
		let Some(other) = other else {
			return Some((p, owner));
		};
		// Cells where the other solution differs; split one off its galaxy.
		let mut diff: Vec<usize> = (0..owner.len()).filter(|&c| other.owner[c] != owner[c]).collect();
		for i in (1..diff.len()).rev() {
			diff.swap(i, rng.below(i + 1));
		}
		let mut split = false;
		for &cell in &diff {
			if split_off(width, height, &mut centers, &mut owner, cell) {
				split = true;
				break;
			}
		}
		if !split {
			return None;
		}
	}
	None
}

/// Makes `cell` and its mirror single-cell galaxies if the rest of their
/// galaxy stays connected (and keeps its center).
fn split_off(width: usize, height: usize, centers: &mut Vec<(usize, usize)>, owner: &mut [usize], cell: usize) -> bool {
	let k = owner[cell];
	let (cr, cc) = centers[k];
	let (r, c) = (cell / width, cell % width);
	let m = (cr - r) * width + (cc - c);
	let center_cell = |x: usize| {
		let (xr, xc) = (x / width, x % width);
		(2 * xr).abs_diff(cr) <= 1 && (2 * xc).abs_diff(cc) <= 1
	};
	if center_cell(cell) {
		return false;
	}
	let rest: Vec<usize> = (0..owner.len()).filter(|&x| owner[x] == k && x != cell && x != m).collect();
	// Connected?
	let mut seen = vec![false; owner.len()];
	let mut stack = vec![rest[0]];
	seen[rest[0]] = true;
	let mut count = 0;
	while let Some(x) = stack.pop() {
		count += 1;
		let (xr, xc) = (x / width, x % width);
		for (nr, nc) in [(xr.wrapping_sub(1), xc), (xr + 1, xc), (xr, xc.wrapping_sub(1)), (xr, xc + 1)] {
			if nr < height && nc < width {
				let y = nr * width + nc;
				if !seen[y] && owner[y] == k && y != cell && y != m {
					seen[y] = true;
					stack.push(y);
				}
			}
		}
	}
	if count != rest.len() {
		return false;
	}
	for x in [cell, m] {
		owner[x] = centers.len();
		centers.push((2 * (x / width), 2 * (x % width)));
		if m == cell {
			break;
		}
	}
	true
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn generated_puzzles_are_unique() {
		for seed in 1..15 {
			for (w, h, d) in [(5, 5, Difficulty::Local), (7, 7, Difficulty::Connectivity), (10, 8, Difficulty::Trial)] {
				let p = generate(w, h, d, seed);
				assert_eq!(search::solve(&p, &[], 2).solutions.len(), 1, "seed {seed} {w}x{h}");
			}
		}
	}
}
