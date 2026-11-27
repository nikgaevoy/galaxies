//! Static pruning of the galaxies each cell can belong to.
//!
//! Only sound rules are applied, as a cheap way to shrink the encoding; the
//! solver does all the remaining reasoning.

use crate::puzzle::Puzzle;

/// For each galaxy, the cells that may belong to it.
#[derive(Clone, Debug)]
pub struct Domains {
	/// `allowed[k][cell]`: whether `cell` may belong to galaxy `k`.
	pub allowed: Vec<Vec<bool>>,
}

impl Domains {
	/// Computes the fixpoint of these rules:
	/// - cells touched by a center belong to its galaxy;
	/// - a cell may belong to galaxy k only if its mirror about k's center is
	///   on the grid and may belong to k too;
	/// - a cell whose only candidate is k forces its mirror into k;
	/// - a cell may belong to k only if it is reachable from k's center through
	///   cells that may belong to k.
	///
	/// Fails with a description if some cell is left without candidates.
	pub fn compute(p: &Puzzle) -> Result<Self, String> {
		let (n, galaxies) = (p.num_cells(), p.num_galaxies());
		let mut allowed: Vec<Vec<bool>> = (0..galaxies)
			.map(|k| (0..n).map(|cell| p.mirror(k, cell).is_some()).collect())
			.collect();
		for k in 0..galaxies {
			for cell in p.center_cells(k) {
				for (j, allowed_j) in allowed.iter_mut().enumerate() {
					allowed_j[cell] = j == k;
				}
			}
		}
		let mut changed = true;
		while changed {
			changed = false;
			for (k, allowed_k) in allowed.iter_mut().enumerate() {
				for cell in 0..n {
					if allowed_k[cell] && !p.mirror(k, cell).is_some_and(|m| allowed_k[m]) {
						allowed_k[cell] = false;
						changed = true;
					}
				}
			}
			for cell in 0..n {
				let mut candidates = (0..galaxies).filter(|&k| allowed[k][cell]);
				match (candidates.next(), candidates.next()) {
					(None, _) => {
						let (r, c) = (cell / p.width, cell % p.width);
						return Err(format!("cell ({r}, {c}) can belong to no galaxy"));
					}
					(Some(k), None) => {
						if let Some(m) = p.mirror(k, cell) {
							for (j, allowed_j) in allowed.iter_mut().enumerate() {
								if j != k && allowed_j[m] {
									allowed_j[m] = false;
									changed = true;
								}
							}
						}
					}
					_ => {}
				}
			}
			for (k, allowed_k) in allowed.iter_mut().enumerate() {
				let reached = p.flood(&p.center_cells(k), |cell| allowed_k[cell]);
				for cell in 0..n {
					if allowed_k[cell] && !reached[cell] {
						allowed_k[cell] = false;
						changed = true;
					}
				}
			}
		}
		Ok(Domains { allowed })
	}

	/// The galaxies `cell` may belong to.
	pub fn candidates(&self, cell: usize) -> impl Iterator<Item = usize> + '_ {
		(0..self.allowed.len()).filter(move |&k| self.allowed[k][cell])
	}

	/// The galaxy `cell` belongs to, if it has a single candidate.
	pub fn fixed(&self, cell: usize) -> Option<usize> {
		let mut candidates = self.candidates(cell);
		match (candidates.next(), candidates.next()) {
			(Some(k), None) => Some(k),
			_ => None,
		}
	}
}
