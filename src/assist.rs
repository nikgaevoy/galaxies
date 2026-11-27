//! Help for the player: stepped hints and contradictions in their marks.
//!
//! Both work on the propagation engine started from the player's marks.
//! Rules are applied in levels of increasing difficulty: local rules, then
//! connectivity, then trials (assume a cell is in a galaxy, derive a
//! contradiction). Explanations are chains of [`Step`]s.

use std::collections::{HashMap, HashSet};

use crate::{
	engine::{Cell, Engine, Fact, Galaxy, Level, Mark, MarkKind, ReasonId, Rule},
	puzzle::{Puzzle, Solution},
};

/// How hard a deduction is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Difficulty {
	Local = 1,
	Connectivity = 2,
	Trial = 3,
	/// Not found by the rules; only the solution says so.
	Search = 4,
}

/// What a step concludes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepKind {
	/// A deduction by a rule.
	Rule(Rule),
	/// The cell has a single candidate left.
	Only,
	/// The cells of an edge are in different galaxies (`Wall`) or the same one.
	Edge(MarkKind),
	/// A cell has no candidate left.
	Contradiction,
}

/// One step of an explanation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
	pub kind: StepKind,
	/// The galaxy the step is about, if one.
	pub galaxy: Option<Galaxy>,
	/// Whether the cells are concluded to be in the galaxy (or out of it).
	pub positive: bool,
	/// Cells the step concludes about.
	pub cells: Vec<Cell>,
	/// Cells of the facts the step uses.
	pub premise_cells: Vec<Cell>,
	/// Edges of the player's marks the step uses.
	pub marks: Vec<usize>,
	/// For a trial: the chain that follows from the assumption.
	pub inner: Vec<Step>,
	/// Indices of the earlier steps that establish the facts this step uses.
	pub premise_steps: Vec<usize>,
}

/// A hint: an unmarked edge whose state follows from the marks.
#[derive(Clone, Debug)]
pub struct Hint {
	pub difficulty: Difficulty,
	pub edge: usize,
	pub kind: MarkKind,
	/// Cells around the deduction, for "where to look".
	pub area: Vec<Cell>,
	pub steps: Vec<Step>,
}

#[derive(Clone, Debug)]
pub enum HintOutcome {
	Hint(Hint),
	/// Some marks disagree with the solution; fix them first.
	Errors,
	/// Every edge is marked correctly (walls; no-wall marks are optional).
	Done,
}

/// The result of looking for a contradiction in the marks.
#[derive(Clone, Debug)]
pub enum ContradictionOutcome {
	/// The marks agree with the solution.
	Consistent,
	/// A minimal set of marks (edges) that cannot hold together, with the
	/// chain of deductions (empty if only search shows it).
	Contradiction { marks: Vec<usize>, steps: Vec<Step>, difficulty: Difficulty },
}

/// Whether a mark disagrees with the solution.
pub fn is_wrong(p: &Puzzle, solution: &Solution, m: &Mark) -> bool {
	solution.is_wall(p, m.edge) != (m.kind == MarkKind::Wall)
}

/// Finds the easiest hint for the player's marks.
pub fn hint(p: &Puzzle, solution: &Solution, marks: &[Mark]) -> HintOutcome {
	if marks.iter().any(|m| is_wrong(p, solution, m)) {
		return HintOutcome::Errors;
	}
	let marked: HashSet<usize> = marks.iter().map(|m| m.edge).collect();
	let open: Vec<usize> = (0..p.num_edges()).filter(|e| !marked.contains(e)).collect();
	let unmarked_walls = open.iter().any(|&e| solution.is_wall(p, e));
	if !unmarked_walls {
		return HintOutcome::Done;
	}
	let mut engine = Engine::new(p, marks, Level::Local);
	let mut trials = Trials::default();
	for difficulty in [Difficulty::Local, Difficulty::Connectivity, Difficulty::Trial] {
		match difficulty {
			Difficulty::Local => {}
			Difficulty::Connectivity => {
				engine.set_level(Level::Connectivity);
			}
			_ => {
				let found = trials.run(&mut engine, |e| open.iter().any(|&edge| e.edge_state(edge).is_some()));
				if !found {
					break;
				}
			}
		}
		if engine.contradiction().is_some() {
			// Cannot happen with correct marks; fall back to the solution.
			break;
		}
		if let Some(h) = best_edge(&engine, &open, &trials, difficulty, solution) {
			return HintOutcome::Hint(h);
		}
	}
	// Prefer walls next to the player's marks, then any wall.
	let e = open
		.iter()
		.copied()
		.filter(|&e| solution.is_wall(p, e))
		.min_by_key(|&e| {
			let (a, b) = p.edge_cells(e);
			let near = marks.iter().any(|m| {
				let (x, y) = p.edge_cells(m.edge);
				[x, y].iter().any(|&c| c == a || c == b)
			});
			(!near, e)
		})
		.unwrap();
	let (a, b) = p.edge_cells(e);
	HintOutcome::Hint(Hint {
		difficulty: Difficulty::Search,
		edge: e,
		kind: MarkKind::Wall,
		area: area(p, &[a, b]),
		steps: Vec::new(),
	})
}

/// The open edge with a known state and the cheapest explanation.
fn best_edge(engine: &Engine, open: &[usize], trials: &Trials, difficulty: Difficulty, solution: &Solution) -> Option<Hint> {
	let p = engine.puzzle();
	let mut best: Option<(u32, usize, Vec<Step>)> = None;
	for &e in open {
		let Some(kind) = engine.edge_state(e) else {
			continue;
		};
		debug_assert_eq!(kind == MarkKind::Wall, solution.is_wall(p, e));
		let premises = engine.edge_premises(e);
		let mut chain = Chain::new(engine, trials, None);
		if let Some((c, _, _)) = &best {
			chain.limit = c.saturating_sub(1);
		}
		for &f in &premises {
			chain.fact(f);
		}
		let cost = chain.cost;
		if chain.over() || best.as_ref().is_some_and(|(c, _, _)| *c <= cost) {
			continue;
		}
		let (a, b) = p.edge_cells(e);
		chain.terminal(StepKind::Edge(kind), kind == MarkKind::NoWall, vec![a, b], &premises);
		best = Some((cost, e, chain.steps));
	}
	let (_, e, steps) = best?;
	let (a, b) = p.edge_cells(e);
	let mut focus = vec![a, b];
	for s in steps.iter().rev().take(3) {
		focus.extend(&s.cells);
	}
	Some(Hint {
		difficulty,
		edge: e,
		kind: engine.edge_state(e).unwrap(),
		area: area(p, &focus),
		steps,
	})
}

/// The bounding box of `cells`, grown by one cell, as a list of cells.
fn area(p: &Puzzle, cells: &[Cell]) -> Vec<Cell> {
	let rows = cells.iter().map(|&c| c / p.width);
	let cols = cells.iter().map(|&c| c % p.width);
	let (r0, r1) = (rows.clone().min().unwrap_or(0), rows.max().unwrap_or(0));
	let (c0, c1) = (cols.clone().min().unwrap_or(0), cols.max().unwrap_or(0));
	let (r0, c0) = (r0.saturating_sub(1), c0.saturating_sub(1));
	let (r1, c1) = ((r1 + 1).min(p.height - 1), (c1 + 1).min(p.width - 1));
	(r0..=r1).flat_map(|r| (c0..=c1).map(move |c| p.cell(r, c))).collect()
}

/// How hard a puzzle is: the hardest level of rules needed to solve it.
pub fn rate(p: &Puzzle) -> Difficulty {
	let mut engine = Engine::new(p, &[], Level::Local);
	if engine.solved() {
		return Difficulty::Local;
	}
	engine.set_level(Level::Connectivity);
	if engine.solved() {
		return Difficulty::Connectivity;
	}
	if engine.contradiction().is_none() && Trials::default().run(&mut engine, |e| e.solved()) {
		return Difficulty::Trial;
	}
	Difficulty::Search
}

/// Finds a contradiction in the marks: a minimal set of marks that cannot
/// hold together, with an explanation.
pub fn contradiction(p: &Puzzle, solution: &Solution, marks: &[Mark]) -> ContradictionOutcome {
	if !marks.iter().any(|m| is_wrong(p, solution, m)) {
		return ContradictionOutcome::Consistent;
	}
	// Try the rules by level; the first level that finds a contradiction is
	// used to shrink the set of marks.
	for difficulty in [Difficulty::Connectivity, Difficulty::Trial] {
		let Some(used) = refute(p, marks, difficulty) else {
			continue;
		};
		let mut set: Vec<Mark> = used.iter().map(|&i| marks[i]).collect();
		let mut i = 0;
		while i < set.len() {
			let mut fewer = set.clone();
			fewer.remove(i);
			if let Some(used) = refute(p, &fewer, difficulty) {
				set = used.iter().map(|&j| fewer[j]).collect();
				i = 0;
			} else {
				i += 1;
			}
		}
		let (steps, _) = explain_refutation(p, &set, difficulty).expect("the set was refuted");
		return ContradictionOutcome::Contradiction {
			marks: set.iter().map(|m| m.edge).collect(),
			steps,
			difficulty,
		};
	}
	// The solution is unique, so any wrong mark alone has no solution; the
	// rules just cannot show it in a short chain.
	let wrong = marks.iter().rev().find(|m| is_wrong(p, solution, m)).unwrap();
	ContradictionOutcome::Contradiction {
		marks: vec![wrong.edge],
		steps: Vec::new(),
		difficulty: Difficulty::Search,
	}
}

/// If the rules up to `difficulty` refute `marks`, the indices of the marks
/// the refutation uses.
fn refute(p: &Puzzle, marks: &[Mark], difficulty: Difficulty) -> Option<Vec<usize>> {
	explain_refutation(p, marks, difficulty).map(|(_, used)| used)
}

fn explain_refutation(p: &Puzzle, marks: &[Mark], difficulty: Difficulty) -> Option<(Vec<Step>, Vec<usize>)> {
	let mut engine = Engine::new(p, marks, Level::Connectivity);
	let mut trials = Trials::default();
	if engine.contradiction().is_none() && difficulty >= Difficulty::Trial {
		trials.run(&mut engine, |_| false);
	}
	let cell = engine.contradiction()?;
	let mut chain = Chain::new(&engine, &trials, None);
	let premises = engine.contradiction_premises();
	for &f in &premises {
		chain.fact(f);
	}
	chain.terminal(StepKind::Contradiction, false, vec![cell], &premises);
	let mut used: Vec<usize> = chain.marks.into_iter().collect();
	used.sort_unstable();
	Some((chain.steps, used))
}

/// Trials applied to an engine, with the chains they were refuted by.
#[derive(Default)]
struct Trials {
	/// Inner chain and marks used, by the id of the trial's reason.
	inner: Vec<(ReasonId, Vec<Step>, Vec<usize>)>,
}

impl Trials {
	fn inner(&self, id: ReasonId) -> Option<&(ReasonId, Vec<Step>, Vec<usize>)> {
		self.inner.iter().find(|(i, _, _)| *i == id)
	}

	/// Applies trials until `done` holds, a contradiction appears, or no trial
	/// succeeds. Returns whether `done` holds.
	fn run(&mut self, engine: &mut Engine, done: impl Fn(&Engine) -> bool) -> bool {
		let n = engine.puzzle().num_cells();
		loop {
			if done(engine) {
				return true;
			}
			if engine.contradiction().is_some() {
				return false;
			}
			let mut cells: Vec<Cell> = (0..n).filter(|&c| engine.count(c) > 1).collect();
			cells.sort_by_key(|&c| engine.count(c));
			let mut progress = false;
			for c in cells {
				let ks: Vec<Galaxy> = engine.candidates(c).collect();
				for k in ks {
					if engine.count(c) <= 1 || !engine.allowed(c, k) {
						continue;
					}
					let cp = engine.checkpoint();
					let reasons_before = engine.num_reasons() as ReasonId;
					let assumption = Fact::In(c, k);
					if engine.assume(assumption) {
						engine.undo(cp);
						continue;
					}
					// The assumption failed: collect the chain and its outer premises.
					let mut chain = Chain::new(engine, self, Some(reasons_before));
					let contradiction = engine.contradiction_premises();
					for &f in &contradiction {
						chain.fact(f);
					}
					let cell = engine.contradiction().unwrap();
					chain.terminal(StepKind::Contradiction, false, vec![cell], &contradiction);
					let premises: Vec<Fact> = chain.outer.clone();
					let marks: Vec<usize> = chain.marks.iter().copied().collect();
					let steps = chain.steps;
					engine.undo(cp);
					let id = engine.num_reasons() as ReasonId;
					self.inner.push((id, steps, marks));
					progress = true;
					if !engine.add_trial(assumption, premises) || done(engine) {
						return done(engine);
					}
				}
			}
			if !progress {
				return false;
			}
		}
	}
}

/// Builds the explanation chain of facts.
struct Chain<'a, 'p> {
	engine: &'a Engine<'p>,
	trials: &'a Trials,
	/// Reasons with ids below this are "outer": recorded as premises, not
	/// expanded (used inside trials).
	cut: Option<ReasonId>,
	seen: HashSet<ReasonId>,
	only_seen: HashSet<(Cell, Galaxy)>,
	steps: Vec<Step>,
	/// The step establishing each fact.
	step_of: HashMap<Fact, usize>,
	outer: Vec<Fact>,
	marks: HashSet<usize>,
	cost: u32,
	/// Stop expanding once the cost exceeds this.
	limit: u32,
}

impl<'a, 'p> Chain<'a, 'p> {
	fn new(engine: &'a Engine<'p>, trials: &'a Trials, cut: Option<ReasonId>) -> Self {
		Chain {
			engine,
			trials,
			cut,
			seen: HashSet::new(),
			only_seen: HashSet::new(),
			steps: Vec::new(),
			step_of: HashMap::new(),
			outer: Vec::new(),
			marks: HashSet::new(),
			cost: 0,
			limit: u32::MAX,
		}
	}

	fn over(&self) -> bool {
		self.cost > self.limit
	}

	/// Steps establishing `facts`, without repeats.
	fn premise_steps(&self, facts: &[Fact]) -> Vec<usize> {
		let mut out: Vec<usize> = Vec::new();
		for f in facts {
			if let Some(&i) = self.step_of.get(f)
				&& !out.contains(&i)
			{
				out.push(i);
			}
		}
		out
	}

	/// Adds a final step (an edge or a contradiction) using `premises`.
	fn terminal(&mut self, kind: StepKind, positive: bool, cells: Vec<Cell>, premises: &[Fact]) {
		let premise_steps = self.premise_steps(premises);
		self.steps.push(Step {
			kind,
			galaxy: None,
			positive,
			cells,
			premise_cells: Vec::new(),
			marks: Vec::new(),
			inner: Vec::new(),
			premise_steps,
		});
	}

	fn is_outer(&self, id: ReasonId) -> bool {
		self.cut.is_some_and(|cut| id < cut)
	}

	fn fact(&mut self, f: Fact) {
		if self.over() {
			return;
		}
		match f {
			Fact::Mark(i) => {
				self.marks.insert(i);
			}
			Fact::Out(c, k) => {
				if let Some(id) = self.engine.why_out(c, k) {
					if self.is_outer(id) {
						if !self.outer.contains(&f) {
							self.outer.push(f);
						}
					} else {
						self.reason(id);
					}
				}
			}
			Fact::In(c, k) => {
				let ids = self.engine.fact_reasons(f);
				if let [id] = ids[..] {
					let r = self.engine.reason(id);
					if r.positive && r.galaxy == k && r.cells.contains(&c) {
						if self.is_outer(id) {
							if !self.outer.contains(&f) {
								self.outer.push(f);
							}
						} else {
							self.reason(id);
						}
						return;
					}
				}
				if self.only_seen.contains(&(c, k)) {
					return;
				}
				if ids.iter().all(|&id| self.is_outer(id)) && !ids.is_empty() {
					if !self.outer.contains(&f) {
						self.outer.push(f);
					}
					return;
				}
				for j in self.engine.raw_candidates(c).filter(|&j| j != k).collect::<Vec<_>>() {
					self.fact(Fact::Out(c, j));
				}
				self.only_seen.insert((c, k));
				self.cost += 1;
				let outs: Vec<Fact> = self.engine.raw_candidates(c).filter(|&j| j != k).map(|j| Fact::Out(c, j)).collect();
				let premise_steps = self.premise_steps(&outs);
				self.step_of.insert(f, self.steps.len());
				self.steps.push(Step {
					kind: StepKind::Only,
					galaxy: Some(k),
					positive: true,
					cells: vec![c],
					premise_cells: Vec::new(),
					marks: Vec::new(),
					inner: Vec::new(),
					premise_steps,
				});
			}
		}
	}

	fn reason(&mut self, id: ReasonId) {
		if self.over() || !self.seen.insert(id) {
			return;
		}
		let r = self.engine.reason(id).clone();
		if r.rule == Rule::Center {
			// Visible on the board: not worth a step.
			return;
		}
		for &f in &r.premises {
			self.fact(f);
		}
		let mut premise_cells = Vec::new();
		let mut marks = Vec::new();
		for f in &r.premises {
			match *f {
				Fact::Out(c, _) | Fact::In(c, _) => premise_cells.push(c),
				Fact::Mark(i) => marks.push(self.engine.marks()[i].edge),
			}
		}
		let mut inner = Vec::new();
		if r.rule == Rule::Trial
			&& let Some((_, steps, used)) = self.trials.inner(id)
		{
			inner = steps.clone();
			for &i in used {
				self.marks.insert(i);
			}
		}
		self.cost += r.rule.weight();
		let premise_steps = self.premise_steps(&r.premises);
		let index = self.steps.len();
		for &c in &r.cells {
			let f = if r.positive { Fact::In(c, r.galaxy) } else { Fact::Out(c, r.galaxy) };
			self.step_of.insert(f, index);
			if r.positive {
				// A positive deduction also rules the other galaxies out.
				for j in self.engine.raw_candidates(c).filter(|&j| j != r.galaxy) {
					self.step_of.entry(Fact::Out(c, j)).or_insert(index);
				}
			}
		}
		self.steps.push(Step {
			kind: StepKind::Rule(r.rule),
			galaxy: Some(r.galaxy),
			positive: r.positive,
			cells: r.cells,
			premise_cells,
			marks,
			inner,
			premise_steps,
		});
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::search;

	fn site(task: &str, w: usize, h: usize) -> (Puzzle, Solution) {
		let p = Puzzle::from_site_task(task, w, h).unwrap();
		let s = search::solve(&p, &[], 1).solutions.remove(0);
		(p, s)
	}

	/// Marks every edge by following hints; each hint must be correct.
	fn play_with_hints(task: &str, w: usize, h: usize) -> Vec<Difficulty> {
		let (p, s) = site(task, w, h);
		let mut marks = Vec::new();
		let mut levels = Vec::new();
		loop {
			match hint(&p, &s, &marks) {
				HintOutcome::Hint(h) => {
					assert_eq!(h.kind == MarkKind::Wall, s.is_wall(&p, h.edge), "wrong hint");
					assert!(!marks.iter().any(|m: &Mark| m.edge == h.edge));
					levels.push(h.difficulty);
					marks.push(Mark { edge: h.edge, kind: h.kind });
				}
				HintOutcome::Done => return levels,
				HintOutcome::Errors => panic!("errors without wrong marks"),
			}
		}
	}

	#[test]
	fn hints_solve_easy_puzzle() {
		let levels = play_with_hints("cdcntdwd", 5, 5);
		assert!(levels.iter().all(|&l| l == Difficulty::Local));
	}

	#[test]
	fn hints_solve_hard_puzzle() {
		let levels = play_with_hints("emdsnend", 5, 5);
		assert!(levels.iter().all(|&l| l <= Difficulty::Trial), "{levels:?}");
	}

	#[test]
	fn finds_minimal_contradiction() {
		let (p, s) = site("cdcntdwd", 5, 5);
		// Right marks plus one wrong: no wall between cells 0 and 1.
		let wrong = Mark { edge: p.edge_between(0, 1).unwrap(), kind: MarkKind::NoWall };
		let right = Mark { edge: p.edge_between(0, 5).unwrap(), kind: MarkKind::NoWall };
		match contradiction(&p, &s, &[right, wrong]) {
			ContradictionOutcome::Contradiction { marks, steps, .. } => {
				assert_eq!(marks, [wrong.edge]);
				assert_eq!(steps.last().unwrap().kind, StepKind::Contradiction);
			}
			ContradictionOutcome::Consistent => panic!("missed the contradiction"),
		}
		assert!(matches!(contradiction(&p, &s, &[right]), ContradictionOutcome::Consistent));
	}
}
