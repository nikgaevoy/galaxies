//! Solving a puzzle with CaDiCaL and the connectivity theory.
//!
//! The player's marks are solver assumptions on the wall and membership
//! variables; when they cannot hold, the solver names the marks it needed
//! (failed assumptions).

use std::{
	cell::RefCell,
	collections::{HashMap, HashSet},
	rc::Rc,
	time::{Duration, Instant},
};

use pindakaas::{
	BoolVal, ClauseDatabaseTools, Lit, Valuation, Var,
	solver::{
		Assumptions, FailedAssumptions, SolveResult,
		cadical::Cadical,
		propagation::{
			ClauseBuilder, ClausePersistence, ExternalPropagation, Propagator, PropagatorConfig, Solution as Model,
			SolvingActions,
		},
	},
};

use crate::{
	domains::Domains,
	encoding::Encoding,
	engine::{Mark, MarkKind},
	puzzle::{Puzzle, Solution},
	theory::Connectivity,
};

/// The outcome of solving a puzzle.
#[derive(Clone, Debug)]
pub struct Report {
	/// A solution, or `None` if the puzzle has none (with the marks).
	pub solution: Option<Solution>,
	/// A second, different solution, if uniqueness was checked and failed.
	pub other: Option<Solution>,
	/// Without a solution: indices of marks the solver needed to show it.
	pub failed: Vec<usize>,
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

/// How to solve.
#[derive(Clone, Copy, Debug)]
pub struct Options {
	/// Also look for a second solution.
	pub check_unique: bool,
	/// Propagate connectivity on partial assignments, not only check models.
	pub propagate: bool,
}

impl Default for Options {
	fn default() -> Self {
		Options { check_unique: true, propagate: true }
	}
}

/// The connectivity theory as a CaDiCaL propagator: it checks complete models
/// and, when `PROPAGATE`, also partial assignments, answering with cut
/// clauses.
struct Theory<const PROPAGATE: bool> {
	connectivity: Connectivity,
	galaxy_of: HashMap<Var, usize>,
	/// Current values of observed variables, with a trail for backtracking.
	value: HashMap<Var, bool>,
	trail: Vec<Var>,
	levels: Vec<usize>,
	/// Galaxies with variables assigned since the last propagation.
	dirty: Vec<usize>,
	is_dirty: Vec<bool>,
	pending: Vec<Vec<Lit>>,
	added: HashSet<Vec<Lit>>,
	checks: usize,
	cuts: usize,
}

impl<const PROPAGATE: bool> Theory<PROPAGATE> {
	fn new(connectivity: Connectivity, galaxies: usize) -> Self {
		let galaxy_of = connectivity.galaxy_of_vars().into_iter().collect();
		Theory {
			connectivity,
			galaxy_of,
			value: HashMap::new(),
			trail: Vec::new(),
			levels: Vec::new(),
			dirty: Vec::new(),
			is_dirty: vec![false; galaxies],
			pending: Vec::new(),
			added: HashSet::new(),
			checks: 0,
			cuts: 0,
		}
	}

	fn queue(&mut self, clauses: Vec<Vec<Lit>>) {
		for mut c in clauses {
			c.sort_unstable_by_key(|l| l.var());
			if self.added.insert(c.clone()) {
				self.cuts += 1;
				self.pending.push(c);
			}
		}
	}
}

impl<const PROPAGATE: bool> Propagator for Theory<PROPAGATE> {
	fn check_solution(&mut self, _slv: &mut dyn SolvingActions, model: Model<'_>) -> bool {
		self.checks += 1;
		let clauses = self.connectivity.check(|l| model.value(l));
		self.queue(clauses);
		self.pending.is_empty()
	}

	fn notify_assignment(&mut self, lits: &[Lit]) {
		for &l in lits {
			let v = l.var();
			if self.value.insert(v, !l.is_negated()).is_none() {
				self.trail.push(v);
			}
			if let Some(&k) = self.galaxy_of.get(&v)
				&& !self.is_dirty[k]
			{
				self.is_dirty[k] = true;
				self.dirty.push(k);
			}
		}
	}

	fn notify_new_decision_level(&mut self) {
		self.levels.push(self.trail.len());
	}

	fn notify_backtrack(&mut self, new_level: usize, _restart: bool) {
		if new_level < self.levels.len() {
			let keep = self.levels[new_level];
			self.levels.truncate(new_level);
			for v in self.trail.drain(keep..) {
				self.value.remove(&v);
			}
		}
		// Unassigning only makes galaxies reach further: nothing to redo.
		for k in self.dirty.drain(..) {
			self.is_dirty[k] = false;
		}
	}

	fn propagate(&mut self, _slv: &mut dyn SolvingActions) -> Option<Lit> {
		if PROPAGATE && !self.dirty.is_empty() {
			let ks: Vec<usize> = self.dirty.drain(..).collect();
			for &k in &ks {
				self.is_dirty[k] = false;
			}
			let value = &self.value;
			let clauses = self.connectivity.propagate(&ks, |l| value.get(&l.var()).map(|&b| b != l.is_negated()));
			self.queue(clauses);
		}
		None
	}

	fn provide_clause(&mut self, _slv: &mut dyn SolvingActions, mut clause: ClauseBuilder<'_>) -> Option<ClausePersistence> {
		clause.extend(self.pending.pop()?);
		Some(ClausePersistence::Irredundant)
	}
}

impl PropagatorConfig for Theory<false> {
	const CHECK_ONLY: bool = true;
}

impl PropagatorConfig for Theory<true> {}

/// Solves `puzzle` without marks (see [`solve_with`]).
pub fn solve(puzzle: &Puzzle, check_unique: bool) -> Report {
	solve_with(puzzle, &[], Options { check_unique, ..Options::default() })
}

/// Solves `puzzle` under the player's `marks`.
pub fn solve_with(puzzle: &Puzzle, marks: &[Mark], options: Options) -> Report {
	if options.propagate {
		solve_impl::<true>(puzzle, marks, options)
	} else {
		solve_impl::<false>(puzzle, marks, options)
	}
}

fn solve_impl<const PROPAGATE: bool>(puzzle: &Puzzle, marks: &[Mark], options: Options) -> Report
where
	Theory<PROPAGATE>: PropagatorConfig,
{
	let mut stats = Stats::default();
	let unsolvable = |stats| Report { solution: None, other: None, failed: Vec::new(), stats };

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
	stats.vars = enc.vars.len() + enc.walls.len();
	stats.clauses = enc.num_clauses;

	// Each mark as an assumption literal (`None`: it cannot hold at all).
	let assumption = |m: &Mark| -> Option<BoolVal> {
		match *m {
			Mark::Edge { edge, kind } => {
				let w = *enc.walls.get(edge)?;
				Some(BoolVal::Lit(if kind == MarkKind::Wall { w } else { !w }))
			}
			Mark::Paint { cell, galaxy } => enc.member.get(galaxy).and_then(|m| m.get(cell)).copied(),
		}
	};
	let mut lits: Vec<(usize, Lit)> = Vec::new();
	for (i, m) in marks.iter().enumerate() {
		match assumption(m) {
			Some(BoolVal::Lit(l)) => lits.push((i, l)),
			Some(BoolVal::Const(true)) => {}
			_ => {
				stats.solve_time = start.elapsed();
				return Report { solution: None, other: None, failed: vec![i], stats };
			}
		}
	}

	let theory = Rc::new(RefCell::new(Theory::<PROPAGATE>::new(Connectivity::new(puzzle, &enc), puzzle.num_galaxies())));
	// Connecting resets the observed variables, so observe afterwards.
	slv.connect_propagator(Rc::clone(&theory));
	for &v in &enc.vars {
		slv.add_observed_var(v);
	}

	enum Outcome {
		Sat(Solution, Vec<Lit>),
		Unsat(Vec<usize>),
	}
	let solve_once = |slv: &mut Cadical| match slv.solve_assuming(lits.iter().map(|&(_, l)| l)) {
		SolveResult::Satisfied(model) => {
			let solution = enc.solution(|l| model.value(l));
			let blocking: Vec<Lit> = enc.vars.iter().map(|&v| Lit::from(v)).filter(|&l| model.value(l)).map(|l| !l).collect();
			Outcome::Sat(solution, blocking)
		}
		SolveResult::Unsatisfiable(fail) => Outcome::Unsat(lits.iter().filter(|&&(_, l)| fail.fail(l)).map(|&(i, _)| i).collect()),
		SolveResult::Unknown => unreachable!("no limits are set"),
	};

	let mut report = Report { solution: None, other: None, failed: Vec::new(), stats: Stats::default() };
	match solve_once(&mut slv) {
		Outcome::Unsat(failed) => report.failed = failed,
		Outcome::Sat(solution, blocking) => {
			report.solution = Some(solution);
			// Some cell of any other solution is outside the galaxy it has here.
			if options.check_unique
				&& slv.add_clause(blocking.iter().copied()).is_ok()
				&& let Outcome::Sat(other, _) = solve_once(&mut slv)
			{
				report.other = Some(other);
			}
		}
	}
	stats.solve_time = start.elapsed();
	let theory = theory.borrow();
	stats.checks = theory.checks;
	stats.cuts = theory.cuts;
	report.stats = stats;
	report
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn both_theories_solve() {
		let p = Puzzle::from_site_task("emdsnend", 5, 5).unwrap();
		for propagate in [false, true] {
			let r = solve_with(&p, &[], Options { check_unique: true, propagate });
			assert_eq!(r.solution.unwrap().site_hash(&p, "emdsnend"), "aff6914058564fe31f7c162386545eee");
			assert!(r.other.is_none());
		}
	}

	#[test]
	fn marks_are_assumptions() {
		let p = Puzzle::from_site_task("cdcntdwd", 5, 5).unwrap();
		let right = Mark::Edge { edge: p.edge_between(0, 5).unwrap(), kind: MarkKind::NoWall };
		let wrong = Mark::Edge { edge: p.edge_between(0, 1).unwrap(), kind: MarkKind::NoWall };
		let r = solve_with(&p, &[right], Options::default());
		assert!(r.solution.is_some());
		let r = solve_with(&p, &[right, wrong], Options::default());
		assert!(r.solution.is_none());
		assert!(r.failed.contains(&1), "{:?}", r.failed);
		let paint = Mark::Paint { cell: p.cell(2, 0), galaxy: 2 };
		let r = solve_with(&p, &[paint], Options::default());
		assert!(r.solution.is_none());
	}
}
