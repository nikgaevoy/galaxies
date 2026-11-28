//! Generating puzzles with a unique solution.
//!
//! A random partition of the grid into symmetric galaxies gives the centers.
//! While the puzzle has another solution, the galaxies where the two
//! solutions differ are dissolved and regrown; as a last resort a galaxy is
//! split into single cells. Attempts are repeated to hit the requested
//! difficulty.

use std::collections::HashSet;

use crate::{
	assist::{self, Difficulty, Grade},
	puzzle::{Puzzle, Solution},
	search,
};

const FREE: usize = usize::MAX;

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

	/// True with probability `percent` / 100.
	pub fn chance(&mut self, percent: usize) -> bool {
		self.below(100) < percent
	}
}

/// The difficulty of a puzzle with known solution (see [`assist::rate`]).
pub fn rate(p: &Puzzle, _solution: &Solution) -> Difficulty {
	assist::rate(p)
}

/// How galaxies grow.
#[derive(Clone, Copy, Debug)]
struct Shape {
	/// Upper bound of a galaxy's size (cells); the actual target is random.
	max_size: usize,
	/// Chance (percent) to keep growing next to the last added cell, which
	/// makes long winding arms.
	snake: usize,
	/// Whether a galaxy may grow around other cells.
	holes: bool,
}

/// Generates a `width` x `height` puzzle with a unique solution, as close to
/// `target` difficulty as a bounded number of attempts gets. A `Search`
/// target asks for the hardest puzzle found.
pub fn generate(width: usize, height: usize, target: Difficulty, seed: u64) -> Puzzle {
	generate_with(width, height, target, seed, Options::default())
}

/// Generator settings.
#[derive(Clone, Copy, Debug)]
pub struct Options {
	/// Times as many attempts at a `Search` target.
	pub effort: usize,
	/// Whether a galaxy may surround other galaxies (have holes).
	pub holes: bool,
}

impl Default for Options {
	fn default() -> Self {
		Options { effort: 1, holes: true }
	}
}

/// [`generate`] with `effort` times as many attempts at a `Search` target.
pub fn generate_with_effort(width: usize, height: usize, target: Difficulty, seed: u64, effort: usize) -> Puzzle {
	generate_with(width, height, target, seed, Options { effort, ..Options::default() })
}

/// [`generate`] with settings.
pub fn generate_with(width: usize, height: usize, target: Difficulty, seed: u64, options: Options) -> Puzzle {
	let effort = options.effort;
	let mut rng = Rng::new(seed);
	let cells = width * height;
	// Attempts take milliseconds; bound them by the size of the grid.
	let mut attempts = (60_000 / cells).clamp(20, 300);
	if target == Difficulty::Local && cells > 200 {
		// Big puzzles almost always need connectivity somewhere.
		attempts = 10;
	}
	if target == Difficulty::Search {
		// Very hard puzzles are rare on small grids, where attempts are cheap;
		// on big grids each attempt takes a while (seconds in a browser).
		attempts = if cells <= 400 {
			(effort * 20_000 / cells).clamp(20, 300 * effort)
		} else {
			(effort * 6_000 / cells).clamp(4, 60 * effort)
		};
	}
	let shapes: &[Shape] = match target {
		Difficulty::Local => &[Shape { max_size: 3, snake: 0, holes: true }, Shape { max_size: 5, snake: 0, holes: true }, Shape { max_size: 6, snake: 30, holes: true }],
		Difficulty::Connectivity => &[Shape { max_size: 6, snake: 30, holes: true }, Shape { max_size: 8, snake: 50, holes: true }, Shape { max_size: 10, snake: 50, holes: true }],
		Difficulty::Trial => &[Shape { max_size: 12, snake: 60, holes: true }, Shape { max_size: 18, snake: 70, holes: true }, Shape { max_size: 24, snake: 60, holes: true }],
		Difficulty::Search => &[Shape { max_size: 24, snake: 75, holes: true }, Shape { max_size: 40, snake: 80, holes: true }, Shape { max_size: 60, snake: 85, holes: true }],
	};
	// Ranked by distance from the target, then by single-cell galaxies.
	let mut best: Option<((u32, i64), Puzzle)> = None;
	// On target: a few more tries for nicer galaxies (none for very hard:
	// those attempts are the costly ones).
	let mut extra = if target == Difficulty::Search { 0 } else { attempts / 4 };
	for attempt in 0..attempts {
		let shape = Shape { holes: options.holes, ..shapes[attempt % shapes.len()] };
		let Some((p, owner)) = attempt_puzzle(width, height, shape, &mut rng) else {
			continue;
		};
		if !options.holes && (0..p.num_galaxies()).any(|k| has_hole(width, height, &owner, k)) {
			continue;
		}
		let (d, trials) = assist::rate_detail(&p);
		let singles = singles(&p, &owner) as i64;
		let want = match target {
			Difficulty::Local => Grade::Easy,
			Difficulty::Connectivity => Grade::Medium,
			Difficulty::Trial => Grade::Hard,
			Difficulty::Search => Grade::VeryHard,
		};
		let miss = (assist::grade(d, trials) as i32 - want as i32).unsigned_abs();
		let score = if target == Difficulty::Search {
			// Very hard, and the harder the better.
			(miss, -(trials as i64) * 4 - if d == Difficulty::Search { 1000 } else { 0 } + singles)
		} else {
			(miss, singles)
		};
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

/// One random puzzle with a unique solution, and that solution's owners.
fn attempt_puzzle(width: usize, height: usize, shape: Shape, rng: &mut Rng) -> Option<(Puzzle, Vec<usize>)> {
	let mut owner = vec![FREE; width * height];
	let mut centers = Vec::new();
	fill(width, height, &mut owner, &mut centers, shape, rng);
	make_unique(width, height, centers, owner, shape, rng)
}

/// Whether galaxy `k` surrounds cells of other galaxies: some cell outside
/// it cannot reach the border without crossing it (8-connected, as the
/// galaxy itself is 4-connected).
pub fn has_hole(width: usize, height: usize, owner: &[usize], k: usize) -> bool {
	let n = width * height;
	let mut seen = vec![false; n];
	let mut stack: Vec<usize> = (0..n)
		.filter(|&c| {
			let (r, col) = (c / width, c % width);
			owner[c] != k && (r == 0 || col == 0 || r + 1 == height || col + 1 == width)
		})
		.collect();
	for &c in &stack {
		seen[c] = true;
	}
	while let Some(c) = stack.pop() {
		let (r, col) = (c / width, c % width);
		for dr in -1i64..=1 {
			for dc in -1i64..=1 {
				let (nr, nc) = (r as i64 + dr, col as i64 + dc);
				if nr < 0 || nc < 0 || nr >= height as i64 || nc >= width as i64 {
					continue;
				}
				let q = nr as usize * width + nc as usize;
				if !seen[q] && owner[q] != k {
					seen[q] = true;
					stack.push(q);
				}
			}
		}
	}
	(0..n).any(|c| owner[c] != k && !seen[c])
}

fn singles(p: &Puzzle, owner: &[usize]) -> usize {
	let mut sizes = vec![0usize; p.num_galaxies()];
	for &k in owner {
		sizes[k] += 1;
	}
	sizes.iter().filter(|&&n| n == 1).count()
}

/// Fills the free cells with random symmetric connected galaxies.
fn fill(width: usize, height: usize, owner: &mut [usize], centers: &mut Vec<(usize, usize)>, shape: Shape, rng: &mut Rng) {
	let n = width * height;
	let free = |owner: &[usize], r: usize, c: usize| r < height && c < width && owner[r * width + c] == FREE;
	let mut order: Vec<usize> = (0..n).filter(|&c| owner[c] == FREE).collect();
	for i in (1..order.len()).rev() {
		order.swap(i, rng.below(i + 1));
	}
	for &start in &order {
		if owner[start] != FREE {
			continue;
		}
		let (r, c) = (start / width, start % width);
		// Candidate centers touching the start cell, whose cells are free.
		let mut options: Vec<(usize, usize)> = vec![(2 * r, 2 * c)];
		for (dr, dc) in [(0, 1), (1, 0)] {
			for back in [false, true] {
				let (r2, c2) = if back { (r.wrapping_sub(dr), c.wrapping_sub(dc)) } else { (r + dr, c + dc) };
				if free(owner, r2, c2) {
					options.push((r + r2, c + c2));
				}
			}
		}
		for (dr, dc) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
			let (r0, c0) = (r.wrapping_sub(dr), c.wrapping_sub(dc));
			if free(owner, r0, c0) && free(owner, r0 + 1, c0) && free(owner, r0, c0 + 1) && free(owner, r0 + 1, c0 + 1) {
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
		let target = 1 + rng.below(shape.max_size);
		let mut last = region[0];
		// Cells this galaxy may not take (they would enclose others).
		let mut blocked: Vec<usize> = Vec::new();
		while region.len() < target {
			let mut frontier: Vec<usize> = Vec::new();
			let mut near: Vec<usize> = Vec::new();
			for &cell in &region {
				let (r, c) = (cell / width, cell % width);
				for (nr, nc) in [(r.wrapping_sub(1), c), (r + 1, c), (r, c.wrapping_sub(1)), (r, c + 1)] {
					if free(owner, nr, nc) {
						let x = nr * width + nc;
						if let Some(m) = mirror(x)
							&& owner[m] == FREE
							&& !frontier.contains(&x)
							&& !blocked.contains(&x)
						{
							frontier.push(x);
							if cell == last {
								near.push(x);
							}
						}
					}
				}
			}
			if frontier.is_empty() {
				break;
			}
			let pool = if !near.is_empty() && rng.chance(shape.snake) { &near } else { &frontier };
			let x = pool[rng.below(pool.len())];
			let m = mirror(x).unwrap();
			owner[x] = k;
			owner[m] = k;
			if !shape.holes && has_hole(width, height, owner, k) {
				owner[x] = FREE;
				owner[m] = FREE;
				blocked.push(x);
				continue;
			}
			region.push(x);
			if m != x {
				region.push(m);
			}
			last = x;
		}
	}
}

/// Removes the galaxies `gone`, renumbering the rest; their cells become free.
fn dissolve(owner: &mut [usize], centers: &mut Vec<(usize, usize)>, gone: &HashSet<usize>) {
	let mut map = vec![FREE; centers.len()];
	let mut kept = Vec::new();
	for (k, &c) in centers.iter().enumerate() {
		if !gone.contains(&k) {
			map[k] = kept.len();
			kept.push(c);
		}
	}
	for o in owner.iter_mut() {
		if *o != FREE {
			*o = map[*o];
		}
	}
	*centers = kept;
}

/// Changes the partition until the puzzle given by its centers has it as the
/// unique solution.
fn make_unique(
	width: usize,
	height: usize,
	mut centers: Vec<(usize, usize)>,
	mut owner: Vec<usize>,
	shape: Shape,
	rng: &mut Rng,
) -> Option<(Puzzle, Vec<usize>)> {
	let regrow = 12;
	for round in 0..4 * width * height {
		let p = Puzzle::new(width, height, centers.clone()).ok()?;
		// Hard partitions can make the search explode: drop such attempts.
		let found = search::solve_bounded(&p, &[], 2, 20_000);
		if found.gave_up {
			return None;
		}
		let other = found.solutions.into_iter().find(|s| s.owner != owner);
		let Some(other) = other else {
			return Some((p, owner));
		};
		let mut diff: Vec<usize> = (0..owner.len()).filter(|&c| other.owner[c] != owner[c]).collect();
		if round < regrow {
			// Regrow the galaxies the solutions disagree on.
			let gone: HashSet<usize> = diff.iter().map(|&c| owner[c]).collect();
			dissolve(&mut owner, &mut centers, &gone);
			fill(width, height, &mut owner, &mut centers, shape, rng);
			continue;
		}
		// Split a cell (and its mirror) off its galaxy.
		for i in (1..diff.len()).rev() {
			diff.swap(i, rng.below(i + 1));
		}
		if !diff.iter().any(|&cell| split_off(width, height, &mut centers, &mut owner, cell)) {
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
	fn holes_can_be_ruled_out() {
		// A ring around one cell has a hole; a bar does not.
		#[rustfmt::skip]
		let ring = [
			0, 0, 0,
			0, 1, 0,
			0, 0, 0,
		];
		assert!(has_hole(3, 3, &ring, 0));
		assert!(!has_hole(3, 3, &ring, 1));
		let mut holes = 0;
		for seed in 1..12 {
			for (w, d) in [(10, Difficulty::Trial), (12, Difficulty::Search)] {
				let p = generate_with(w, w, d, seed, Options { holes: false, ..Options::default() });
				let s = search::solve(&p, &[], 2);
				assert_eq!(s.solutions.len(), 1);
				let owner = &s.solutions[0].owner;
				assert!((0..p.num_galaxies()).all(|k| !has_hole(w, w, owner, k)), "seed {seed}");
				let q = generate(w, w, d, seed);
				let owner = &search::solve(&q, &[], 1).solutions[0].owner;
				holes += usize::from((0..q.num_galaxies()).any(|k| has_hole(w, w, owner, k)));
			}
		}
		println!("puzzles with holes when allowed: {holes} of 22");
	}

	#[test]
	fn generated_puzzles_are_unique() {
		for seed in 1..10 {
			for (w, h, d) in [
				(5, 5, Difficulty::Local),
				(7, 7, Difficulty::Connectivity),
				(10, 8, Difficulty::Trial),
				(8, 8, Difficulty::Search),
			] {
				let p = generate(w, h, d, seed);
				assert_eq!(search::solve(&p, &[], 2).solutions.len(), 1, "seed {seed} {w}x{h}");
			}
		}
	}
}

#[cfg(test)]
mod profile {
	use super::*;

	#[test]
	#[ignore = "timing"]
	fn very_hard_timing() {
		for (w, seed) in [(10, 1), (10, 3), (20, 1), (30, 3)] {
			let start = std::time::Instant::now();
			let mut rng = Rng::new(seed);
			let (mut ok, mut none, mut t_fill, mut t_unique, mut t_rate) = (0, 0, 0.0, 0.0, 0.0);
			let mut best = (Grade::Easy, 0);
			for attempt in 0..(6000 / (w * w)).clamp(4, 60) {
				let shape = [Shape { max_size: 24, snake: 75, holes: false }, Shape { max_size: 40, snake: 80, holes: false }, Shape { max_size: 60, snake: 85, holes: false }][attempt % 3];
				let t = std::time::Instant::now();
				let mut owner = vec![FREE; w * w];
				let mut centers = Vec::new();
				fill(w, w, &mut owner, &mut centers, shape, &mut rng);
				t_fill += t.elapsed().as_secs_f64();
				let t = std::time::Instant::now();
				let r = make_unique(w, w, centers, owner, shape, &mut rng);
				t_unique += t.elapsed().as_secs_f64();
				let Some((p, _)) = r else {
					none += 1;
					continue;
				};
				ok += 1;
				let t = std::time::Instant::now();
				let (d, trials) = assist::rate_detail(&p);
				t_rate += t.elapsed().as_secs_f64();
				best = best.max((assist::grade(d, trials), trials));
			}
			println!(
				"{w}x{w} seed {seed}: {ok} ok, {none} failed; fill {t_fill:.2}s unique {t_unique:.2}s rate {t_rate:.2}s; best {best:?}; total {:.2}s",
				start.elapsed().as_secs_f64()
			);
		}
	}
}
