//! The connectivity theory: every galaxy is a connected region.
//!
//! A component C of galaxy k that does not contain k's center violates, for
//! each p in C, the cut clause
//!
//! ```text
//! ¬x[p,k] ∨ ⋁_{q ∈ ∂C} x[q,k]
//! ```
//!
//! where ∂C are the cells next to C that may belong to k. The clause is valid
//! because a path from p to the center has to leave C through ∂C.

use pindakaas::{BoolVal, Lit};

use crate::{encoding::Encoding, puzzle::Puzzle};

/// Checks connectivity of the galaxies of an encoded puzzle.
#[derive(Clone, Debug)]
pub struct Connectivity {
	neighbors: Vec<Vec<usize>>,
	member: Vec<Vec<BoolVal>>,
	/// Cells touched by each center.
	center_cells: Vec<Vec<usize>>,
	/// Cells that may belong to each galaxy.
	candidates: Vec<Vec<usize>>,
	/// Scratch space: `seen[cell] == stamp` marks cells visited in the current pass.
	seen: Vec<u32>,
	stamp: u32,
	stack: Vec<usize>,
}

impl Connectivity {
	pub fn new(p: &Puzzle, enc: &Encoding) -> Self {
		let n = p.num_cells();
		Connectivity {
			neighbors: (0..n).map(|cell| p.neighbors(cell).collect()).collect(),
			member: enc.member.clone(),
			center_cells: (0..p.num_galaxies()).map(|k| p.center_cells(k)).collect(),
			candidates: enc
				.member
				.iter()
				.map(|m| (0..n).filter(|&cell| m[cell] != BoolVal::Const(false)).collect())
				.collect(),
			seen: vec![0; n],
			stamp: 0,
			stack: Vec::new(),
		}
	}

	/// Returns the cut clauses violated by a complete assignment, or nothing if
	/// every galaxy is connected.
	pub fn check(&mut self, value: impl Fn(Lit) -> bool) -> Vec<Vec<Lit>> {
		let mut clauses = Vec::new();
		for k in 0..self.member.len() {
			let member = &self.member[k];
			let in_k = |cell: usize| match member[cell] {
				BoolVal::Const(b) => b,
				BoolVal::Lit(l) => value(l),
			};
			let stamp = next_stamp(&mut self.stamp, &mut self.seen);
			self.stack.clear();
			for &c in &self.center_cells[k] {
				self.seen[c] = stamp;
				self.stack.push(c);
			}
			flood(&self.neighbors, &mut self.seen, stamp, &mut self.stack, &in_k, |_| {});

			for &start in &self.candidates[k] {
				if self.seen[start] == stamp || !in_k(start) {
					continue;
				}
				// A component not connected to the center.
				let mut component = Vec::new();
				self.seen[start] = stamp;
				self.stack.push(start);
				flood(&self.neighbors, &mut self.seen, stamp, &mut self.stack, &in_k, |cell| {
					component.push(cell)
				});
				let mut boundary: Vec<Lit> = component
					.iter()
					.flat_map(|&cell| &self.neighbors[cell])
					.filter_map(|&q| match member[q] {
						// Not in the component, hence false in the model.
						BoolVal::Lit(l) if self.seen[q] != stamp => Some(l),
						_ => None,
					})
					.collect();
				boundary.sort_unstable_by_key(|l| l.var());
				boundary.dedup();
				let mut inside: Vec<Lit> = component
					.iter()
					.filter_map(|&cell| match member[cell] {
						BoolVal::Lit(l) => Some(l),
						BoolVal::Const(_) => None,
					})
					.collect();
				inside.sort_unstable_by_key(|l| l.var());
				inside.dedup();
				if inside.is_empty() {
					// The component is forced into k, so one of its neighbors must be too.
					clauses.push(boundary);
				} else {
					for l in inside {
						clauses.push(std::iter::once(!l).chain(boundary.iter().copied()).collect());
					}
				}
			}
		}
		clauses
	}
}

impl Connectivity {
	/// The galaxy each orbit variable belongs to.
	pub fn galaxy_of_vars(&self) -> Vec<(pindakaas::Var, usize)> {
		let mut out = Vec::new();
		for (k, m) in self.member.iter().enumerate() {
			for v in m {
				if let BoolVal::Lit(l) = v {
					out.push((l.var(), k));
				}
			}
		}
		out.sort_unstable_by_key(|&(v, _)| v);
		out.dedup();
		out
	}

	/// Cut clauses that are unit or falsified under a partial assignment
	/// (`value` gives `None` for unassigned literals), for galaxies `ks`: a
	/// cell that the center can no longer reach through cells that may still
	/// be in the galaxy is not in it.
	pub fn propagate(&mut self, ks: &[usize], value: impl Fn(Lit) -> Option<bool>) -> Vec<Vec<Lit>> {
		let mut clauses = Vec::new();
		for &k in ks {
			let member = &self.member[k];
			let possible = |cell: usize| match member[cell] {
				BoolVal::Const(b) => b,
				BoolVal::Lit(l) => value(l) != Some(false),
			};
			let stamp = next_stamp(&mut self.stamp, &mut self.seen);
			self.stack.clear();
			for &c in &self.center_cells[k] {
				self.seen[c] = stamp;
				self.stack.push(c);
			}
			flood(&self.neighbors, &mut self.seen, stamp, &mut self.stack, &possible, |_| {});
			for &start in &self.candidates[k] {
				if self.seen[start] == stamp || !possible(start) {
					continue;
				}
				let mut component = Vec::new();
				self.seen[start] = stamp;
				self.stack.push(start);
				flood(&self.neighbors, &mut self.seen, stamp, &mut self.stack, &possible, |cell| component.push(cell));
				let mut boundary: Vec<Lit> = component
					.iter()
					.flat_map(|&cell| &self.neighbors[cell])
					.filter_map(|&q| match member[q] {
						BoolVal::Lit(l) if self.seen[q] != stamp => Some(l),
						_ => None,
					})
					.collect();
				boundary.sort_unstable_by_key(|l| l.var());
				boundary.dedup();
				let mut inside: Vec<Lit> = component
					.iter()
					.filter_map(|&cell| match member[cell] {
						BoolVal::Lit(l) => Some(l),
						BoolVal::Const(_) => None,
					})
					.collect();
				inside.sort_unstable_by_key(|l| l.var());
				inside.dedup();
				if component.iter().any(|&c| member[c] == BoolVal::Const(true)) {
					// A cell fixed to the galaxy is cut off: a falsified clause.
					clauses.push(boundary.clone());
				}
				for l in inside {
					clauses.push(std::iter::once(!l).chain(boundary.iter().copied()).collect());
				}
			}
		}
		clauses
	}
}

/// Advances the visit stamp, clearing the marks when it wraps around.
fn next_stamp(stamp: &mut u32, seen: &mut [u32]) -> u32 {
	*stamp = stamp.wrapping_add(1);
	if *stamp == 0 {
		seen.fill(0);
		*stamp = 1;
	}
	*stamp
}

/// Depth-first flood from the cells on `stack` (already marked) through cells
/// satisfying `pass`, calling `visit` on every cell it pops.
fn flood(
	neighbors: &[Vec<usize>],
	seen: &mut [u32],
	stamp: u32,
	stack: &mut Vec<usize>,
	pass: &impl Fn(usize) -> bool,
	mut visit: impl FnMut(usize),
) {
	while let Some(cell) = stack.pop() {
		visit(cell);
		for &n in &neighbors[cell] {
			if seen[n] != stamp && pass(n) {
				seen[n] = stamp;
				stack.push(n);
			}
		}
	}
}
