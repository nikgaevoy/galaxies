//! Solving a puzzle with CaDiCaL and the connectivity theory.

use std::{
	cell::RefCell,
	rc::Rc,
	time::{Duration, Instant},
};

use pindakaas::{
	ClauseDatabaseTools, Lit, Valuation,
	solver::{
		SolveResult, Solver,
		cadical::Cadical,
		propagation::{
			ClauseBuilder, ClausePersistence, ExternalPropagation, Propagator, PropagatorConfig,
			Solution as Model, SolvingActions,
		},
	},
};

use crate::{
	domains::Domains,
	encoding::Encoding,
	puzzle::{Puzzle, Solution},
	theory::Connectivity,
};

/// The outcome of solving a puzzle.
#[derive(Clone, Debug)]
pub struct Report {
	/// A solution, or `None` if the puzzle has none.
	pub solution: Option<Solution>,
	/// A second, different solution, if uniqueness was checked and failed.
	pub other: Option<Solution>,
	pub stats: Stats,
}

#[derive(Clone, Debug, Default)]
pub struct Stats {
	/// Cells whose galaxy is known after preprocessing.
	pub fixed_cells: usize,
	pub vars: usize,
	pub clauses: usize,
	/// Complete models checked by the theory.
	pub checks: usize,
	/// Cut clauses added by the theory.
	pub cuts: usize,
	pub preprocess_time: Duration,
	pub solve_time: Duration,
}

/// The connectivity theory as a CaDiCaL propagator that only checks complete
/// models and answers with cut clauses.
struct CheckOnly {
	connectivity: Connectivity,
	pending: Vec<Vec<Lit>>,
	checks: usize,
	cuts: usize,
}

impl Propagator for CheckOnly {
	fn check_solution(&mut self, _slv: &mut dyn SolvingActions, model: Model<'_>) -> bool {
		self.checks += 1;
		let clauses = self.connectivity.check(|l| model.value(l));
		self.cuts += clauses.len();
		self.pending.extend(clauses);
		self.pending.is_empty()
	}

	fn provide_clause(
		&mut self,
		_slv: &mut dyn SolvingActions,
		mut clause: ClauseBuilder<'_>,
	) -> Option<ClausePersistence> {
		clause.extend(self.pending.pop()?);
		Some(ClausePersistence::Irredundant)
	}
}

impl PropagatorConfig for CheckOnly {
	const CHECK_ONLY: bool = true;
}

/// Solves `puzzle`; with `check_unique`, also looks for a second solution.
pub fn solve(puzzle: &Puzzle, check_unique: bool) -> Report {
	let mut stats = Stats::default();
	let unsolvable = |stats| Report { solution: None, other: None, stats };

	let start = Instant::now();
	let Ok(domains) = Domains::compute(puzzle) else {
		stats.preprocess_time = start.elapsed();
		return unsolvable(stats);
	};
	stats.fixed_cells = (0..puzzle.num_cells()).filter(|&c| domains.fixed(c).is_some()).count();
	stats.preprocess_time = start.elapsed();

	let start = Instant::now();
	let mut slv = Cadical::default();
	let Ok(enc) = Encoding::new(puzzle, &domains, &mut slv) else {
		stats.solve_time = start.elapsed();
		return unsolvable(stats);
	};
	stats.vars = enc.vars.len();
	stats.clauses = enc.num_clauses;

	let theory = Rc::new(RefCell::new(CheckOnly {
		connectivity: Connectivity::new(puzzle, &enc),
		pending: Vec::new(),
		checks: 0,
		cuts: 0,
	}));
	// Connecting resets the observed variables, so observe afterwards.
	slv.connect_propagator(Rc::clone(&theory));
	for &v in &enc.vars {
		slv.add_observed_var(v);
	}

	let solve_once = |slv: &mut Cadical| match slv.solve() {
		SolveResult::Satisfied(model) => {
			let solution = enc.solution(|l| model.value(l));
			let blocking: Vec<Lit> = enc
				.vars
				.iter()
				.map(|&v| Lit::from(v))
				.filter(|&l| model.value(l))
				.map(|l| !l)
				.collect();
			Some((solution, blocking))
		}
		SolveResult::Unsatisfiable(_) => None,
		SolveResult::Unknown => unreachable!("no limits are set"),
	};

	let first = solve_once(&mut slv);
	let mut other = None;
	if check_unique {
		if let Some((_, blocking)) = &first {
			// Some cell of any other solution is outside the galaxy it has here.
			if slv.add_clause(blocking.iter().copied()).is_ok() {
				other = solve_once(&mut slv).map(|(s, _)| s);
			}
		}
	}
	stats.solve_time = start.elapsed();
	let theory = theory.borrow();
	stats.checks = theory.checks;
	stats.cuts = theory.cuts;
	Report { solution: first.map(|(s, _)| s), other, stats }
}
