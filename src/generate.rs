//! Generating puzzles with a unique solution.
//!
//! A random partition of the grid into symmetric galaxies gives the centers.
//! While the puzzle has another solution, the galaxies where the two
//! solutions differ are dissolved and regrown. Attempts are repeated to hit
//! the requested difficulty.
//!
//! Growth leaves single cells in pockets no galaxy can grow into; these are
//! merged into their neighbors wherever the union is symmetric again, or
//! regrown with them, and galaxies are never split into single cells
//! ([`Options::merge`], the default). The older partition (without merging,
//! splitting into single cells as a last resort) is kept for comparison.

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
	/// The newer partition (see [`Options::merge`]).
	merge: bool,
	/// With `merge`: percent of galaxies meant to be single cells.
	singles: usize,
}

impl Shape {
	const fn new(max_size: usize, snake: usize) -> Self {
		Shape { max_size, snake, holes: true, merge: false, singles: 0 }
	}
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
	/// The newer partition (the default): single-cell galaxies left over by
	/// growth are merged into their neighbors, galaxies are never split into
	/// single cells (see the module docs). Off: the older partition.
	pub merge: bool,
	/// With `merge`: percent of galaxies meant to be single cells (these
	/// are not merged).
	pub singles: usize,
}

impl Default for Options {
	fn default() -> Self {
		Options { effort: 1, holes: true, merge: true, singles: 5 }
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
		attempts = if cells <= 256 {
			// Rarer still since cut-offs; attempts here take milliseconds.
			(effort * 40_000 / cells).clamp(20, 300 * effort)
		} else if cells <= 400 {
			(effort * 20_000 / cells).clamp(20, 300 * effort)
		} else {
			(effort * 6_000 / cells).clamp(4, 60 * effort)
		};
	}
	let shapes: &[Shape] = match target {
		Difficulty::Local => &[Shape::new(3, 0), Shape::new(5, 0), Shape::new(6, 30)],
		Difficulty::Connectivity => &[Shape::new(6, 30), Shape::new(8, 50), Shape::new(10, 50)],
		// Cut-offs are needed mostly with big galaxies (rarely on small
		// grids). Puzzles needing trials (cut-offs being tried first) are rare
		// with any galaxies; these make them most cheaply for the grid sizes.
		Difficulty::Advanced => &[Shape::new(24, 75), Shape::new(24, 60), Shape::new(40, 80)],
		Difficulty::Trial => &[Shape::new(12, 60), Shape::new(18, 70), Shape::new(24, 60)],
		Difficulty::Search => &[Shape::new(24, 60), Shape::new(40, 80), Shape::new(30, 70)],
	};
	// Ranked by distance from the target, then by single-cell galaxies.
	let mut best: Option<((u32, i64), Puzzle)> = None;
	// On target: a few more tries for nicer galaxies (none for very hard:
	// those attempts are the costly ones; few with merging, which leaves few
	// single cells anyway).
	let mut extra = if target == Difficulty::Search {
		0
	} else if options.merge {
		// Attempts on big grids take a while (seconds in a browser).
		if cells > 400 { 0 } else { 2 }
	} else {
		attempts / 4
	};
	for attempt in 0..attempts {
		let shape = Shape { holes: options.holes, merge: options.merge, singles: options.singles, ..shapes[attempt % shapes.len()] };
		let Some((p, owner)) = attempt_puzzle(width, height, shape, &mut rng) else {
			continue;
		};
		if !options.holes && (0..p.num_galaxies()).any(|k| has_hole(width, height, &owner, k)) {
			continue;
		}
		// Trials counted as far as they tell the grade wanted apart.
		let (d, trials) = assist::rate_bounded(&p, if target <= Difficulty::Advanced { 0 } else { assist::very_hard_trials(cells) });
		let singles = singles(&p, &owner) as i64;
		let want = match target {
			Difficulty::Local => Grade::Easy,
			Difficulty::Connectivity => Grade::Medium,
			Difficulty::Advanced => Grade::Advanced,
			Difficulty::Trial => Grade::Hard,
			Difficulty::Search => Grade::VeryHard,
		};
		let miss = (assist::grade(d, trials, cells) as i32 - want as i32).unsigned_abs();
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
	let mut keep = vec![false; width * height];
	fill(width, height, &mut owner, &mut centers, &mut keep, shape, rng);
	make_unique(width, height, centers, owner, keep, shape, rng)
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

/// Fills the free cells with random symmetric connected galaxies. With
/// `shape.merge`, single cells meant to stay single are marked in `keep`, and
/// the other single-cell galaxies are merged into neighbors or regrown.
fn fill(
	width: usize,
	height: usize,
	owner: &mut [usize],
	centers: &mut Vec<(usize, usize)>,
	keep: &mut [bool],
	shape: Shape,
	rng: &mut Rng,
) {
	let area: Vec<usize> = (0..owner.len()).filter(|&c| owner[c] == FREE).collect();
	grow(width, height, owner, centers, keep, shape, rng);
	if shape.merge {
		merge_singles(width, height, owner, centers, keep, &area, shape.holes, rng);
		regrow_leftovers(width, height, owner, centers, keep, &area, shape, rng);
	}
}

/// Single-cell galaxies not in `keep`.
fn leftovers(owner: &[usize], galaxies: usize, keep: &[bool]) -> usize {
	let mut size = vec![0usize; galaxies];
	for &k in owner {
		size[k] += 1;
	}
	(0..owner.len()).filter(|&c| size[owner[c]] == 1 && !keep[c]).count()
}

/// Regrows the neighborhood of each single-cell galaxy in `area` that could
/// not be merged (the galaxy and its neighbors), a few times, keeping a new
/// partition when it leaves fewer such singles without adding more galaxies
/// than singles it removes.
#[allow(clippy::too_many_arguments)]
fn regrow_leftovers(
	width: usize,
	height: usize,
	owner: &mut [usize],
	centers: &mut Vec<(usize, usize)>,
	keep: &mut [bool],
	area: &[usize],
	shape: Shape,
	rng: &mut Rng,
) {
	let sizes = |owner: &[usize], galaxies: usize| {
		let mut size = vec![0usize; galaxies];
		for &k in owner {
			size[k] += 1;
		}
		size
	};
	let mut size = sizes(owner, centers.len());
	let mut count = leftovers(owner, centers.len(), keep);
	let mut order: Vec<usize> = area.iter().copied().filter(|&s| size[owner[s]] == 1 && !keep[s]).collect();
	for i in (1..order.len()).rev() {
		order.swap(i, rng.below(i + 1));
	}
	for &s in &order {
		for _ in 0..3 {
			if keep[s] || size[owner[s]] != 1 {
				break;
			}
			let saved = (owner.to_vec(), centers.clone(), keep.to_vec());
			let (r, c) = (s / width, s % width);
			let mut gone: HashSet<usize> = HashSet::from([owner[s]]);
			for (nr, nc) in [(r.wrapping_sub(1), c), (r + 1, c), (r, c.wrapping_sub(1)), (r, c + 1)] {
				if nr < height && nc < width && !keep[nr * width + nc] {
					gone.insert(owner[nr * width + nc]);
				}
			}
			let freed: Vec<usize> = (0..owner.len()).filter(|&x| gone.contains(&owner[x])).collect();
			dissolve(owner, centers, keep, &gone);
			grow(width, height, owner, centers, keep, shape, rng);
			merge_singles(width, height, owner, centers, keep, &freed, shape.holes, rng);
			// Fewer singles, and no more new galaxies than singles gone: the
			// area is not cut into smaller pieces.
			let now = leftovers(owner, centers.len(), keep);
			if now < count && centers.len() <= saved.1.len() + (count - now) {
				count = now;
				size = sizes(owner, centers.len());
				break;
			}
			owner.copy_from_slice(&saved.0);
			*centers = saved.1;
			keep.copy_from_slice(&saved.2);
		}
	}
}

/// Grows random symmetric connected galaxies over the free cells.
fn grow(
	width: usize,
	height: usize,
	owner: &mut [usize],
	centers: &mut Vec<(usize, usize)>,
	keep: &mut [bool],
	shape: Shape,
	rng: &mut Rng,
) {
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
		let target = if !shape.merge {
			1 + rng.below(shape.max_size)
		} else if rng.chance(shape.singles) {
			1
		} else {
			2 + rng.below(shape.max_size.max(2) - 1)
		};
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
		if shape.merge && target == 1 && region.len() == 1 {
			keep[region[0]] = true;
		}
	}
}

/// Merges the single-cell galaxies in `area` (not in `keep`) into
/// neighboring galaxies where the union is symmetric again: a single with a
/// neighbor, or with a neighbor and the single opposite it across the
/// neighbor's center. Repeats while anything merges.
#[allow(clippy::too_many_arguments)]
fn merge_singles(
	width: usize,
	height: usize,
	owner: &mut [usize],
	centers: &mut Vec<(usize, usize)>,
	keep: &[bool],
	area: &[usize],
	holes: bool,
	rng: &mut Rng,
) {
	let mut order = area.to_vec();
	for i in (1..order.len()).rev() {
		order.swap(i, rng.below(i + 1));
	}
	// Galaxy numbers stay put while merging; merged-away ones are dropped at
	// the end.
	let mut cells: Vec<Vec<usize>> = vec![Vec::new(); centers.len()];
	for (c, &k) in owner.iter().enumerate() {
		if k != FREE {
			cells[k].push(c);
		}
	}
	let mut gone = vec![false; centers.len()];
	let mut merged = true;
	while merged {
		merged = false;
		for &s in &order {
			let a = owner[s];
			if a == FREE || cells[a].len() != 1 || keep[s] {
				continue;
			}
			let Some((group, center)) = merge_option(width, height, owner, centers, &cells, keep, s) else {
				continue;
			};
			let into = *group.iter().min().unwrap();
			let moved: Vec<usize> = group.iter().filter(|&&k| k != into).flat_map(|&k| cells[k].iter().copied()).collect();
			for &c in &moved {
				owner[c] = into;
			}
			if !holes && has_hole(width, height, owner, into) {
				for &k in &group {
					for &c in &cells[k] {
						owner[c] = k;
					}
				}
				continue;
			}
			for &k in &group {
				if k != into {
					cells[k].clear();
					gone[k] = true;
				}
			}
			cells[into].extend(moved);
			centers[into] = center;
			merged = true;
		}
	}
	if gone.iter().any(|&g| g) {
		let mut map = vec![FREE; centers.len()];
		let mut kept = Vec::new();
		for (k, &c) in centers.iter().enumerate() {
			if !gone[k] {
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
}

/// A way to merge the single-cell galaxy at `s` into a neighbor: the
/// galaxies to merge and the center of the union.
fn merge_option(
	width: usize,
	height: usize,
	owner: &[usize],
	centers: &[(usize, usize)],
	cells: &[Vec<usize>],
	keep: &[bool],
	s: usize,
) -> Option<(Vec<usize>, (usize, usize))> {
	let (r, c) = (s / width, s % width);
	let single = |x: usize| cells[owner[x]].len() == 1;
	let mut neighbors: Vec<usize> = [(r.wrapping_sub(1), c), (r + 1, c), (r, c.wrapping_sub(1)), (r, c + 1)]
		.into_iter()
		.filter(|&(nr, nc)| nr < height && nc < width)
		.map(|(nr, nc)| nr * width + nc)
		// Singles meant to stay are not merged.
		.filter(|&x| owner[x] != FREE && owner[x] != owner[s] && !(single(x) && keep[x]))
		.map(|x| owner[x])
		.collect();
	neighbors.sort_unstable();
	neighbors.dedup();
	for g in neighbors {
		let mut group = vec![owner[s], g];
		if let Some(center) = symmetric_center(width, height, owner, cells, &group) {
			return Some((group, center));
		}
		// The cell opposite s across g's center, if it is a single too.
		let (gr, gc) = centers[g];
		let (Some(tr), Some(tc)) = (gr.checked_sub(r), gc.checked_sub(c)) else {
			continue;
		};
		if tr >= height || tc >= width {
			continue;
		}
		let t = tr * width + tc;
		if owner[t] != FREE && single(t) && !keep[t] && owner[t] != owner[s] {
			group.push(owner[t]);
			if let Some(center) = symmetric_center(width, height, owner, cells, &group) {
				return Some((group, center));
			}
		}
	}
	None
}

/// The center (doubled coordinates) about which the union of `galaxies`
/// (with their `cells`) is symmetric, if it is, with the center's cells in
/// the union.
fn symmetric_center(width: usize, height: usize, owner: &[usize], cells: &[Vec<usize>], galaxies: &[usize]) -> Option<(usize, usize)> {
	let inside = |x: usize| galaxies.contains(&owner[x]);
	let all = || galaxies.iter().flat_map(|&k| cells[k].iter().copied());
	let (mut r0, mut r1, mut c0, mut c1) = (usize::MAX, 0, usize::MAX, 0);
	for x in all() {
		let (r, c) = (x / width, x % width);
		r0 = r0.min(r);
		r1 = r1.max(r);
		c0 = c0.min(c);
		c1 = c1.max(c);
	}
	// A symmetric set's center is the middle of its bounding box.
	let (cr, cc) = (r0 + r1, c0 + c1);
	let symmetric = all().all(|x| {
		let (r, c) = (x / width, x % width);
		let (mr, mc) = (cr - r, cc - c);
		mr < height && mc < width && inside(mr * width + mc)
	});
	let center_inside = (cr / 2..cr.div_ceil(2) + 1).all(|r| (cc / 2..cc.div_ceil(2) + 1).all(|c| inside(r * width + c)));
	(symmetric && center_inside).then_some((cr, cc))
}

/// Removes the galaxies `gone`, renumbering the rest; their cells become free
/// (and leave `keep`).
fn dissolve(owner: &mut [usize], centers: &mut Vec<(usize, usize)>, keep: &mut [bool], gone: &HashSet<usize>) {
	let mut map = vec![FREE; centers.len()];
	let mut kept = Vec::new();
	for (k, &c) in centers.iter().enumerate() {
		if !gone.contains(&k) {
			map[k] = kept.len();
			kept.push(c);
		}
	}
	for (o, k) in owner.iter_mut().zip(keep.iter_mut()) {
		if *o != FREE {
			*o = map[*o];
			if *o == FREE {
				*k = false;
			}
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
	mut keep: Vec<bool>,
	shape: Shape,
	rng: &mut Rng,
) -> Option<(Puzzle, Vec<usize>)> {
	let regrow = 12;
	// A search node costs more on bigger grids: with merging (bigger
	// galaxies, costlier searches), the budget shrinks with the grid.
	let max_nodes = if shape.merge { (2_250_000 / (width * height)).clamp(2_000, 20_000) } else { 20_000 };
	for round in 0..4 * width * height {
		let p = Puzzle::new(width, height, centers.clone()).ok()?;
		// Hard partitions can make the search explode: drop such attempts.
		let found = search::solve_bounded(&p, &[], 2, max_nodes);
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
			dissolve(&mut owner, &mut centers, &mut keep, &gone);
			fill(width, height, &mut owner, &mut centers, &mut keep, shape, rng);
			continue;
		}
		if shape.merge {
			// Splitting would leave single cells: regrow those galaxies and
			// their neighbors for a while, then give up.
			if round >= 2 * regrow {
				return None;
			}
			let mut gone: HashSet<usize> = HashSet::new();
			for &cell in &diff {
				let (r, c) = (cell / width, cell % width);
				gone.insert(owner[cell]);
				for (nr, nc) in [(r.wrapping_sub(1), c), (r + 1, c), (r, c.wrapping_sub(1)), (r, c + 1)] {
					if nr < height && nc < width {
						gone.insert(owner[nr * width + nc]);
					}
				}
			}
			dissolve(&mut owner, &mut centers, &mut keep, &gone);
			fill(width, height, &mut owner, &mut centers, &mut keep, shape, rng);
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
		for merge in [true, false] {
			for seed in 1..12 {
				for (w, d) in [(10, Difficulty::Trial), (12, Difficulty::Search)] {
					let p = generate_with(w, w, d, seed, Options { holes: false, merge, ..Options::default() });
					let s = search::solve(&p, &[], 2);
					assert_eq!(s.solutions.len(), 1);
					let owner = &s.solutions[0].owner;
					assert!((0..p.num_galaxies()).all(|k| !has_hole(w, w, owner, k)), "seed {seed}");
					let q = generate_with(w, w, d, seed, Options { merge, ..Options::default() });
					let owner = &search::solve(&q, &[], 1).solutions[0].owner;
					holes += usize::from((0..q.num_galaxies()).any(|k| has_hole(w, w, owner, k)));
				}
			}
		}
		println!("puzzles with holes when allowed: {holes} of 44");
	}

	/// Galaxy cell lists of a partition.
	fn cells_of(owner: &[usize]) -> Vec<Vec<usize>> {
		let mut cells = vec![Vec::new(); owner.iter().max().unwrap() + 1];
		for (c, &k) in owner.iter().enumerate() {
			cells[k].push(c);
		}
		cells
	}

	#[test]
	fn symmetric_unions() {
		// 0 0 1      The L of 0 is not symmetric, nor are 1 with 2 or 2 with
		// 0 2 1      3; 1 and 3 make a bar centered on its middle cell.
		// 2 2 3
		#[rustfmt::skip]
		let owner = [
			0, 0, 1,
			0, 2, 1,
			2, 2, 3,
		];
		let cells = cells_of(&owner);
		assert_eq!(symmetric_center(3, 3, &owner, &cells, &[0]), None);
		assert_eq!(symmetric_center(3, 3, &owner, &cells, &[1, 2]), None);
		assert_eq!(symmetric_center(3, 3, &owner, &cells, &[1, 3]), Some((2, 4)));
		assert_eq!(symmetric_center(3, 3, &owner, &cells, &[2, 3]), None);
		// The middle cell of a 3 x 3 ring is outside it.
		let ring = [0, 0, 0, 0, 1, 0, 0, 0, 0];
		assert_eq!(symmetric_center(3, 3, &ring, &cells_of(&ring), &[0]), None);
		assert_eq!(symmetric_center(3, 3, &ring, &cells_of(&ring), &[0, 1]), Some((2, 2)));
	}

	#[test]
	fn singles_merge_unless_kept() {
		// A row of three single cells becomes one galaxy.
		let mut owner = vec![0, 1, 2];
		let mut centers = vec![(0, 0), (0, 2), (0, 4)];
		merge_singles(3, 1, &mut owner, &mut centers, &[false; 3], &[0, 1, 2], false, &mut Rng::new(1));
		assert_eq!((owner, centers), (vec![0, 0, 0], vec![(0, 2)]));
		// A kept single stays; the other two make a domino.
		let mut owner = vec![0, 1, 2];
		let mut centers = vec![(0, 0), (0, 2), (0, 4)];
		merge_singles(3, 1, &mut owner, &mut centers, &[false, false, true], &[0, 1, 2], false, &mut Rng::new(1));
		assert_eq!((owner, centers), (vec![0, 0, 1], vec![(0, 1), (0, 4)]));
	}

	#[test]
	fn merged_puzzles_are_unique_with_few_singles() {
		let (mut singles_old, mut singles_new) = (0, 0);
		for seed in 1..7 {
			for (w, h, d) in [
				(7, 7, Difficulty::Local),
				(10, 10, Difficulty::Connectivity),
				(12, 10, Difficulty::Trial),
				(12, 12, Difficulty::Search),
			] {
				let old = generate_with(w, h, d, seed, Options { holes: false, merge: false, ..Options::default() });
				let owner = &search::solve(&old, &[], 1).solutions[0].owner;
				singles_old += singles(&old, owner);
				let p = generate_with(w, h, d, seed, Options { holes: false, ..Options::default() });
				let found = search::solve(&p, &[], 2);
				assert_eq!(found.solutions.len(), 1, "seed {seed} {w}x{h}");
				let owner = &found.solutions[0].owner;
				assert!((0..p.num_galaxies()).all(|k| !has_hole(w, h, owner, k)), "seed {seed} {w}x{h}: a hole");
				singles_new += singles(&p, owner);
			}
		}
		println!("single-cell galaxies: {singles_old} old, {singles_new} new");
		assert!(singles_new * 3 < singles_old, "{singles_new} new vs {singles_old} old");
	}

	#[test]
	fn generated_puzzles_are_unique() {
		for merge in [true, false] {
			for seed in 1..10 {
				for (w, h, d) in [
					(5, 5, Difficulty::Local),
					(7, 7, Difficulty::Connectivity),
					(10, 8, Difficulty::Trial),
					(8, 8, Difficulty::Search),
				] {
					let p = generate_with(w, h, d, seed, Options { merge, ..Options::default() });
					assert_eq!(search::solve(&p, &[], 2).solutions.len(), 1, "seed {seed} {w}x{h} merge {merge}");
				}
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
				let shape = Shape { holes: false, ..[Shape::new(24, 75), Shape::new(40, 80), Shape::new(60, 85)][attempt % 3] };
				let t = std::time::Instant::now();
				let mut owner = vec![FREE; w * w];
				let mut centers = Vec::new();
				let mut keep = vec![false; w * w];
				fill(w, w, &mut owner, &mut centers, &mut keep, shape, &mut rng);
				t_fill += t.elapsed().as_secs_f64();
				let t = std::time::Instant::now();
				let r = make_unique(w, w, centers, owner, keep, shape, &mut rng);
				t_unique += t.elapsed().as_secs_f64();
				let Some((p, _)) = r else {
					none += 1;
					continue;
				};
				ok += 1;
				let t = std::time::Instant::now();
				let (d, trials) = assist::rate_detail(&p);
				t_rate += t.elapsed().as_secs_f64();
				best = best.max((assist::grade(d, trials, w * w), trials));
			}
			println!(
				"{w}x{w} seed {seed}: {ok} ok, {none} failed; fill {t_fill:.2}s unique {t_unique:.2}s rate {t_rate:.2}s; best {best:?}; total {:.2}s",
				start.elapsed().as_secs_f64()
			);
		}
	}
}

