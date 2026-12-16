//! Help for the player: stepped hints and contradictions in their marks.
//!
//! Both work on the propagation engine started from the player's marks
//! (walls, crosses and painted cells). Rules are applied in levels of
//! increasing difficulty: local rules, then connectivity, then cut-offs
//! (imagine a galaxy taking a cell: does it cut a cell off?), then trials
//! (assume a cell is in a galaxy, derive a contradiction). Explanations are
//! chains of [`Step`]s.

use std::collections::{HashMap, HashSet};

use crate::{
	engine::{self, Cell, Cutoff, Engine, Fact, Galaxy, Level, Mark, MarkKind, ONLY_WEIGHT, ReasonId, Rule, step_weight},
	puzzle::{Puzzle, Solution},
};

/// How hard a deduction is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Difficulty {
	Local = 1,
	Connectivity = 2,
	/// Cut-offs (see [`Rule::Cutoff`]).
	Advanced = 3,
	Trial = 4,
	/// Not found by the rules; only the solution says so.
	Search = 5,
}

/// What a step concludes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepKind {
	/// A deduction by a rule.
	Rule(Rule),
	/// The cell has a single candidate left.
	Only,
	/// The facts cannot hold together.
	Contradiction,
}

/// One step of an explanation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Step {
	pub kind: StepKind,
	/// The galaxy the step is about, if one.
	pub galaxy: Option<Galaxy>,
	/// Whether the cells are concluded to be in the galaxy (or out of it); for
	/// an edge, whether it has no wall.
	pub positive: bool,
	/// Cells the step concludes about (for an edge: its two cells).
	pub cells: Vec<Cell>,
	/// The edges the step concludes about.
	pub edges: Vec<usize>,
	/// Cells of the facts the step uses.
	pub premise_cells: Vec<Cell>,
	/// Edges of the facts the step uses (other than the player's marks).
	pub premise_edges: Vec<usize>,
	/// The player's marks the step uses.
	pub marks: Vec<Mark>,
	/// For a trial: the chain that follows from the assumption.
	pub inner: Vec<Step>,
	/// Indices of the earlier steps that establish the facts this step uses.
	pub premise_steps: Vec<usize>,
	/// Whether all the step uses is in sight on the board.
	pub in_sight: bool,
	/// For a step inside a trial: the steps of the enclosing chain that
	/// establish the facts it uses from outside the trial.
	pub outer_steps: Vec<usize>,
	/// For a cut-off: the cells imagined in the galaxy and the cell cut off.
	pub cutoff: Option<Cutoff>,
}

/// What a hint tells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
	/// There is a wall on the edge.
	Wall(usize),
	/// The cell is in the galaxy.
	Paint(Cell, Galaxy),
}

/// A hint: a fact that follows from the marks.
#[derive(Clone, Debug)]
pub struct Hint {
	pub difficulty: Difficulty,
	pub target: Target,
	/// Cells around the deduction, for "where to look".
	pub area: Vec<Cell>,
	pub steps: Vec<Step>,
}

#[derive(Clone, Debug)]
pub enum HintOutcome {
	Hint(Hint),
	/// Some marks disagree with the solution; fix them first.
	Errors,
	/// Every wall is marked.
	Done,
}

/// The result of looking for a contradiction in the marks.
#[derive(Clone, Debug)]
pub enum ContradictionOutcome {
	/// The marks agree with the solution.
	Consistent,
	/// A minimal set of marks that cannot hold together, with the chain of
	/// deductions (empty if only search shows it). When the marks can be
	/// followed to the contradiction without trials, `story` is that chain,
	/// from the marks on; its steps name the facts from without the marks by
	/// `outer_steps`, which are the steps of `steps` establishing them.
	Contradiction { marks: Vec<Mark>, steps: Vec<Step>, story: Vec<Step>, difficulty: Difficulty },
}

/// Whether a mark disagrees with the solution.
pub fn is_wrong(p: &Puzzle, solution: &Solution, m: &Mark) -> bool {
	match *m {
		Mark::Edge { edge, kind } => solution.is_wall(p, edge) != (kind == MarkKind::Wall),
		Mark::Paint { cell, galaxy } => solution.owner[cell] != galaxy,
	}
}

/// Whether the player sees a cell's galaxy without deducing anything: it
/// touches the center, lies in a closed region, or is painted.
fn visible(engine: &Engine, cell: Cell, k: Galaxy) -> bool {
	if engine.center_cells(k).contains(&cell) {
		return true;
	}
	let ids = engine.fact_reasons(Fact::In(cell, k));
	!ids.is_empty() && ids.iter().all(|&id| matches!(engine.reason(id).rule, Rule::Center | Rule::Region | Rule::Mark))
}

/// Finds the easiest hint for the player's marks.
pub fn hint(p: &Puzzle, solution: &Solution, marks: &[Mark]) -> HintOutcome {
	hint_focused(p, solution, marks, &[])
}

/// [`hint`], preferring, among the easiest hints, facts about the `focus`
/// cells (the player's question marks): their galaxy or a wall next to them.
pub fn hint_focused(p: &Puzzle, solution: &Solution, marks: &[Mark], focus: &[Cell]) -> HintOutcome {
	if marks.iter().any(|m| is_wrong(p, solution, m)) {
		return HintOutcome::Errors;
	}
	// Walls the player has, also those between cells painted differently.
	let walled: HashSet<usize> =
		engine::player_walls(p, marks).iter().enumerate().filter(|(_, w)| w.is_some()).map(|(e, _)| e).collect();
	let open_walls: Vec<usize> = (0..p.num_edges()).filter(|&e| solution.is_wall(p, e) && !walled.contains(&e)).collect();
	if open_walls.is_empty() {
		return HintOutcome::Done;
	}
	let painted: HashSet<Cell> = marks
		.iter()
		.filter_map(|m| match *m {
			Mark::Paint { cell, .. } => Some(cell),
			_ => None,
		})
		.collect();
	let open_cells: Vec<Cell> = (0..p.num_cells()).filter(|c| !painted.contains(c)).collect();
	let mut engine = Engine::explaining(p, marks, Level::Local);
	let mut trials = Trials::default();
	for difficulty in [Difficulty::Local, Difficulty::Connectivity, Difficulty::Advanced, Difficulty::Trial] {
		match difficulty {
			Difficulty::Local => {}
			Difficulty::Connectivity => {
				engine.set_level(Level::Connectivity);
			}
			Difficulty::Advanced => {
				engine.set_level(Level::Advanced);
			}
			_ => {
				let found = trials.run_for_hint(&mut engine, !focus.is_empty(), |e, tr, bound| {
					best_target(e, &open_walls, &open_cells, tr, difficulty, focus, bound).map(|(rank, _)| rank)
				});
				if !found {
					break;
				}
			}
		}
		if engine.contradiction().is_some() {
			// Cannot happen with correct marks; fall back to the solution.
			break;
		}
		if let Some((_, h)) = best_target(&engine, &open_walls, &open_cells, &trials, difficulty, focus, None) {
			return HintOutcome::Hint(h);
		}
	}
	// Prefer walls next to the player's marks, then any wall.
	let touches = |e: usize| {
		let (a, b) = p.edge_cells(e);
		marks.iter().any(|m| match *m {
			Mark::Edge { edge, .. } => {
				let (x, y) = p.edge_cells(edge);
				[x, y].iter().any(|&c| c == a || c == b)
			}
			Mark::Paint { cell, .. } => cell == a || cell == b,
		})
	};
	let e = open_walls.iter().copied().min_by_key(|&e| (!touches(e), e)).unwrap();
	let (a, b) = p.edge_cells(e);
	HintOutcome::Hint(Hint { difficulty: Difficulty::Search, target: Target::Wall(e), area: area(p, &[a, b]), steps: Vec::new() })
}

/// Hint targets the engine has established: unmarked walls, then cells whose
/// galaxy is known but not visible.
fn targets(engine: &Engine, open_walls: &[usize], open_cells: &[Cell]) -> Vec<(Target, Fact)> {
	let mut out: Vec<(Target, Fact)> = open_walls
		.iter()
		.filter(|&&e| engine.edge_state(e) == Some(MarkKind::Wall))
		.map(|&e| (Target::Wall(e), Fact::Wall(e)))
		.collect();
	for &c in open_cells {
		if let Some(k) = engine.fixed(c)
			&& !visible(engine, c, k)
		{
			out.push((Target::Paint(c, k), Fact::In(c, k)));
		}
	}
	out
}

/// The target with the cheapest explanation, preferring the focus cells
/// (and walls first on ties), with its rank: (not about a focus cell, cost);
/// only one ranked below `bound`, if given.
#[allow(clippy::too_many_arguments)]
fn best_target(
	engine: &Engine,
	open_walls: &[usize],
	open_cells: &[Cell],
	trials: &Trials,
	difficulty: Difficulty,
	focus: &[Cell],
	bound: Option<(bool, u32)>,
) -> Option<((bool, u32), Hint)> {
	let p = engine.puzzle();
	let focused = |t: &Target| match *t {
		Target::Wall(e) => {
			let (a, b) = p.edge_cells(e);
			focus.contains(&a) || focus.contains(&b)
		}
		Target::Paint(c, _) => focus.contains(&c),
	};
	// Ranked by (not focused, cost).
	let mut best: Option<((bool, u32), Target, Vec<Step>)> = None;
	let mut all = targets(engine, open_walls, open_cells);
	all.sort_by_key(|(t, _)| !focused(t));
	for (target, fact) in all {
		let rank_focus = !focused(&target);
		// A cell's galaxy says more than a wall: worth a short step more.
		let preference = if matches!(target, Target::Paint(..)) { PAINT_PREFERENCE } else { 0 };
		let mut chain = Chain::new(engine, trials, None);
		let beat = best.as_ref().map(|(r, _, _)| *r).or(bound);
		if let Some((f, c)) = beat {
			if f && !rank_focus {
				// A focused target beats any other.
			} else if f == rank_focus {
				chain.limit = (c + preference).saturating_sub(1);
			} else {
				continue;
			}
		}
		chain.fact(fact);
		let rank = (rank_focus, chain.cost.saturating_sub(preference));
		if chain.over() || beat.is_some_and(|r| r <= rank) {
			continue;
		}
		best = Some((rank, target, chain.steps));
	}
	let (rank, target, steps) = best?;
	let mut focus = match target {
		Target::Wall(e) => {
			let (a, b) = p.edge_cells(e);
			vec![a, b]
		}
		Target::Paint(c, _) => vec![c],
	};
	for s in steps.iter().rev().take(3) {
		focus.extend(&s.cells);
	}
	Some((rank, Hint { difficulty, target, area: area(p, &focus), steps }))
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

/// Trials from which a puzzle of `cells` cells counts as very hard: two, or
/// one per 200 cells on big grids, where trials are needed in more places.
/// With cut-offs drawn between them, trials are few.
pub fn very_hard_trials(cells: usize) -> usize {
	(cells / 200).max(2)
}

/// How hard a puzzle is for a player.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Grade {
	/// Local rules suffice.
	Easy,
	/// Connectivity is needed.
	Medium,
	/// Cut-offs are needed, no trials.
	Advanced,
	/// One trial is needed.
	Hard,
	/// Several trials, or more than trials.
	VeryHard,
}

/// The grade of a puzzle of `cells` cells rated `(difficulty, trials)` by
/// [`rate_detail`].
pub fn grade(difficulty: Difficulty, trials: usize, cells: usize) -> Grade {
	match difficulty {
		Difficulty::Local => Grade::Easy,
		Difficulty::Connectivity => Grade::Medium,
		Difficulty::Advanced => Grade::Advanced,
		Difficulty::Trial if trials < very_hard_trials(cells) => Grade::Hard,
		_ => Grade::VeryHard,
	}
}

/// How hard a puzzle is: the hardest level of rules needed to solve it.
pub fn rate(p: &Puzzle) -> Difficulty {
	rate_detail(p).0
}

/// [`rate`] and the number of trials needed (0 below [`Difficulty::Trial`]).
pub fn rate_detail(p: &Puzzle) -> (Difficulty, usize) {
	rate_bounded(p, usize::MAX)
}

/// [`rate_detail`], counting at most `max_trials` trials: a puzzle needing
/// more is rated `(Difficulty::Trial, max_trials)`, without looking further.
/// Enough to tell grades apart (see [`very_hard_trials`]), and quicker.
pub fn rate_bounded(p: &Puzzle, max_trials: usize) -> (Difficulty, usize) {
	let mut engine = Engine::new(p, &[], Level::Local);
	if engine.solved() {
		return (Difficulty::Local, 0);
	}
	engine.set_level(Level::Connectivity);
	if engine.solved() {
		return (Difficulty::Connectivity, 0);
	}
	engine.set_level(Level::Advanced);
	if engine.solved() {
		return (Difficulty::Advanced, 0);
	}
	let mut trials = Trials::default();
	let done = engine.contradiction().is_none() && trials.run(&mut engine, |e, t| e.solved() || t.inner.len() >= max_trials);
	let count = trials.inner.len();
	if done { (Difficulty::Trial, count) } else { (Difficulty::Search, count) }
}

/// Finds a contradiction in the marks: a minimal set of marks that cannot
/// hold together, with an explanation.
pub fn contradiction(p: &Puzzle, solution: &Solution, marks: &[Mark]) -> ContradictionOutcome {
	if !marks.iter().any(|m| is_wrong(p, solution, m)) {
		return ContradictionOutcome::Consistent;
	}
	// Try the rules by level; the first level that finds a contradiction is
	// used to shrink the set of marks.
	for difficulty in [Difficulty::Connectivity, Difficulty::Advanced, Difficulty::Trial] {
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
		// On the board as the player has it: their right marks are known.
		let known: Vec<Mark> = marks.iter().copied().filter(|m| !set.contains(m) && !is_wrong(p, solution, m)).collect();
		if let Some((story, steps)) = mark_story(p, &known, &set, level_of(difficulty)) {
			return ContradictionOutcome::Contradiction { marks: set, steps, story, difficulty };
		}
		let (steps, _) = explain_refutation(p, &set, difficulty).expect("the set was refuted");
		return ContradictionOutcome::Contradiction { marks: set, steps, story: Vec::new(), difficulty };
	}
	// The solution is unique, so any wrong mark alone has no solution; the
	// rules just cannot show it in a short chain.
	let wrong = marks.iter().rev().find(|m| is_wrong(p, solution, m)).unwrap();
	ContradictionOutcome::Contradiction { marks: vec![*wrong], steps: Vec::new(), story: Vec::new(), difficulty: Difficulty::Search }
}

/// The marks followed to a contradiction, as a person would: on the board
/// with the `known` marks, all that follows; then the marks, each an
/// assumption, and what follows from them up to the contradiction (without
/// trials). Returns that chain (its steps name the facts from before the marks
/// by `outer_steps`) and the chain explaining those facts.
fn mark_story(p: &Puzzle, known: &[Mark], marks: &[Mark], level: Level) -> Option<(Vec<Step>, Vec<Step>)> {
	let mut engine = Engine::explaining(p, known, level);
	if engine.contradiction().is_some() {
		return None;
	}
	let trials = Trials::default();
	let cp = engine.checkpoint();
	let before = engine.num_reasons() as ReasonId;
	let refuted = marks.iter().any(|m| {
		let fact = match *m {
			Mark::Edge { edge, kind } => Fact::edge(edge, kind),
			Mark::Paint { cell, galaxy } => Fact::In(cell, galaxy),
		};
		!engine.assume(fact)
	});
	if !refuted {
		engine.undo(cp);
		return None;
	}
	let mut chain = Chain::new(&engine, &trials, Some(before));
	chain.conflict();
	let outer_facts = chain.outer.clone();
	let mut story = chain.steps;
	// The facts from before the marks, explained; the story names them by
	// their steps there.
	let mut outer = Chain::new(&engine, &trials, None);
	for &f in &outer_facts {
		outer.fact(f);
	}
	let here: Vec<Option<usize>> = outer_facts.iter().map(|f| outer.step_of.get(f).copied()).collect();
	for s in &mut story {
		let mut named: Vec<usize> = s.outer_steps.iter().filter_map(|&i| here.get(i).copied().flatten()).collect();
		named.sort_unstable();
		named.dedup();
		s.outer_steps = named;
	}
	let steps = outer.steps;
	engine.undo(cp);
	Some((story, steps))
}

/// If the rules up to `difficulty` refute `marks`, the indices of the marks
/// the refutation uses (some refutation, not the simplest).
fn refute(p: &Puzzle, marks: &[Mark], difficulty: Difficulty) -> Option<Vec<usize>> {
	refutation(Engine::new(p, marks, level_of(difficulty)), difficulty).map(|(_, used)| used)
}

/// The simplest refutation of `marks` by the rules up to `difficulty`: its
/// chain and the marks it uses.
fn explain_refutation(p: &Puzzle, marks: &[Mark], difficulty: Difficulty) -> Option<(Vec<Step>, Vec<usize>)> {
	refutation(Engine::explaining(p, marks, level_of(difficulty)), difficulty)
}

/// The engine level for rules up to `difficulty` (trials besides).
fn level_of(difficulty: Difficulty) -> Level {
	match difficulty {
		Difficulty::Local => Level::Local,
		Difficulty::Connectivity => Level::Connectivity,
		_ => Level::Advanced,
	}
}

fn refutation(mut engine: Engine, difficulty: Difficulty) -> Option<(Vec<Step>, Vec<usize>)> {
	let mut trials = Trials::default();
	if engine.contradiction().is_none() && difficulty >= Difficulty::Trial {
		trials.run(&mut engine, |_, _| false);
	}
	engine.contradiction()?;
	let mut chain = Chain::new(&engine, &trials, None);
	chain.conflict();
	let mut used: Vec<usize> = chain.marks.iter().copied().collect();
	used.sort_unstable();
	Some((chain.steps, used))
}

/// How many times as much a step under an assumption costs as one about the
/// board: the assumption has to be kept in mind all along.
const HYPOTHETICAL: u32 = 2;

/// The rules a trial follows its assumption with: no cut-offs (imagining
/// within the imagined), which are also slow.
const TRIAL_LEVEL: Level = Level::Connectivity;

/// How much more explanation a cell's galaxy is worth than a wall: a wall
/// and then the cell's last galaxy left (see [`Rule::weight`]).
const PAINT_PREFERENCE: u32 = ONLY_WEIGHT + 5;

/// What a trial adds to an explanation besides its premises.
fn trial_cost(refutation: u32) -> u32 {
	Rule::Trial.weight() + HYPOTHETICAL * refutation
}

/// A refuted assumption: the chain from it to a contradiction, the marks
/// and outer facts (premises) the chain uses, and its cost.
struct Refutation {
	assumption: Fact,
	steps: Vec<Step>,
	premises: Vec<Fact>,
	marks: Vec<usize>,
	cost: u32,
}

impl Refutation {
	/// The cell of an assumption about a cell.
	fn cell(&self) -> Cell {
		match self.assumption {
			Fact::In(c, _) | Fact::Out(c, _) => c,
			_ => usize::MAX,
		}
	}
}

/// Trials applied to an engine, with the chains they were refuted by.
#[derive(Default)]
struct Trials {
	/// Inner chain, marks used and the chain's cost, by the id of the
	/// trial's reason.
	inner: Vec<(ReasonId, Vec<Step>, Vec<usize>, u32)>,
}

impl Trials {
	fn inner(&self, id: ReasonId) -> Option<&(ReasonId, Vec<Step>, Vec<usize>, u32)> {
		self.inner.iter().find(|(i, ..)| *i == id)
	}

	/// Assumes `assumption`; if that leads to a contradiction, the
	/// refutation (the engine is back where it was either way).
	fn refute(&self, engine: &mut Engine, assumption: Fact) -> Option<Refutation> {
		let cp = engine.checkpoint();
		let reasons_before = engine.num_reasons() as ReasonId;
		if engine.assume_at(assumption, TRIAL_LEVEL) {
			engine.undo(cp);
			return None;
		}
		let mut chain = Chain::new(engine, self, Some(reasons_before));
		chain.conflict();
		let refutation = Refutation {
			assumption,
			premises: chain.outer.clone(),
			marks: chain.marks.iter().copied().collect(),
			cost: chain.cost,
			steps: chain.steps,
		};
		engine.undo(cp);
		Some(refutation)
	}

	/// Applies a refuted assumption's opposite. Returns false on a
	/// contradiction.
	fn apply(&mut self, engine: &mut Engine, r: &Refutation) -> bool {
		let id = engine.num_reasons() as ReasonId;
		self.inner.push((id, r.steps.clone(), r.marks.clone(), r.cost));
		engine.add_trial(r.assumption, r.premises.clone(), HYPOTHETICAL * r.cost)
	}

	/// For a hint: of the assumptions the engine can refute (a cell with few
	/// galaxies left in one of them, a wall or no wall between such cells),
	/// applies the one with the cheapest whole explanation of a target, by
	/// `best` (the rank of the best target ranked below a bound, if any; ranks
	/// of targets about focus cells start with false); also the trials that
	/// together leave a cell one galaxy. While no target follows, applies the
	/// cheapest trial and looks again, a few times. Returns whether a target
	/// follows (longer chains of trials are past explaining).
	fn run_for_hint(
		&mut self,
		engine: &mut Engine,
		focus: bool,
		best: impl Fn(&Engine, &Trials, Option<(bool, u32)>) -> Option<(bool, u32)>,
	) -> bool {
		const ROUNDS: usize = 3;
		// Trials tried by their whole explanation, per round.
		const TRY: usize = 60;
		// Refutations at most this costly are tried as lemmas, all at once.
		const LEMMAS: [u32; 3] = [60, 100, 150];
		// Galaxies left in a cell worth assuming about.
		const FEW: usize = 4;
		for _ in 0..ROUNDS {
			if best(engine, self, None).is_some() {
				return true;
			}
			if engine.contradiction().is_some() {
				return false;
			}
			// Assumptions a person would try: about cells with few galaxies
			// left, and edges between such cells.
			let few = |c: Cell| (2..=FEW).contains(&engine.count(c));
			let p = engine.puzzle();
			let mut assumptions: Vec<Fact> = Vec::new();
			for c in 0..p.num_cells() {
				if few(c) {
					assumptions.extend(engine.candidates(c).map(|k| Fact::In(c, k)));
				}
			}
			for e in 0..p.num_edges() {
				let (a, b) = p.edge_cells(e);
				if engine.edge_state(e).is_none() && engine.count(a) <= FEW && engine.count(b) <= FEW {
					assumptions.extend([Fact::Wall(e), Fact::NoWall(e)]);
				}
			}
			// Each refutation with the least its trial adds to an explanation:
			// the trial, the refutation and the explanation of its premises.
			let refutations: Vec<Refutation> = assumptions.into_iter().filter_map(|a| self.refute(engine, a)).collect();
			let mut refuted: Vec<(u32, Refutation)> = refutations
				.into_iter()
				.map(|r| {
					let mut chain = Chain::new(engine, self, None);
					for &f in &r.premises {
						chain.fact(f);
					}
					(trial_cost(r.cost) + chain.cost, r)
				})
				.collect();
			if refuted.is_empty() {
				return false;
			}
			refuted.sort_by_key(|(least, _)| *least);
			// The whole explanation of the best target after each trial. No
			// target was known before, so its explanation has the trial in it:
			// trials are tried in that order while they could still beat the
			// best.
			let mut choice: Option<((bool, u32), Vec<usize>)> = None;
			let consider = |trials: &mut Trials, engine: &mut Engine, choice: &mut Option<((bool, u32), Vec<usize>)>, group: Vec<usize>| {
				let bound = choice.as_ref().map(|(b, _)| *b);
				let cp = engine.checkpoint();
				let before = trials.inner.len();
				let applied = group.iter().all(|&i| trials.apply(engine, &refuted[i].1));
				if applied
					&& let Some(rank) = best(engine, trials, bound)
					&& bound.is_none_or(|b| rank < b)
				{
					*choice = Some((rank, group.clone()));
				}
				trials.inner.truncate(before);
				engine.undo(cp);
			};
			for (i, (least, _)) in refuted.iter().enumerate().take(TRY) {
				if choice.as_ref().is_some_and(|(b, _)| (!focus, least.saturating_sub(PAINT_PREFERENCE)) >= *b) {
					break;
				}
				consider(self, engine, &mut choice, vec![i]);
			}
			// Cells whose other galaxies are each refuted: the trials together
			// leave one.
			let mut by_cell: HashMap<Cell, Vec<usize>> = HashMap::new();
			for (i, (_, r)) in refuted.iter().enumerate() {
				if let Fact::In(c, _) = r.assumption {
					by_cell.entry(c).or_default().push(i);
				}
			}
			// The least such a group adds: each trial with its refutation, and
			// the costliest explanation of the premises of one.
			let least = |g: &[usize]| {
				let trials: u32 = g.iter().map(|&i| trial_cost(refuted[i].1.cost)).sum();
				trials + g.iter().map(|&i| refuted[i].0 - trial_cost(refuted[i].1.cost)).max().unwrap_or(0)
			};
			let mut groups: Vec<(u32, Vec<usize>)> = by_cell
				.into_values()
				.filter(|g| g.len() >= 2 && engine.count(refuted[g[0]].1.cell()) == g.len() + 1)
				.map(|g| (least(&g), g))
				.collect();
			groups.sort();
			for (least, group) in groups.into_iter().take(TRY) {
				if choice.as_ref().is_some_and(|(b, _)| (!focus, least.saturating_sub(PAINT_PREFERENCE)) >= *b) {
					break;
				}
				consider(self, engine, &mut choice, group);
			}
			// Short refutations as lemmas, all at once: a target may follow
			// from a few short trials more simply than from one long one (only
			// the trials it uses are in its explanation).
			for limit in LEMMAS {
				let group: Vec<usize> = (0..refuted.len()).filter(|&i| refuted[i].1.cost <= limit).collect();
				if group.len() >= 2 {
					consider(self, engine, &mut choice, group);
				}
			}
			// Without a target, the cheapest trial, to look again.
			let group = choice.map_or_else(|| vec![0], |(_, g)| g);
			for i in group {
				if !self.apply(engine, &refuted[i].1) {
					return false;
				}
			}
		}
		// Longer chains of trials are past explaining.
		false
	}

	/// Applies trials until `done` holds, a contradiction appears, or no trial
	/// succeeds. Returns whether `done` holds.
	fn run(&mut self, engine: &mut Engine, done: impl Fn(&Engine, &Trials) -> bool) -> bool {
		let n = engine.puzzle().num_cells();
		loop {
			if done(engine, self) {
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
					if engine.assume_at(assumption, TRIAL_LEVEL) {
						engine.undo(cp);
						continue;
					}
					// The assumption failed: collect the chain and its outer premises.
					let mut chain = Chain::new(engine, self, Some(reasons_before));
					chain.conflict();
					let premises: Vec<Fact> = chain.outer.clone();
					let marks: Vec<usize> = chain.marks.iter().copied().collect();
					let cost = chain.cost;
					let steps = chain.steps;
					engine.undo(cp);
					let id = engine.num_reasons() as ReasonId;
					self.inner.push((id, steps, marks, cost));
					progress = true;
					if !engine.add_trial(assumption, premises, HYPOTHETICAL * cost) || done(engine, self) {
						return done(engine, self);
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
	/// The step establishing each fact, and the step of each reason.
	step_of: HashMap<Fact, usize>,
	step_of_reason: HashMap<ReasonId, usize>,
	outer: Vec<Fact>,
	/// Indices of the marks used.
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
			step_of_reason: HashMap::new(),
			outer: Vec::new(),
			marks: HashSet::new(),
			cost: 0,
			limit: u32::MAX,
		}
	}

	fn over(&self) -> bool {
		self.cost > self.limit
	}



	fn is_outer(&self, id: ReasonId) -> bool {
		self.cut.is_some_and(|cut| id < cut)
	}

	fn add_outer(&mut self, f: Fact) {
		if !self.outer.contains(&f) {
			self.outer.push(f);
		}
	}

	/// Of `facts`, those from outside the trial (not established by a step
	/// here), by their place among the outer facts.
	fn outer_of(&self, facts: &[Fact]) -> Vec<usize> {
		facts.iter().filter(|f| !self.step_of.contains_key(f)).filter_map(|f| self.outer.iter().position(|o| o == f)).collect()
	}

	/// The mark behind a fact, if the fact is just the player's mark.
	fn mark_of(&self, f: Fact) -> Option<usize> {
		if let Fact::Mark(i) = f {
			return Some(i);
		}
		let ids = self.engine.fact_reasons(f);
		match ids[..] {
			[id] if self.engine.reason(id).rule == Rule::Mark => match self.engine.reason(id).premises.first() {
				Some(Fact::Mark(i)) => Some(*i),
				_ => None,
			},
			_ => None,
		}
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

	/// Explains the engine's contradiction, ending with a contradiction step.
	fn conflict(&mut self) {
		let Some(c) = self.engine.contradiction().cloned() else {
			return;
		};
		for &f in &c.facts {
			self.fact(f);
		}
		for &id in &c.reasons {
			self.reason(id);
		}
		let mut premise_steps = self.premise_steps(&c.facts);
		for id in &c.reasons {
			if let Some(&i) = self.step_of_reason.get(id)
				&& !premise_steps.contains(&i)
			{
				premise_steps.push(i);
			}
		}
		let mut marks = Vec::new();
		for &f in &c.facts {
			if let Some(i) = self.mark_of(f) {
				self.marks.insert(i);
				marks.push(self.engine.marks()[i]);
			}
		}
		let outer_steps = self.outer_of(&c.facts);
		self.steps.push(Step {
			kind: StepKind::Contradiction,
			galaxy: None,
			positive: false,
			cells: c.cells,
			edges: c.edges,
			premise_cells: Vec::new(),
			premise_edges: Vec::new(),
			marks,
			inner: Vec::new(),
			premise_steps,
			in_sight: false,
			outer_steps,
			cutoff: None,
		});
	}

	fn fact(&mut self, f: Fact) {
		if self.over() {
			return;
		}
		match f {
			Fact::Mark(i) => {
				self.marks.insert(i);
			}
			Fact::Out(..) | Fact::Wall(_) | Fact::NoWall(_) => {
				for id in self.engine.fact_reasons(f) {
					if self.is_outer(id) {
						self.add_outer(f);
					} else {
						self.reason(id);
					}
				}
			}
			Fact::In(c, k) => {
				let ids = self.engine.fact_reasons(f);
				// A deduction putting the cell in k (an assumption, a mirror, a
				// path...), the cheapest if several; else each other galaxy is
				// ruled out.
				let direct = ids
					.iter()
					.copied()
					.filter(|&id| {
						let r = self.engine.reason(id);
						r.positive && r.galaxy == Some(k) && r.cells.contains(&c)
					})
					.min_by_key(|&id| self.engine.reason(id).cost);
				if let Some(id) = direct {
					if self.is_outer(id) {
						self.add_outer(f);
					} else {
						self.reason(id);
					}
					return;
				}
				if self.only_seen.contains(&(c, k)) {
					return;
				}
				if ids.iter().all(|&id| self.is_outer(id)) && !ids.is_empty() {
					self.add_outer(f);
					return;
				}
				let outs: Vec<Fact> = self.engine.raw_candidates(c).filter(|&j| j != k).map(|j| Fact::Out(c, j)).collect();
				for &o in &outs {
					self.fact(o);
				}
				self.only_seen.insert((c, k));
				self.cost += ONLY_WEIGHT;
				let premise_steps = self.premise_steps(&outs);
				let outer_steps = self.outer_of(&outs);
				self.step_of.insert(f, self.steps.len());
				self.steps.push(Step {
					kind: StepKind::Only,
					galaxy: Some(k),
					positive: true,
					cells: vec![c],
					edges: Vec::new(),
					premise_cells: Vec::new(),
					premise_edges: Vec::new(),
					marks: Vec::new(),
					inner: Vec::new(),
					premise_steps,
					in_sight: false,
					outer_steps,
					cutoff: None,
				});
			}
		}
	}

	fn reason(&mut self, id: ReasonId) {
		if self.over() || !self.seen.insert(id) {
			return;
		}
		let r = self.engine.reason(id).clone();
		match r.rule {
			// Visible on the board: not worth a step.
			Rule::Center => return,
			Rule::Mark => {
				for f in &r.premises {
					if let Fact::Mark(i) = f {
						self.marks.insert(*i);
					}
				}
				return;
			}
			_ => {}
		}
		for &f in &r.premises {
			self.fact(f);
		}
		let mut premise_cells = Vec::new();
		let mut premise_edges = Vec::new();
		let mut marks = Vec::new();
		for &f in &r.premises {
			if let Some(i) = self.mark_of(f) {
				self.marks.insert(i);
				marks.push(self.engine.marks()[i]);
				continue;
			}
			match f {
				Fact::Out(c, _) | Fact::In(c, _) => premise_cells.push(c),
				Fact::Wall(e) | Fact::NoWall(e) => premise_edges.push(e),
				Fact::Mark(_) => {}
			}
		}
		let mut inner = Vec::new();
		let mut inner_cost = 0;
		if r.rule == Rule::Trial
			&& let Some((_, steps, used, cost)) = self.trials.inner(id)
		{
			inner = steps.clone();
			inner_cost = *cost;
			for &i in used {
				self.marks.insert(i);
			}
			// The trial's steps name the outside facts they use by their place
			// among its premises: now by the steps here establishing them.
			let here: Vec<Option<usize>> = r.premises.iter().map(|f| self.step_of.get(f).copied()).collect();
			for s in &mut inner {
				let mut outer: Vec<usize> = s.outer_steps.iter().filter_map(|&i| here.get(i).copied().flatten()).collect();
				outer.sort_unstable();
				outer.dedup();
				s.outer_steps = outer;
			}
		}
		// A trial costs its refutation too, a step made under an assumption
		// more than one about the board.
		let in_sight = r.premises.iter().all(|&f| self.engine.in_sight(f));
		self.cost += step_weight(r.rule, in_sight) + HYPOTHETICAL * inner_cost;
		let premise_steps = self.premise_steps(&r.premises);
		let index = self.steps.len();
		self.step_of_reason.insert(id, index);
		for f in r.conclusions() {
			self.step_of.insert(f, index);
		}
		if r.positive
			&& let Some(k) = r.galaxy
		{
			// A positive deduction also rules the other galaxies out.
			for &c in &r.cells {
				for j in self.engine.raw_candidates(c).filter(|&j| j != k) {
					self.step_of.entry(Fact::Out(c, j)).or_insert(index);
				}
			}
		}
		self.steps.push(Step {
			kind: StepKind::Rule(r.rule),
			galaxy: r.galaxy,
			positive: r.positive,
			cells: r.cells,
			edges: r.edge.into_iter().collect(),
			premise_cells,
			premise_edges,
			marks,
			inner,
			premise_steps,
			in_sight,
			outer_steps: self.outer_of(&r.premises),
			cutoff: r.cutoff.map(|c| *c),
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

	/// Plays by hints; each hint must be right and must not be a visible fact.
	fn play_with_hints(task: &str, w: usize, h: usize) -> Vec<Difficulty> {
		let (p, s) = site(task, w, h);
		let mut marks: Vec<Mark> = Vec::new();
		let mut levels = Vec::new();
		loop {
			match hint(&p, &s, &marks) {
				HintOutcome::Hint(h) => {
					let mark = match h.target {
						Target::Wall(e) => {
							assert!(s.is_wall(&p, e), "wrong wall hint");
							Mark::Edge { edge: e, kind: MarkKind::Wall }
						}
						Target::Paint(c, k) => {
							assert_eq!(s.owner[c], k, "wrong paint hint");
							assert!(!p.center_cells(k).contains(&c), "hint about a center cell");
							Mark::Paint { cell: c, galaxy: k }
						}
					};
					assert!(!marks.contains(&mark));
					levels.push(h.difficulty);
					marks.push(mark);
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

	/// Hints with trials on a generated hard puzzle (cut-offs are not
	/// enough): one trial each, briefly explained; steps inside name the
	/// facts they use from outside the trial by their steps.
	#[test]
	fn trial_hints_are_short() {
		let (p, s) = site("kzqucimzvfzjzfvnheczzbkeh", 10, 10);
		assert_eq!(rate_detail(&p).0, Difficulty::Trial);
		let mut marks: Vec<Mark> = Vec::new();
		let (mut trial_hints, mut outside) = (0, 0);
		while let HintOutcome::Hint(h) = hint(&p, &s, &marks) {
			if h.difficulty == Difficulty::Trial {
				trial_hints += 1;
				let trials: Vec<&Step> = h.steps.iter().filter(|s| s.kind == StepKind::Rule(Rule::Trial)).collect();
				let size = h.steps.len() + trials.iter().map(|s| s.inner.len()).sum::<usize>();
				assert!(trials.len() == 1 && size <= 40, "{} trials, {size} steps", trials.len());
				for t in &trials {
					for inner in &t.inner {
						assert!(inner.outer_steps.iter().all(|&j| j < h.steps.len()));
						outside += inner.outer_steps.len();
					}
				}
			}
			marks.push(match h.target {
				Target::Wall(e) => Mark::Edge { edge: e, kind: MarkKind::Wall },
				Target::Paint(c, k) => Mark::Paint { cell: c, galaxy: k },
			});
		}
		assert!(trial_hints > 0 && outside > 0);
	}

	/// A 12x13 puzzle a player solved by connectivity alone, rated as
	/// needing 4 trials before cut-offs: now advanced, and hints need no trial.
	#[test]
	fn connectivity_puzzle_needs_no_trials() {
		let centers = vec![
			(0, 1), (1, 13), (4, 0), (4, 2), (4, 13), (4, 21), (6, 13), (6, 19), (9, 13), (10, 1), (13, 6), (13, 9), (13, 13), (14, 1),
			(15, 4), (15, 16), (16, 1), (16, 14), (16, 18), (16, 21), (17, 8), (17, 11), (18, 15), (18, 21), (19, 1), (19, 6), (20, 8),
			(20, 18), (21, 4), (21, 10), (22, 18), (23, 1), (23, 13), (23, 22), (24, 7), (24, 18),
		];
		let p = Puzzle::new(12, 13, centers).unwrap();
		assert_eq!(rate_detail(&p), (Difficulty::Advanced, 0));
		let s = search::solve(&p, &[], 1).solutions.remove(0);
		let mut marks: Vec<Mark> = Vec::new();
		let mut cutoffs = 0;
		while let HintOutcome::Hint(h) = hint(&p, &s, &marks) {
			assert!(h.difficulty <= Difficulty::Advanced, "{:?}", h.difficulty);
			cutoffs += usize::from(h.difficulty == Difficulty::Advanced);
			marks.push(match h.target {
				Target::Wall(e) => Mark::Edge { edge: e, kind: MarkKind::Wall },
				Target::Paint(c, k) => Mark::Paint { cell: c, galaxy: k },
			});
		}
		assert!(cutoffs > 0);
	}

	/// A position from a player's screenshot (a generated 10x10 hard puzzle,
	/// with their walls and paint) where the simplest single trial took 20
	/// steps; a cut-off does without.
	fn screenshot_position() -> (Puzzle, Solution, Vec<Mark>) {
		let centers = vec![
			(0, 3), (0, 13), (2, 17), (3, 8), (4, 10), (4, 17), (6, 3), (6, 12), (7, 0), (9, 16),
			(10, 8), (10, 10), (10, 18), (12, 4), (14, 7), (14, 16), (15, 0), (16, 7), (17, 17), (18, 8),
		];
		let p = Puzzle::new(10, 10, centers).unwrap();
		let s = search::solve(&p, &[], 1).solutions.remove(0);
		// Walls above and left of cells (row, column).
		let above = [(1, 1), (1, 2), (1, 4), (1, 5), (1, 6), (1, 7), (1, 8), (1, 9), (2, 8), (2, 9), (3, 4), (3, 8), (3, 9), (4, 4), (7, 3), (7, 4), (7, 8), (8, 3), (8, 4), (8, 8), (8, 9), (9, 3), (9, 4)];
		let left = [(0, 4), (1, 4), (2, 5), (5, 4), (5, 5), (2, 6), (5, 6), (4, 7), (1, 8), (2, 8), (4, 8), (8, 8), (9, 8), (5, 9), (3, 1), (4, 1), (7, 1), (8, 1), (3, 3), (6, 3), (6, 2)];
		let mut marks: Vec<Mark> = Vec::new();
		for (r, c) in above {
			marks.push(Mark::Edge { edge: p.edge_between(p.cell(r - 1, c), p.cell(r, c)).unwrap(), kind: MarkKind::Wall });
		}
		for (r, c) in left {
			marks.push(Mark::Edge { edge: p.edge_between(p.cell(r, c - 1), p.cell(r, c)).unwrap(), kind: MarkKind::Wall });
		}
		for (r, c, k) in [(4, 4, 10), (5, 4, 10), (6, 4, 10), (2, 6, 7), (3, 6, 7), (4, 6, 7)] {
			marks.push(Mark::Paint { cell: p.cell(r, c), galaxy: k });
		}
		(p, s, marks)
	}

	#[test]
	fn screenshot_hint_is_a_cutoff() {
		let (p, s, marks) = screenshot_position();
		let HintOutcome::Hint(h) = hint(&p, &s, &marks) else { panic!("no hint") };
		assert_eq!(h.difficulty, Difficulty::Advanced);
		assert!(h.steps.len() <= 16, "{} steps", h.steps.len());
		// The galaxy imagined with the corridors to the cell and its mirror,
		// cutting a cell off every galaxy.
		let cut = h.steps.iter().find_map(|s| s.cutoff.as_ref()).expect("no cut-off");
		assert!(cut.taken.len() > 2 && cut.galaxy.is_none(), "{cut:?}");
	}

	#[test]
	fn hints_prefer_question_marks() {
		let (p, s) = site("emdsnend", 5, 5);
		let plain = match hint(&p, &s, &[]) {
			HintOutcome::Hint(h) => h,
			_ => panic!("no hint"),
		};
		// Ask about a cell the plain hint is not about; the hint should be
		// about it if anything that easy is known about it.
		for c in 0..p.num_cells() {
			if let Target::Paint(pc, _) = plain.target
				&& pc == c
			{
				continue;
			}
			if let HintOutcome::Hint(h) = hint_focused(&p, &s, &[], &[c]) {
				let about = match h.target {
					Target::Paint(x, _) => x == c,
					Target::Wall(e) => {
						let (a, b) = p.edge_cells(e);
						a == c || b == c
					}
				};
				if about {
					assert!(h.difficulty <= plain.difficulty);
					return;
				}
			}
		}
		panic!("no hint ever followed a question mark");
	}

	#[test]
	fn painted_walls_count_as_marked() {
		let (p, s) = site("cdcntdwd", 5, 5);
		// Paint every cell: all walls are there, nothing left to hint.
		let marks: Vec<Mark> = (0..p.num_cells()).map(|c| Mark::Paint { cell: c, galaxy: s.owner[c] }).collect();
		assert!(matches!(hint(&p, &s, &marks), HintOutcome::Done));
	}

	#[test]
	fn finds_minimal_contradiction() {
		let (p, s) = site("cdcntdwd", 5, 5);
		// Right marks plus one wrong: no wall between cells 0 and 1.
		let wrong = Mark::Edge { edge: p.edge_between(0, 1).unwrap(), kind: MarkKind::NoWall };
		let right = Mark::Edge { edge: p.edge_between(0, 5).unwrap(), kind: MarkKind::NoWall };
		match contradiction(&p, &s, &[right, wrong]) {
			ContradictionOutcome::Contradiction { marks, steps, story, .. } => {
				assert_eq!(marks, [wrong]);
				// Told from the mark on, to the contradiction.
				let chain = if story.is_empty() { &steps } else { &story };
				assert_eq!(chain.last().unwrap().kind, StepKind::Contradiction);
				assert!(story.is_empty() || story[0].kind == StepKind::Rule(Rule::Assumption));
			}
			ContradictionOutcome::Consistent => panic!("missed the contradiction"),
		}
		assert!(matches!(contradiction(&p, &s, &[right]), ContradictionOutcome::Consistent));
		// A wrong paint.
		let paint = Mark::Paint { cell: p.cell(2, 0), galaxy: 2 };
		match contradiction(&p, &s, &[right, paint]) {
			ContradictionOutcome::Contradiction { marks, .. } => assert_eq!(marks, [paint]),
			ContradictionOutcome::Consistent => panic!("missed the wrong paint"),
		}
	}
}

#[cfg(test)]
mod screenshot12 {
	use super::*;
	use crate::search;

	/// A 12x12 position from a player's screenshot (their walls and paint)
	/// where the hint was a trial whose steps use facts from outside it; now
	/// a cut-off resting on reachability.
	#[test]
	fn cutoff_names_outside_facts() {
		let centers = vec![
			(0, 12), (2, 11), (5, 15), (5, 22), (6, 1), (7, 19), (8, 7), (8, 13), (9, 0), (10, 4), (10, 12), (14, 6), (14, 15),
			(15, 3), (17, 0), (16, 18), (18, 5), (18, 12), (19, 14), (20, 22), (20, 4), (21, 16), (22, 3), (22, 9), (22, 13), (22, 19),
		];
		let p = Puzzle::new(12, 12, centers).unwrap();
		let s = search::solve(&p, &[], 1).solutions.remove(0);
		// Walls above and left of cells (row, column).
		let above = [(1, 4), (1, 6), (2, 5), (2, 8), (3, 1), (4, 0), (4, 7), (5, 6), (6, 0), (6, 6), (6, 11), (7, 1), (8, 9),
			(9, 2), (9, 3), (9, 4), (9, 5), (9, 6), (9, 7), (9, 8), (9, 9), (9, 10), (9, 11), (10, 2), (10, 3), (10, 6), (10, 8),
			(11, 1), (11, 2), (11, 4), (11, 5), (11, 6), (11, 7), (11, 9), (11, 10)];
		let left = [(1, 1), (2, 1), (4, 1), (5, 1), (7, 1), (8, 1), (9, 1), (10, 1), (3, 2), (4, 2), (5, 2), (9, 2), (5, 3), (7, 3), (8, 3),
			(7, 4), (9, 4), (10, 4), (11, 4), (3, 5), (5, 6), (9, 6), (11, 6), (2, 7), (3, 7), (5, 7), (6, 7), (9, 7), (10, 8), (11, 8),
			(2, 9), (3, 9), (4, 9), (5, 9), (10, 9), (11, 9), (0, 11), (1, 11), (2, 11), (3, 11), (4, 11), (5, 11), (9, 11), (10, 11), (11, 11)];
		let mut marks: Vec<Mark> = Vec::new();
		for (r, c) in above {
			marks.push(Mark::Edge { edge: p.edge_between(p.cell(r - 1, c), p.cell(r, c)).unwrap(), kind: MarkKind::Wall });
		}
		for (r, c) in left {
			marks.push(Mark::Edge { edge: p.edge_between(p.cell(r, c - 1), p.cell(r, c)).unwrap(), kind: MarkKind::Wall });
		}
		// Painted areas: each in the galaxy of its first cell.
		let areas: [&[(usize, usize)]; 17] = [
			&[(2, 9), (2, 10), (3, 9), (3, 10), (4, 9), (4, 10), (5, 9), (5, 10)],
			&[(0, 11), (1, 11), (2, 11), (3, 11), (4, 11), (5, 11)],
			&[(7, 0), (8, 0), (9, 0), (10, 0)],
			&[(9, 2), (9, 3)],
			&[(9, 6)],
			&[(5, 6)],
			&[(10, 8), (11, 8)],
			&[(9, 11), (10, 11), (11, 11)],
			&[(11, 4), (11, 5)],
			&[(11, 6), (11, 7)],
			&[(11, 9), (11, 10)],
			&[(1, 0), (2, 0), (3, 0), (3, 1), (4, 1), (5, 1)],
			&[(2, 1), (2, 2), (3, 2), (3, 3), (3, 4), (4, 3), (4, 4), (5, 3), (5, 4), (5, 5), (6, 5), (6, 6)],
			&[(3, 5), (3, 6), (4, 6), (4, 7), (5, 7), (5, 8)],
			&[(9, 4), (9, 5), (9, 7), (9, 8), (9, 9), (9, 10), (10, 4), (10, 5), (10, 6), (10, 7), (10, 9), (10, 10)],
			&[(4, 0), (5, 0)],
			&[(10, 1), (10, 2), (10, 3)],
		];
		for area in areas {
			let k = s.owner[p.cell(area[0].0, area[0].1)];
			for &(r, c) in area {
				marks.push(Mark::Paint { cell: p.cell(r, c), galaxy: k });
			}
		}
		assert!(!marks.iter().any(|m| is_wrong(&p, &s, m)));
		let HintOutcome::Hint(h) = hint(&p, &s, &marks) else { panic!("no hint") };
		assert_eq!(h.difficulty, Difficulty::Advanced);
		let cut = h.steps.iter().find(|s| s.kind == StepKind::Rule(Rule::Cutoff)).expect("no cut-off");
		assert!(cut.premise_steps.iter().any(|&j| h.steps[j].kind == StepKind::Rule(Rule::Unreachable)), "{:?}", cut.premise_steps);
	}
}


#[cfg(test)]
mod screenshot1213 {
	use super::*;
	use crate::search;

	pub fn position() -> (Puzzle, Solution, Vec<Mark>) {
		let centers = vec![
			(1, 3), (2, 8), (1, 16), (4, 1), (4, 21), (7, 10), (7, 14), (8, 4), (8, 19), (10, 6), (10, 15), (11, 20), (12, 11),
			(13, 1), (13, 16), (15, 20), (16, 9), (19, 9), (19, 19), (22, 18), (23, 6), (23, 21), (24, 17),
		];
		let p = Puzzle::new(12, 13, centers).unwrap();
		let s = search::solve(&p, &[], 1).solutions.remove(0);
		let above = [(2, 1), (2, 2), (2, 8), (3, 0), (3, 7), (4, 9), (5, 7), (5, 10), (6, 8), (7, 10), (8, 4), (8, 5), (8, 8),
			(9, 4), (9, 5), (9, 9), (9, 10), (11, 3), (11, 4), (11, 5), (11, 9), (11, 10), (11, 11), (12, 8), (12, 9)];
		let left = [(2, 2), (6, 2), (7, 2), (3, 7), (4, 7), (3, 8), (4, 8), (6, 8), (7, 8), (12, 8), (6, 9), (7, 9), (11, 9), (2, 10), (11, 10), (12, 10)];
		let mut marks: Vec<Mark> = Vec::new();
		for (r, c) in above {
			marks.push(Mark::Edge { edge: p.edge_between(p.cell(r - 1, c), p.cell(r, c)).unwrap(), kind: MarkKind::Wall });
		}
		for (r, c) in left {
			marks.push(Mark::Edge { edge: p.edge_between(p.cell(r, c - 1), p.cell(r, c)).unwrap(), kind: MarkKind::Wall });
		}
		// Painted areas, each in the galaxy of the center they hold.
		type Area<'a> = (&'a [(usize, usize)], (usize, usize));
		let areas: [Area; 3] = [
			(&[(2, 7), (5, 7), (5, 8), (8, 8)], (10, 15)),
			(&[(7, 10), (7, 11), (8, 9), (8, 10)], (15, 20)),
			(&[(3, 7), (4, 7)], (7, 14)),
		];
		for (area, center) in areas {
			let k = p.centers.iter().position(|&c| c == center).unwrap();
			for &(r, c) in area {
				marks.push(Mark::Paint { cell: p.cell(r, c), galaxy: k });
			}
		}
		(p, s, marks)
	}

	/// A wrong paint on a 12x13 board from a player's screenshot: the
	/// contradiction is told from that mark on, with the right marks known.
	#[test]
	fn contradiction_is_told_from_the_mark() {
		let (p, s, marks) = position();
		let ContradictionOutcome::Contradiction { marks: set, story, steps, .. } = contradiction(&p, &s, &marks) else { panic!("none") };
		let wrong = Mark::Paint { cell: p.cell(8, 9), galaxy: 15 };
		assert_eq!(set, [wrong]);
		assert_eq!(story[0].kind, StepKind::Rule(Rule::Assumption));
		assert_eq!(story[0].cells, [p.cell(8, 9)]);
		assert_eq!(story.last().unwrap().kind, StepKind::Contradiction);
		assert!(story.len() <= 30, "{} steps", story.len());
		// Facts from before the mark are steps of the outer chain.
		assert!(story.iter().flat_map(|s| &s.outer_steps).all(|&j| j < steps.len()));
	}
}
