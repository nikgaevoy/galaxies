//! Puzzle geometry and the puzzle-galaxies.com formats.
//!
//! Positions use doubled coordinates: cell (r, c) is the point (2r, 2c), and
//! odd coordinates are the edges and vertices between cells. A galaxy center
//! is any point of the (2h-1) x (2w-1) doubled grid.

use std::fmt::Write as _;

/// A Galaxies puzzle: a grid and the galaxy centers on it.
#[derive(Clone, Debug)]
pub struct Puzzle {
	pub width: usize,
	pub height: usize,
	/// Galaxy centers in doubled coordinates (row, col).
	pub centers: Vec<(usize, usize)>,
}

/// An assignment of every cell to a galaxy.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Solution {
	/// Galaxy index of each cell, row-major.
	pub owner: Vec<usize>,
}

impl Puzzle {
	/// Creates a puzzle, checking that centers are on the grid and that no two
	/// centers touch the same cell.
	pub fn new(width: usize, height: usize, centers: Vec<(usize, usize)>) -> Result<Self, String> {
		if width == 0 || height == 0 {
			return Err("empty grid".into());
		}
		let puzzle = Puzzle { width, height, centers };
		let mut claimed = vec![None; puzzle.num_cells()];
		for (k, &(r, c)) in puzzle.centers.iter().enumerate() {
			if r > 2 * height - 2 || c > 2 * width - 2 {
				return Err(format!("center {k} at {:?} is outside the grid", (r, c)));
			}
			for cell in puzzle.center_cells(k) {
				if let Some(j) = claimed[cell].replace(k) {
					return Err(format!("centers {j} and {k} touch the same cell"));
				}
			}
		}
		Ok(puzzle)
	}

	/// Decodes the `task` string of puzzle-galaxies.com (see FORMAT.md).
	pub fn from_site_task(task: &str, width: usize, height: usize) -> Result<Self, String> {
		let stride = 2 * width - 1;
		let mut centers = Vec::new();
		let mut pos = 0;
		for ch in task.chars() {
			match ch {
				'z' => pos += 25,
				'a'..='y' => {
					pos += ch as usize - 'a' as usize;
					let (r, c) = (pos / stride, pos % stride);
					if r >= 2 * height - 1 {
						break;
					}
					centers.push((r, c));
					pos += 1;
				}
				_ => return Err(format!("unexpected character {ch:?} in task")),
			}
		}
		Puzzle::new(width, height, centers)
	}

	pub fn num_cells(&self) -> usize {
		self.width * self.height
	}

	pub fn num_galaxies(&self) -> usize {
		self.centers.len()
	}

	pub fn cell(&self, r: usize, c: usize) -> usize {
		r * self.width + c
	}

	/// Cells touched by center `k`: one for a cell center, two for an edge,
	/// four for a vertex.
	pub fn center_cells(&self, k: usize) -> Vec<usize> {
		let (r, c) = self.centers[k];
		let rows = if r % 2 == 0 { r / 2..r / 2 + 1 } else { r / 2..r / 2 + 2 };
		let cols = if c % 2 == 0 { c / 2..c / 2 + 1 } else { c / 2..c / 2 + 2 };
		rows.flat_map(|r| cols.clone().map(move |c| (r, c)))
			.map(|(r, c)| self.cell(r, c))
			.collect()
	}

	/// The cell symmetric to `cell` with respect to center `k`, if it is on
	/// the grid.
	pub fn mirror(&self, k: usize, cell: usize) -> Option<usize> {
		let (cr, cc) = self.centers[k];
		let (r, c) = (cell / self.width, cell % self.width);
		let mr = cr.checked_sub(r).filter(|&mr| mr < self.height)?;
		let mc = cc.checked_sub(c).filter(|&mc| mc < self.width)?;
		Some(self.cell(mr, mc))
	}

	/// Orthogonal neighbors of `cell`.
	pub fn neighbors(&self, cell: usize) -> impl Iterator<Item = usize> + use<> {
		let (w, h) = (self.width, self.height);
		let (r, c) = (cell / w, cell % w);
		[
			(r > 0).then(|| cell - w),
			(r + 1 < h).then(|| cell + w),
			(c > 0).then(|| cell - 1),
			(c + 1 < w).then(|| cell + 1),
		]
		.into_iter()
		.flatten()
	}

	/// Number of edges between adjacent cells.
	pub fn num_edges(&self) -> usize {
		(self.height - 1) * self.width + self.height * (self.width - 1)
	}

	/// The two cells of edge `e`. Edges are numbered like the site does:
	/// first those between vertically adjacent cells, row by row, then those
	/// between horizontally adjacent cells, row by row.
	pub fn edge_cells(&self, e: usize) -> (usize, usize) {
		let (w, h) = (self.width, self.height);
		let vertical = (h - 1) * w;
		if e < vertical {
			(e, e + w)
		} else {
			let (r, c) = ((e - vertical) / (w - 1), (e - vertical) % (w - 1));
			(self.cell(r, c), self.cell(r, c + 1))
		}
	}

	/// The edge between two adjacent cells.
	pub fn edge_between(&self, a: usize, b: usize) -> Option<usize> {
		let (a, b) = (a.min(b), a.max(b));
		let w = self.width;
		if b == a + w {
			Some(a)
		} else if b == a + 1 && b % w != 0 {
			Some((self.height - 1) * w + (a / w) * (w - 1) + a % w)
		} else {
			None
		}
	}

	/// Cells reachable from `sources` through cells satisfying `pass` (the
	/// sources themselves are always reached).
	pub fn flood(&self, sources: &[usize], pass: impl Fn(usize) -> bool) -> Vec<bool> {
		let mut reached = vec![false; self.num_cells()];
		let mut stack = sources.to_vec();
		for &s in sources {
			reached[s] = true;
		}
		while let Some(cell) = stack.pop() {
			for n in self.neighbors(cell) {
				if !reached[n] && pass(n) {
					reached[n] = true;
					stack.push(n);
				}
			}
		}
		reached
	}

	/// Renders the grid as text, with galaxy centers as `o`. With a solution,
	/// walls between galaxies are drawn.
	pub fn render(&self, solution: Option<&Solution>) -> String {
		let (w, h) = (self.width, self.height);
		let wall = |a: usize, b: usize| solution.is_some_and(|s| s.owner[a] != s.owner[b]);
		// Canvas in doubled coordinates shifted by one: (2r+1, 2c+1) is cell (r, c).
		let mut canvas = vec![vec![' '; 2 * w + 1]; 2 * h + 1];
		for (y, row) in canvas.iter_mut().enumerate() {
			for (x, ch) in row.iter_mut().enumerate() {
				*ch = match (y % 2, x % 2) {
					(0, 0) => '+',
					(0, 1) => {
						let c = x / 2;
						let border = y == 0 || y == 2 * h;
						if border || wall(self.cell(y / 2 - 1, c), self.cell(y / 2, c)) {
							'-'
						} else {
							' '
						}
					}
					(1, 0) => {
						let r = y / 2;
						let border = x == 0 || x == 2 * w;
						if border || wall(self.cell(r, x / 2 - 1), self.cell(r, x / 2)) {
							'|'
						} else {
							' '
						}
					}
					_ => ' ',
				};
			}
		}
		for &(r, c) in &self.centers {
			canvas[r + 1][c + 1] = 'o';
		}
		let mut out = String::new();
		for row in canvas {
			for (x, ch) in row.into_iter().enumerate() {
				// Cell columns are three characters wide.
				if x % 2 == 1 {
					let fill = if ch == '-' { '-' } else { ' ' };
					let _ = write!(out, "{fill}{ch}{fill}");
				} else {
					out.push(ch);
				}
			}
			out.push('\n');
		}
		out
	}
}

impl Solution {
	/// The wall string the site hashes: `y`/`n` for each edge in
	/// [`Puzzle::edge_cells`] order.
	pub fn site_walls(&self, puzzle: &Puzzle) -> String {
		(0..puzzle.num_edges())
			.map(|e| if self.is_wall(puzzle, e) { 'y' } else { 'n' })
			.collect()
	}

	/// Whether the edge `e` separates two galaxies.
	pub fn is_wall(&self, puzzle: &Puzzle, e: usize) -> bool {
		let (a, b) = puzzle.edge_cells(e);
		self.owner[a] != self.owner[b]
	}

	/// The site's `hashedSolution` for this solution: md5(task + walls).
	pub fn site_hash(&self, puzzle: &Puzzle, task: &str) -> String {
		format!("{:x}", md5::compute(format!("{task}{}", self.site_walls(puzzle))))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn decodes_site_task() {
		let p = Puzzle::from_site_task("cdcntdwd", 5, 5).unwrap();
		assert_eq!(p.centers, [(0, 2), (0, 6), (1, 0), (2, 5), (4, 7), (5, 2), (7, 7), (8, 2)]);
	}

	#[test]
	fn geometry() {
		let p = Puzzle::from_site_task("cdcntdwd", 5, 5).unwrap();
		assert_eq!(p.center_cells(0), [1]);
		assert_eq!(p.center_cells(2), [0, 5]);
		assert_eq!(p.center_cells(6), [18, 19, 23, 24]);
		// Center 6 is the vertex between cells (3,3), (3,4), (4,3), (4,4).
		assert_eq!(p.mirror(6, p.cell(3, 3)), Some(p.cell(4, 4)));
		assert_eq!(p.mirror(6, p.cell(0, 0)), None);
		assert_eq!(p.neighbors(0).collect::<Vec<_>>(), [5, 1]);
		for e in 0..p.num_edges() {
			let (a, b) = p.edge_cells(e);
			assert_eq!(p.edge_between(a, b), Some(e));
			assert_eq!(p.edge_between(b, a), Some(e));
		}
		assert_eq!(p.edge_between(4, 5), None);
	}

	#[test]
	fn hash_matches_site() {
		let p = Puzzle::from_site_task("cdcntdwd", 5, 5).unwrap();
		#[rustfmt::skip]
		let owner = vec![
			2, 0, 1, 1, 1,
			2, 3, 3, 3, 3,
			5, 5, 5, 4, 4,
			5, 5, 5, 6, 6,
			7, 7, 7, 6, 6,
		];
		let s = Solution { owner };
		assert_eq!(s.site_hash(&p, "cdcntdwd"), "fcef4564ef5a5368c4d8dd1ffeb65d74");
	}
}
