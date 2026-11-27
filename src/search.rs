//! A pure-Rust solver: propagation with all rules plus depth-first search.

use crate::{
	engine::{Engine, Fact, Galaxy, Level, Mark, MarkKind},
	puzzle::{Puzzle, Solution},
};

/// Solutions found by [`solve`].
#[derive(Clone, Debug, Default)]
pub struct Found {
	pub solutions: Vec<Solution>,
	/// Search nodes visited.
	pub nodes: usize,
	/// Stop after this many nodes (0: no limit).
	pub max_nodes: usize,
	/// Whether the search stopped at `max_nodes` before finishing.
	pub gave_up: bool,
}

/// Finds up to `limit` solutions consistent with `marks`.
pub fn solve(p: &Puzzle, marks: &[Mark], limit: usize) -> Found {
	solve_bounded(p, marks, limit, 0)
}

/// Like [`solve`], giving up after `max_nodes` search nodes (0: no limit).
pub fn solve_bounded(p: &Puzzle, marks: &[Mark], limit: usize, max_nodes: usize) -> Found {
	let mut engine = Engine::new(p, marks, Level::Connectivity);
	let mut found = Found { max_nodes, ..Found::default() };
	search(&mut engine, limit, &mut found);
	found
}

/// Searches from the engine's current state; the state is restored after.
pub fn search(engine: &mut Engine, limit: usize, found: &mut Found) {
	found.nodes += 1;
	if found.max_nodes > 0 && found.nodes > found.max_nodes {
		found.gave_up = true;
	}
	if found.gave_up || engine.contradiction().is_some() || found.solutions.len() >= limit {
		return;
	}
	let p = engine.puzzle();
	// Branch on a cell with the fewest candidates.
	let Some(cell) = (0..p.num_cells()).filter(|&c| engine.count(c) > 1).min_by_key(|&c| engine.count(c)) else {
		let owner: Vec<Galaxy> = (0..p.num_cells()).map(|c| engine.fixed(c).unwrap()).collect();
		let agrees = engine.marks().iter().all(|m| match *m {
			Mark::Edge { edge, kind } => {
				let (a, b) = p.edge_cells(edge);
				(owner[a] != owner[b]) == (kind == MarkKind::Wall)
			}
			Mark::Paint { cell, galaxy } => owner[cell] == galaxy,
		});
		debug_assert!(agrees, "propagation missed a mark");
		if agrees {
			found.solutions.push(Solution { owner });
		}
		return;
	};
	let k: Galaxy = engine.candidates(cell).next().unwrap();
	for fact in [Fact::In(cell, k), Fact::Out(cell, k)] {
		let cp = engine.checkpoint();
		if engine.assume(fact) {
			search(engine, limit, found);
		}
		engine.undo(cp);
		if found.gave_up || found.solutions.len() >= limit {
			return;
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn finds_unique_solution() {
		let p = Puzzle::from_site_task("emdsnend", 5, 5).unwrap();
		let found = solve(&p, &[], 2);
		assert_eq!(found.solutions.len(), 1);
		assert_eq!(found.solutions[0].site_hash(&p, "emdsnend"), "aff6914058564fe31f7c162386545eee");
	}

	#[test]
	fn counts_several_solutions() {
		// A 2x2 grid with one center in the middle has one solution; with two
		// centers on the middle of the top and bottom rows, also one; a single
		// center in the middle of a 2x4 grid allows only the whole grid.
		let p = Puzzle::new(4, 2, vec![(1, 3)]).unwrap();
		assert_eq!(solve(&p, &[], 5).solutions.len(), 1);
		// Two vertical dominoes' centers on a 2x2 grid: (1,0) and (1,2).
		let p = Puzzle::new(2, 2, vec![(1, 0), (1, 2)]).unwrap();
		assert_eq!(solve(&p, &[], 5).solutions.len(), 1);
		// A 1x3 strip with centers on its two outer cells and the middle cell
		// free: the middle cell cannot be in either galaxy (its mirror is off
		// the grid), so there is no solution.
		let p = Puzzle::new(3, 1, vec![(0, 0), (0, 4)]).unwrap();
		assert_eq!(solve(&p, &[], 5).solutions.len(), 0);
	}
}
