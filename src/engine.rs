//! Propagation engine: the galaxies each cell may still belong to and the
//! state of each edge (wall, no wall, unknown), narrowed by deduction rules,
//! with the reason of every deduction recorded so that hints and errors can
//! be explained.
//!
//! A galaxy whose mirror of the cell is off the grid is never a candidate
//! (geometry, not a fact worth explaining). Every other removal ("the cell is
//! not in galaxy k") and every known edge is a fact with a [`Reason`].
//!
//! An engine made for explaining ([`Engine::explaining`]) applies deductions
//! cheapest first (Knuth's generalization of Dijkstra's algorithm): a
//! deduction costs its rule's weight (see [`step_weight`]) plus what its
//! premises cost, so each fact keeps its cheapest derivation, the simplest to
//! explain. Otherwise deductions apply as they come, which is faster.
//! Connectivity rules run only when nothing else follows, cut-offs (see
//! [`Rule::Cutoff`]) only when nothing else at all does. The facts derived
//! do not depend on the order.

use std::{
	cmp::Reverse,
	collections::{BinaryHeap, VecDeque},
};

use crate::puzzle::Puzzle;

pub type Cell = usize;
pub type Galaxy = usize;
pub type ReasonId = u32;

const NONE: u32 = u32::MAX;

/// The state of an edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MarkKind {
	/// The two cells are in different galaxies.
	Wall,
	/// The two cells are in the same galaxy.
	NoWall,
}

/// A player's mark.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mark {
	/// A wall or a cross on edge `edge` (see [`Puzzle::edge_cells`]).
	Edge { edge: usize, kind: MarkKind },
	/// The cell is painted in the galaxy's color: it is in the galaxy.
	Paint { cell: Cell, galaxy: Galaxy },
}

/// A fact about the solution.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fact {
	/// The cell is not in the galaxy.
	Out(Cell, Galaxy),
	/// The cell is in the galaxy.
	In(Cell, Galaxy),
	/// There is a wall on the edge.
	Wall(usize),
	/// There is no wall on the edge.
	NoWall(usize),
	/// The player's mark with this index (in the engine's mark list).
	Mark(usize),
}

impl Fact {
	/// The edge fact of a given state.
	pub fn edge(e: usize, kind: MarkKind) -> Fact {
		match kind {
			MarkKind::Wall => Fact::Wall(e),
			MarkKind::NoWall => Fact::NoWall(e),
		}
	}
}

/// The rule behind a deduction.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rule {
	/// The cell is touched by the galaxy's center.
	Center,
	/// The mirror of the cell about the center cannot be in the galaxy.
	Symmetry,
	/// The mirror of the cell about the center is in the galaxy.
	MirrorIn,
	/// The cells cannot be reached from the center through cells of the galaxy.
	Unreachable,
	/// Every path from the center to a cell of the galaxy goes through the cell.
	Articulation,
	/// The cells (a cell and its mirror) are not in the galaxy: with them,
	/// and with the cells every path from the center to them goes through,
	/// the galaxy would cut a cell off from every galaxy it may be in, or a
	/// known cell off from its center (see [`Cutoff`]).
	Cutoff,
	/// A wall separates the cell from a cell of the galaxy.
	Wall,
	/// The cell has no wall to a cell that is not in the galaxy.
	NoWall,
	/// The cells form a region closed by wall marks with this galaxy's
	/// center as its only center.
	Region,
	/// Edge: the two cells cannot be in the same galaxy, so there is a wall.
	Separate,
	/// Edge: both cells are in the same galaxy, so there is no wall.
	Join,
	/// Edge: walls do not end at a vertex (exactly one wall around a vertex
	/// is impossible).
	Vertex,
	/// The player's mark.
	Mark,
	/// An assumption (search decision or trial).
	Assumption,
	/// Assuming the opposite leads to a contradiction.
	Trial,
}

/// The weight of a cell having a single galaxy left (see [`Rule::weight`]).
pub const ONLY_WEIGHT: u32 = 10;

/// What a deduction costs a person to follow: its rule's weight, halved when
/// all it uses is in sight (see [`Engine::in_sight`]); a mirror of a cell in
/// sight is a glance.
pub fn step_weight(rule: Rule, in_sight: bool) -> u32 {
	match rule {
		Rule::Trial => rule.weight(),
		Rule::Symmetry | Rule::MirrorIn if in_sight => 2,
		_ if in_sight => rule.weight().div_ceil(2),
		_ => rule.weight(),
	}
}

impl Rule {
	/// Rough difficulty of the rule for a human, used to rank explanations:
	/// a closed area is seen at a glance; a mirror of a known cell, a wall or
	/// cross with what it separates or joins, and the vertex rule take a
	/// look; ruling a galaxy out by its mirror, or a wall by disjoint
	/// galaxies, takes a thought; reachability and articulation take more, a
	/// cut-off (imagining the galaxy there) more still, and a trial most
	/// (besides its refutation).
	pub fn weight(self) -> u32 {
		match self {
			Rule::Center | Rule::Mark | Rule::Assumption => 0,
			Rule::Region => 3,
			Rule::MirrorIn | Rule::Wall | Rule::NoWall | Rule::Join | Rule::Vertex => 5,
			Rule::Symmetry | Rule::Separate => 10,
			Rule::Unreachable => 20,
			Rule::Articulation => 30,
			Rule::Cutoff => 40,
			Rule::Trial => 50,
		}
	}
}

/// A deduction by `rule` from `premises`: `cells` are in (`positive`) or out
/// of `galaxy`, or, for an edge rule, edge `edge` has no wall (`positive`) or
/// a wall.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reason {
	pub rule: Rule,
	pub galaxy: Option<Galaxy>,
	pub positive: bool,
	pub cells: Vec<Cell>,
	pub edge: Option<usize>,
	pub premises: Vec<Fact>,
	/// The weight of the deduction with what its premises cost.
	pub cost: u32,
	/// For a cut-off: what was imagined and what it cut off.
	pub cutoff: Option<Box<Cutoff>>,
}

/// What a cut-off deduction imagines (see [`Rule::Cutoff`]): the cells in
/// the galaxy, and the cell they would cut off.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cutoff {
	/// The cell, its mirror, and the cells every path from the center to them
	/// goes through (only if needed).
	pub taken: Vec<Cell>,
	/// The cell cut off.
	pub cell: Cell,
	/// The galaxy the cut-off cell is known to be in, cut off its center;
	/// `None` if no galaxy could reach the cell.
	pub galaxy: Option<Galaxy>,
}

impl Reason {
	/// The facts the reason concludes (for a positive cell reason, `In`).
	pub fn conclusions(&self) -> Vec<Fact> {
		match (self.edge, self.galaxy) {
			(Some(e), _) => vec![Fact::edge(e, if self.positive { MarkKind::NoWall } else { MarkKind::Wall })],
			(None, Some(k)) => self
				.cells
				.iter()
				.map(|&c| if self.positive { Fact::In(c, k) } else { Fact::Out(c, k) })
				.collect(),
			(None, None) => Vec::new(),
		}
	}
}

/// A contradiction: `facts` and the deductions `reasons` cannot hold
/// together. `cells` and `edges` are where it shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
	pub cells: Vec<Cell>,
	pub edges: Vec<usize>,
	pub facts: Vec<Fact>,
	pub reasons: Vec<ReasonId>,
}

/// Which rules the engine applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
	/// Centers, symmetry, mirrors of fixed cells, walls and the player's marks.
	Local,
	/// Also reachability and articulation points.
	Connectivity,
	/// Also cut-offs (see [`Rule::Cutoff`]).
	Advanced,
}

/// A point to return to with [`Engine::undo`].
#[derive(Clone, Copy, Debug)]
pub struct Checkpoint {
	trail: usize,
	reasons: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Item {
	/// A galaxy removed from a cell.
	Out(Cell, Galaxy),
	/// An edge got known.
	Edge(usize, MarkKind),
}

impl PartialOrd for MarkKind {
	fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
		Some(self.cmp(other))
	}
}

impl Ord for MarkKind {
	fn cmp(&self, other: &Self) -> std::cmp::Ordering {
		(*self as u8).cmp(&(*other as u8))
	}
}

/// The propagation engine.
#[derive(Clone, Debug)]
pub struct Engine<'p> {
	p: &'p Puzzle,
	galaxies: usize,
	words: usize,
	/// Candidate bitsets, `words` per cell.
	dom: Vec<u64>,
	/// Geometric candidates (mirror on the grid), `words` per cell.
	raw: Vec<u64>,
	count: Vec<u32>,
	/// `why[cell * galaxies + k]`: reason of removing k from cell.
	why: Vec<ReasonId>,
	edge: Vec<Option<MarkKind>>,
	edge_why: Vec<ReasonId>,
	reasons: Vec<Reason>,
	trail: Vec<Item>,
	/// Whether deductions apply cheapest first (else as they come).
	costs: bool,
	/// Without costs: the trail items whose consequences are still to draw.
	qhead: usize,
	/// With costs: deductions waiting to be applied, cheapest first: (cost,
	/// order of arrival, change, reason).
	pending: BinaryHeap<Reverse<(u32, u64, Item, ReasonId)>>,
	arrivals: u64,
	dirty: Vec<bool>,
	dirty_queue: VecDeque<Galaxy>,
	level: Level,
	contradiction: Option<Conflict>,
	marks: Vec<Mark>,
	/// Neighbors of each cell with the edge between them.
	adjacent: Vec<Vec<(Cell, usize)>>,
	/// The four edges around each interior vertex: up, down, left, right.
	vertex_edges: Vec<[usize; 4]>,
	/// Interior vertices at the ends of each edge.
	edge_vertices: Vec<Vec<usize>>,
	center_cells: Vec<Vec<Cell>>,
	/// The galaxy to look for cut-offs from first (where the last look
	/// stopped).
	cutoff_from: Galaxy,
	/// Cells that are geometric candidates of each galaxy.
	cands: Vec<Vec<Cell>>,
	scratch: Scratch,
}

#[derive(Clone, Debug, Default)]
struct Scratch {
	stamp: u32,
	seen: Vec<u32>,
	disc: Vec<u32>,
	low: Vec<u32>,
	fin: Vec<u32>,
	parent: Vec<u32>,
	witness: Vec<u32>,
	order: Vec<Cell>,
	stack: Vec<(Cell, usize)>,
	cells: Vec<Cell>,
	list: Vec<Cell>,
	/// For cut-offs: cells imagined in the galaxy, cells reached by a flood,
	/// cells left out by symmetry, and how many galaxies a cell loses (with
	/// the stamp of the count).
	taken: Vec<u32>,
	reach: Vec<u32>,
	excluded: Vec<u32>,
	losses: Vec<(u32, u32)>,
}

impl Scratch {
	fn next_stamp(&mut self) -> u32 {
		self.stamp = self.stamp.wrapping_add(1);
		if self.stamp == 0 {
			self.seen.fill(0);
			self.taken.fill(0);
			self.reach.fill(0);
			self.excluded.fill(0);
			self.losses.fill((0, 0));
			self.stamp = 1;
		}
		self.stamp
	}
}

impl<'p> Engine<'p> {
	/// Creates the engine with the given marks and propagates.
	pub fn new(p: &'p Puzzle, marks: &[Mark], level: Level) -> Self {
		Self::build(p, marks, level, false)
	}

	/// [`Engine::new`] for explaining: each fact keeps its cheapest
	/// derivation.
	pub fn explaining(p: &'p Puzzle, marks: &[Mark], level: Level) -> Self {
		Self::build(p, marks, level, true)
	}

	fn build(p: &'p Puzzle, marks: &[Mark], level: Level, costs: bool) -> Self {
		let (n, galaxies) = (p.num_cells(), p.num_galaxies());
		let (w, h) = (p.width, p.height);
		let words = galaxies.div_ceil(64).max(1);
		let mut raw = vec![0u64; n * words];
		let mut count = vec![0u32; n];
		let mut cands = vec![Vec::new(); galaxies];
		for cell in 0..n {
			for (k, cands_k) in cands.iter_mut().enumerate() {
				if p.mirror(k, cell).is_some() {
					raw[cell * words + k / 64] |= 1 << (k % 64);
					count[cell] += 1;
					cands_k.push(cell);
				}
			}
		}
		let mut adjacent = vec![Vec::new(); n];
		for e in 0..p.num_edges() {
			let (a, b) = p.edge_cells(e);
			adjacent[a].push((b, e));
			adjacent[b].push((a, e));
		}
		let mut vertex_edges = Vec::new();
		let mut edge_vertices = vec![Vec::new(); p.num_edges()];
		for r in 1..h {
			for c in 1..w {
				let cell = |r: usize, c: usize| p.cell(r, c);
				let between = |x, y| p.edge_between(x, y).unwrap();
				let edges = [
					between(cell(r - 1, c - 1), cell(r - 1, c)),
					between(cell(r, c - 1), cell(r, c)),
					between(cell(r - 1, c - 1), cell(r, c - 1)),
					between(cell(r - 1, c), cell(r, c)),
				];
				for e in edges {
					edge_vertices[e].push(vertex_edges.len());
				}
				vertex_edges.push(edges);
			}
		}
		let mut engine = Engine {
			p,
			galaxies,
			words,
			dom: raw.clone(),
			raw,
			count,
			why: vec![NONE; n * galaxies],
			edge: vec![None; p.num_edges()],
			edge_why: vec![NONE; p.num_edges()],
			reasons: Vec::new(),
			trail: Vec::new(),
			costs,
			qhead: 0,
			pending: BinaryHeap::new(),
			arrivals: 0,
			dirty: vec![false; galaxies],
			dirty_queue: VecDeque::new(),
			level,
			contradiction: None,
			marks: marks.to_vec(),
			adjacent,
			vertex_edges,
			edge_vertices,
			center_cells: (0..galaxies).map(|k| p.center_cells(k)).collect(),
			cutoff_from: 0,
			cands,
			scratch: Scratch {
				seen: vec![0; n],
				disc: vec![0; n],
				low: vec![0; n],
				fin: vec![0; n],
				parent: vec![0; n],
				witness: vec![0; n],
				taken: vec![0; n],
				reach: vec![0; n],
				excluded: vec![0; n],
				losses: vec![(0, 0); n],
				..Scratch::default()
			},
		};
		let _ = engine.init();
		engine.propagate();
		engine
	}

	fn init(&mut self) -> Result<(), ()> {
		let (n, p) = (self.p.num_cells(), self.p);
		// A cell that no galaxy can reach geometrically.
		if let Some(c) = (0..n).find(|&c| self.count[c] == 0) {
			self.contradiction = Some(Conflict { cells: vec![c], edges: Vec::new(), facts: Vec::new(), reasons: Vec::new() });
			return Err(());
		}
		for k in 0..self.galaxies {
			let cells = self.center_cells[k].clone();
			let id = self.add_reason(Rule::Center, k, true, cells.clone(), Vec::new());
			for c in cells {
				self.force_in(c, k, id)?;
			}
		}
		self.closed_regions()?;
		for i in 0..self.marks.len() {
			match self.marks[i] {
				Mark::Edge { edge, kind } if edge < p.num_edges() => {
					let id = self.add_edge_reason(Rule::Mark, edge, kind, vec![Fact::Mark(i)]);
					self.set_edge(edge, kind, id)?;
				}
				Mark::Paint { cell, galaxy } if cell < n && galaxy < self.galaxies => {
					let id = self.add_reason(Rule::Mark, galaxy, true, vec![cell], vec![Fact::Mark(i)]);
					self.force_in(cell, galaxy, id)?;
				}
				_ => {}
			}
		}
		// Cells with a single geometric candidate are fixed without any removal.
		for c in 0..n {
			if let Some(k) = self.fixed(c) {
				self.on_fixed(c, k)?;
			}
		}
		// Edges between cells that share no galaxy at all.
		for c in 0..n {
			self.check_edges(c)?;
		}
		// Galaxies whose geometric candidates are already disconnected.
		for k in 0..self.galaxies {
			self.mark_dirty(k);
		}
		Ok(())
	}

	/// Regions closed by wall marks with a single center belong to its galaxy:
	/// a galaxy is connected, so it cannot cross a wall of the region.
	fn closed_regions(&mut self) -> Result<(), ()> {
		let p = self.p;
		let n = p.num_cells();
		let mut parent: Vec<usize> = (0..n).collect();
		fn find(parent: &mut [usize], x: usize) -> usize {
			let mut r = x;
			while parent[r] != r {
				r = parent[r];
			}
			let mut x = x;
			while parent[x] != r {
				let next = parent[x];
				parent[x] = r;
				x = next;
			}
			r
		}
		let wall = player_walls(p, &self.marks);
		if wall.iter().all(Option::is_none) {
			return Ok(());
		}
		for (e, w) in wall.iter().enumerate() {
			if w.is_none() {
				let (a, b) = p.edge_cells(e);
				let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
				parent[ra] = rb;
			}
		}
		let roots: Vec<usize> = (0..n).map(|c| find(&mut parent, c)).collect();
		// For each region: its single center, if it has exactly one.
		let mut center = vec![NONE as usize; n];
		let mut count = vec![0u32; n];
		for k in 0..self.galaxies {
			let cells = &self.center_cells[k];
			let r = roots[cells[0]];
			if cells.iter().all(|&c| roots[c] == r) {
				count[r] += 1;
				center[r] = k;
			}
		}
		for r in 0..n {
			if roots[r] != r || count[r] != 1 {
				continue;
			}
			let k = center[r];
			let cells: Vec<Cell> = (0..n).filter(|&c| roots[c] == r).collect();
			if cells.len() == n || cells.iter().all(|&c| self.count[c] == 1) {
				continue;
			}
			let mut premises: Vec<Fact> = Vec::new();
			for (e, w) in wall.iter().enumerate() {
				if let Some(marks) = w {
					let (a, b) = p.edge_cells(e);
					if (roots[a] == r) != (roots[b] == r) {
						premises.extend(marks.iter().map(|&i| Fact::Mark(i)));
					}
				}
			}
			premises.sort_unstable_by_key(|f| match f {
				Fact::Mark(i) => *i,
				_ => 0,
			});
			premises.dedup();
			let id = self.add_reason(Rule::Region, k, true, cells.clone(), premises);
			for c in cells {
				self.force_in(c, k, id)?;
			}
		}
		Ok(())
	}

	pub fn puzzle(&self) -> &'p Puzzle {
		self.p
	}

	pub fn marks(&self) -> &[Mark] {
		&self.marks
	}

	/// The cells touched by galaxy `k`'s center.
	pub fn center_cells(&self, k: Galaxy) -> &[Cell] {
		&self.center_cells[k]
	}

	pub fn level(&self) -> Level {
		self.level
	}

	/// Raises the level (and propagates with the new rules).
	pub fn set_level(&mut self, level: Level) -> bool {
		if level > self.level {
			self.level = level;
			for k in 0..self.galaxies {
				self.mark_dirty(k);
			}
		}
		self.propagate()
	}

	/// The contradiction propagation hit, if any.
	pub fn contradiction(&self) -> Option<&Conflict> {
		self.contradiction.as_ref()
	}

	pub fn reason(&self, id: ReasonId) -> &Reason {
		&self.reasons[id as usize]
	}

	pub fn num_reasons(&self) -> usize {
		self.reasons.len()
	}

	pub fn allowed(&self, cell: Cell, k: Galaxy) -> bool {
		self.dom[cell * self.words + k / 64] >> (k % 64) & 1 == 1
	}

	/// Whether `k` is a geometric candidate of `cell`.
	pub fn raw(&self, cell: Cell, k: Galaxy) -> bool {
		self.raw[cell * self.words + k / 64] >> (k % 64) & 1 == 1
	}

	pub fn count(&self, cell: Cell) -> usize {
		self.count[cell] as usize
	}

	/// The candidates of `cell`.
	pub fn candidates(&self, cell: Cell) -> impl Iterator<Item = Galaxy> + '_ {
		bits(&self.dom[cell * self.words..(cell + 1) * self.words])
	}

	/// Geometric candidates of `cell`.
	pub fn raw_candidates(&self, cell: Cell) -> impl Iterator<Item = Galaxy> + '_ {
		bits(&self.raw[cell * self.words..(cell + 1) * self.words])
	}

	/// The galaxy of `cell`, if it has a single candidate.
	pub fn fixed(&self, cell: Cell) -> Option<Galaxy> {
		(self.count[cell] == 1).then(|| self.candidates(cell).next().unwrap())
	}

	/// Whether every cell has a single candidate.
	pub fn solved(&self) -> bool {
		self.contradiction.is_none() && self.count.iter().all(|&c| c == 1)
	}

	/// The reason `k` was removed from `cell`, if it was.
	pub fn why_out(&self, cell: Cell, k: Galaxy) -> Option<ReasonId> {
		let id = self.why[cell * self.galaxies + k];
		(id != NONE).then_some(id)
	}

	/// What is known about an edge.
	pub fn edge_state(&self, e: usize) -> Option<MarkKind> {
		self.edge[e]
	}

	fn disjoint(&self, a: Cell, b: Cell) -> bool {
		let (da, db) = (&self.dom[a * self.words..(a + 1) * self.words], &self.dom[b * self.words..(b + 1) * self.words]);
		da.iter().zip(db).all(|(x, y)| x & y == 0)
	}

	pub fn checkpoint(&self) -> Checkpoint {
		Checkpoint { trail: self.trail.len(), reasons: self.reasons.len() }
	}

	/// Returns to a checkpoint taken at a fixpoint (after a successful
	/// propagation).
	pub fn undo(&mut self, cp: Checkpoint) {
		while self.trail.len() > cp.trail {
			match self.trail.pop().unwrap() {
				Item::Out(cell, k) => {
					self.dom[cell * self.words + k / 64] |= 1 << (k % 64);
					self.count[cell] += 1;
					self.why[cell * self.galaxies + k] = NONE;
				}
				Item::Edge(e, _) => {
					self.edge[e] = None;
					self.edge_why[e] = NONE;
				}
			}
		}
		self.reasons.truncate(cp.reasons);
		self.qhead = self.trail.len();
		self.pending.clear();
		self.contradiction = None;
		for k in self.dirty_queue.drain(..) {
			self.dirty[k] = false;
		}
	}

	/// Assumes a fact and propagates. Returns false on a contradiction.
	pub fn assume(&mut self, fact: Fact) -> bool {
		if self.contradiction.is_some() {
			return false;
		}
		let ok = match fact {
			Fact::In(cell, k) => {
				let id = self.add_reason(Rule::Assumption, k, true, vec![cell], Vec::new());
				self.force_in(cell, k, id).is_ok()
			}
			Fact::Out(cell, k) => {
				let id = self.add_reason(Rule::Assumption, k, false, vec![cell], Vec::new());
				self.remove(cell, k, id).is_ok()
			}
			Fact::Wall(e) | Fact::NoWall(e) => {
				let kind = if matches!(fact, Fact::Wall(_)) { MarkKind::Wall } else { MarkKind::NoWall };
				let id = self.add_edge_reason(Rule::Assumption, e, kind, Vec::new());
				self.set_edge(e, kind, id).is_ok()
			}
			Fact::Mark(_) => true,
		};
		ok && self.propagate()
	}

	/// [`Engine::assume`] with the rules up to `level` only (not above the
	/// engine's level). The engine is then not at a fixpoint of its own
	/// level: undo the assumption after.
	pub fn assume_at(&mut self, fact: Fact, level: Level) -> bool {
		let own = self.level;
		self.level = own.min(level);
		let ok = self.assume(fact);
		self.level = own;
		ok
	}

	/// Records that assuming `assumption` failed, so its opposite holds, with
	/// the facts the contradiction followed from as premises; `refutation` is
	/// what following the contradiction costs, on top of the deduction.
	pub fn add_trial(&mut self, assumption: Fact, premises: Vec<Fact>, refutation: u32) -> bool {
		let costs = self.costs;
		let with_cost = |e: &mut Self, id: ReasonId| {
			if costs {
				let r = &mut e.reasons[id as usize];
				r.cost = r.cost.saturating_add(refutation);
			}
			id
		};
		let ok = match assumption {
			Fact::In(cell, k) => {
				let id = self.add_reason(Rule::Trial, k, false, vec![cell], premises);
				let id = with_cost(self, id);
				self.remove(cell, k, id).is_ok()
			}
			Fact::Out(cell, k) => {
				let id = self.add_reason(Rule::Trial, k, true, vec![cell], premises);
				let id = with_cost(self, id);
				self.force_in(cell, k, id).is_ok()
			}
			Fact::Wall(e) => {
				let id = self.add_edge_reason(Rule::Trial, e, MarkKind::NoWall, premises);
				let id = with_cost(self, id);
				self.set_edge(e, MarkKind::NoWall, id).is_ok()
			}
			Fact::NoWall(e) => {
				let id = self.add_edge_reason(Rule::Trial, e, MarkKind::Wall, premises);
				let id = with_cost(self, id);
				self.set_edge(e, MarkKind::Wall, id).is_ok()
			}
			Fact::Mark(_) => true,
		};
		ok && self.propagate()
	}

	/// Applies the rules until nothing changes, cheapest deduction first.
	/// Returns false on a contradiction.
	pub fn propagate(&mut self) -> bool {
		let ok = self.run();
		if !ok {
			self.pending.clear();
		}
		ok
	}

	fn run(&mut self) -> bool {
		loop {
			// Without costs, changes are applied at once and their
			// consequences drawn in turn; with costs, the cheapest pending
			// change is applied and its consequences drawn.
			loop {
				if self.contradiction.is_some() {
					return false;
				}
				let item = if self.costs {
					let Some(Reverse((_, _, item, id))) = self.pending.pop() else { break };
					let new = match item {
						Item::Out(cell, k) => self.apply_out(cell, k, id),
						Item::Edge(e, kind) => self.apply_edge(e, kind, id),
					};
					match new {
						Ok(true) => item,
						Ok(false) => continue,
						Err(()) => return false,
					}
				} else {
					if self.qhead == self.trail.len() {
						break;
					}
					self.qhead += 1;
					self.trail[self.qhead - 1]
				};
				let result = match item {
					Item::Out(cell, k) => self.on_removed(cell, k),
					Item::Edge(e, _) => self.on_edge(e),
				};
				if result.is_err() {
					return false;
				}
			}
			if self.contradiction.is_some() {
				return false;
			}
			if self.level < Level::Connectivity {
				return true;
			}
			let Some(k) = self.dirty_queue.pop_front() else {
				if self.level < Level::Advanced {
					return true;
				}
				match self.cutoffs() {
					Ok(true) => continue,
					Ok(false) => return true,
					Err(()) => return false,
				}
			};
			self.dirty[k] = false;
			if self.connectivity(k).is_err() {
				return false;
			}
		}
	}

	/// What a deduction by `rule` from `premises` costs (nothing without
	/// costs).
	fn deduction_cost(&self, rule: Rule, premises: &[Fact]) -> u32 {
		if !self.costs {
			return 0;
		}
		let in_sight = premises.iter().all(|&f| self.in_sight(f));
		premises.iter().fold(step_weight(rule, in_sight), |sum, &f| sum.saturating_add(self.fact_cost(f)))
	}

	fn add_reason(&mut self, rule: Rule, galaxy: Galaxy, positive: bool, cells: Vec<Cell>, premises: Vec<Fact>) -> ReasonId {
		let cost = self.deduction_cost(rule, &premises);
		self.reasons.push(Reason { rule, galaxy: Some(galaxy), positive, cells, edge: None, premises, cost, cutoff: None });
		(self.reasons.len() - 1) as ReasonId
	}

	fn add_edge_reason(&mut self, rule: Rule, e: usize, kind: MarkKind, premises: Vec<Fact>) -> ReasonId {
		let (a, b) = self.p.edge_cells(e);
		let cost = self.deduction_cost(rule, &premises);
		self.reasons.push(Reason {
			rule,
			galaxy: None,
			positive: kind == MarkKind::NoWall,
			cells: vec![a, b],
			edge: Some(e),
			premises,
			cost,
			cutoff: None,
		});
		(self.reasons.len() - 1) as ReasonId
	}

	/// What a known fact costs: its cheapest derivation.
	pub fn fact_cost(&self, f: Fact) -> u32 {
		match f {
			Fact::Out(cell, k) => self.why_out(cell, k).map_or(0, |id| self.reasons[id as usize].cost),
			Fact::In(cell, k) => {
				// The cheapest deduction putting the cell in k, or each other
				// galaxy ruled out (a deduction ruling out several counts once).
				let (mut any, mut last, mut sum, mut direct) = (false, NONE, ONLY_WEIGHT, u32::MAX);
				for j in self.raw_candidates(cell).filter(|&j| j != k) {
					let Some(id) = self.why_out(cell, j) else { continue };
					any = true;
					let r = &self.reasons[id as usize];
					if r.positive && r.galaxy == Some(k) {
						direct = direct.min(r.cost);
					}
					if id != last {
						sum = sum.saturating_add(r.cost);
						last = id;
					}
				}
				if !any { 0 } else { direct.min(sum) }
			}
			Fact::Wall(e) | Fact::NoWall(e) => {
				if self.edge_why[e] == NONE {
					0
				} else {
					self.reasons[self.edge_why[e] as usize].cost
				}
			}
			Fact::Mark(_) => 0,
		}
	}

	/// Whether the player sees a fact on the board: a center's cells, the
	/// player's marks, a closed area.
	pub fn in_sight(&self, f: Fact) -> bool {
		let seen = |id: Option<ReasonId>| id.is_some_and(|id| matches!(self.reasons[id as usize].rule, Rule::Center | Rule::Mark | Rule::Region));
		match f {
			Fact::Mark(_) => true,
			Fact::Out(cell, k) => seen(self.why_out(cell, k)),
			Fact::In(cell, k) => {
				let mut any = false;
				for j in self.raw_candidates(cell).filter(|&j| j != k) {
					if !seen(self.why_out(cell, j)) {
						return false;
					}
					any = true;
				}
				any
			}
			Fact::Wall(e) | Fact::NoWall(e) => seen((self.edge_why[e] != NONE).then_some(self.edge_why[e])),
		}
	}

	/// Queues a deduction to apply in order of cost.
	fn queue(&mut self, item: Item, id: ReasonId) {
		self.arrivals += 1;
		self.pending.push(Reverse((self.reasons[id as usize].cost, self.arrivals, item, id)));
	}

	fn mark_dirty(&mut self, k: Galaxy) {
		if !self.dirty[k] {
			self.dirty[k] = true;
			self.dirty_queue.push_back(k);
		}
	}

	/// Deduces that `cell` is not in `k` (with costs, applied in order of
	/// cost).
	fn remove(&mut self, cell: Cell, k: Galaxy, id: ReasonId) -> Result<(), ()> {
		if !self.costs {
			return self.apply_out(cell, k, id).map(|_| ());
		}
		if self.allowed(cell, k) {
			self.queue(Item::Out(cell, k), id);
		}
		Ok(())
	}

	/// Removes `k` from the candidates of `cell`. Returns whether it was a
	/// candidate.
	fn apply_out(&mut self, cell: Cell, k: Galaxy, id: ReasonId) -> Result<bool, ()> {
		if !self.allowed(cell, k) {
			return Ok(false);
		}
		self.dom[cell * self.words + k / 64] &= !(1 << (k % 64));
		self.count[cell] -= 1;
		self.why[cell * self.galaxies + k] = id;
		self.trail.push(Item::Out(cell, k));
		if self.count[cell] == 0 {
			// It could only be in k, and now it cannot.
			self.contradiction = Some(Conflict {
				cells: vec![cell],
				edges: Vec::new(),
				facts: vec![Fact::In(cell, k), Fact::Out(cell, k)],
				reasons: Vec::new(),
			});
			return Err(());
		}
		Ok(true)
	}

	/// Removes every candidate of `cell` but `k`.
	fn force_in(&mut self, cell: Cell, k: Galaxy, id: ReasonId) -> Result<(), ()> {
		if !self.allowed(cell, k) {
			// The reason says the cell is in k, but it cannot be.
			let facts = if self.raw(cell, k) { vec![Fact::Out(cell, k)] } else { Vec::new() };
			self.contradiction = Some(Conflict { cells: vec![cell], edges: Vec::new(), facts, reasons: vec![id] });
			return Err(());
		}
		let others: Vec<Galaxy> = self.candidates(cell).filter(|&j| j != k).collect();
		for j in others {
			self.remove(cell, j, id)?;
		}
		Ok(())
	}

	/// Deduces the state of edge `e` (with costs, applied in order of cost).
	fn set_edge(&mut self, e: usize, kind: MarkKind, id: ReasonId) -> Result<(), ()> {
		match self.edge[e] {
			None if self.costs => {
				self.queue(Item::Edge(e, kind), id);
				Ok(())
			}
			_ => self.apply_edge(e, kind, id).map(|_| ()),
		}
	}

	/// Sets the state of edge `e`. Returns whether it was unknown.
	fn apply_edge(&mut self, e: usize, kind: MarkKind, id: ReasonId) -> Result<bool, ()> {
		match self.edge[e] {
			Some(k) if k == kind => Ok(false),
			Some(k) => {
				self.contradiction = Some(Conflict {
					cells: Vec::new(),
					edges: vec![e],
					facts: vec![Fact::edge(e, k)],
					reasons: vec![id],
				});
				Err(())
			}
			None => {
				self.edge[e] = Some(kind);
				self.edge_why[e] = id;
				self.trail.push(Item::Edge(e, kind));
				Ok(true)
			}
		}
	}

	/// Facts showing that two adjacent cells cannot share a galaxy.
	fn separate_premises(&self, a: Cell, b: Cell) -> Vec<Fact> {
		for (x, y) in [(a, b), (b, a)] {
			if let Some(k) = self.fixed(x) {
				return vec![Fact::In(x, k), Fact::Out(y, k)];
			}
		}
		self.raw_candidates(a)
			.filter(|&k| self.raw(b, k))
			.map(|k| match (self.why_out(a, k), self.why_out(b, k)) {
				(Some(x), Some(y)) if self.reasons[y as usize].cost < self.reasons[x as usize].cost => Fact::Out(b, k),
				(Some(_), _) => Fact::Out(a, k),
				_ => Fact::Out(b, k),
			})
			.collect()
	}

	/// Walls between `cell` and neighbors it can no longer share a galaxy with.
	fn check_edges(&mut self, cell: Cell) -> Result<(), ()> {
		for i in 0..self.adjacent[cell].len() {
			let (q, e) = self.adjacent[cell][i];
			if self.edge[e].is_none() && self.disjoint(cell, q) {
				let premises = self.separate_premises(cell, q);
				let id = self.add_edge_reason(Rule::Separate, e, MarkKind::Wall, premises);
				self.set_edge(e, MarkKind::Wall, id)?;
			}
		}
		Ok(())
	}

	fn on_removed(&mut self, cell: Cell, k: Galaxy) -> Result<(), ()> {
		if let Some(m) = self.p.mirror(k, cell)
			&& self.allowed(m, k)
		{
			let id = self.add_reason(Rule::Symmetry, k, false, vec![m], vec![Fact::Out(cell, k)]);
			self.remove(m, k, id)?;
		}
		for i in 0..self.adjacent[cell].len() {
			let (q, e) = self.adjacent[cell][i];
			if self.edge[e] == Some(MarkKind::NoWall) && self.allowed(q, k) {
				let id = self.add_reason(Rule::NoWall, k, false, vec![q], vec![Fact::NoWall(e), Fact::Out(cell, k)]);
				self.remove(q, k, id)?;
			}
		}
		self.check_edges(cell)?;
		self.mark_dirty(k);
		if let Some(j) = self.fixed(cell) {
			self.on_fixed(cell, j)?;
		}
		Ok(())
	}

	fn on_fixed(&mut self, cell: Cell, k: Galaxy) -> Result<(), ()> {
		if let Some(m) = self.p.mirror(k, cell)
			&& self.count[m] > 1
		{
			let id = self.add_reason(Rule::MirrorIn, k, true, vec![m], vec![Fact::In(cell, k)]);
			self.force_in(m, k, id)?;
		}
		for i in 0..self.adjacent[cell].len() {
			let (q, e) = self.adjacent[cell][i];
			match self.edge[e] {
				Some(MarkKind::Wall) if self.allowed(q, k) => {
					let id = self.add_reason(Rule::Wall, k, false, vec![q], vec![Fact::Wall(e), Fact::In(cell, k)]);
					self.remove(q, k, id)?;
				}
				None if self.fixed(q) == Some(k) => {
					let id = self.add_edge_reason(Rule::Join, e, MarkKind::NoWall, vec![Fact::In(cell, k), Fact::In(q, k)]);
					self.set_edge(e, MarkKind::NoWall, id)?;
				}
				_ => {}
			}
		}
		self.mark_dirty(k);
		Ok(())
	}

	fn on_edge(&mut self, e: usize) -> Result<(), ()> {
		let (a, b) = self.p.edge_cells(e);
		match self.edge[e] {
			Some(MarkKind::Wall) => {
				// No galaxy crosses the wall: paths change.
				for k in 0..self.galaxies {
					if self.allowed(a, k) && self.allowed(b, k) {
						self.mark_dirty(k);
					}
				}
				for (x, y) in [(a, b), (b, a)] {
					if let Some(k) = self.fixed(x)
						&& self.allowed(y, k)
					{
						let id = self.add_reason(Rule::Wall, k, false, vec![y], vec![Fact::Wall(e), Fact::In(x, k)]);
						self.remove(y, k, id)?;
					}
				}
			}
			Some(MarkKind::NoWall) => {
				for (x, y) in [(a, b), (b, a)] {
					let only_x: Vec<Galaxy> = self.candidates(x).filter(|&k| !self.allowed(y, k)).collect();
					for k in only_x {
						let mut premises = vec![Fact::NoWall(e)];
						if self.raw(y, k) {
							premises.push(Fact::Out(y, k));
						}
						let id = self.add_reason(Rule::NoWall, k, false, vec![x], premises);
						self.remove(x, k, id)?;
					}
				}
			}
			None => {}
		}
		for i in 0..self.edge_vertices[e].len() {
			let v = self.edge_vertices[e][i];
			self.vertex(v)?;
		}
		Ok(())
	}

	/// Exactly one wall around a vertex is impossible.
	fn vertex(&mut self, v: usize) -> Result<(), ()> {
		let edges = self.vertex_edges[v];
		let walls = edges.iter().filter(|&&e| self.edge[e] == Some(MarkKind::Wall)).count();
		let crosses = edges.iter().filter(|&&e| self.edge[e] == Some(MarkKind::NoWall)).count();
		let known: Vec<Fact> = edges.iter().filter_map(|&e| self.edge[e].map(|k| Fact::edge(e, k))).collect();
		match (walls, crosses) {
			(1, 3) => {
				self.contradiction = Some(Conflict { cells: Vec::new(), edges: edges.to_vec(), facts: known, reasons: Vec::new() });
				Err(())
			}
			(1, 2) | (0, 3) => {
				let e = *edges.iter().find(|&&e| self.edge[e].is_none()).unwrap();
				let kind = if walls == 1 { MarkKind::Wall } else { MarkKind::NoWall };
				let id = self.add_edge_reason(Rule::Vertex, e, kind, known);
				self.set_edge(e, kind, id)
			}
			_ => Ok(()),
		}
	}

	/// What keeps galaxy `k` in a region (`cells`, `inside`) but for cell
	/// `except`: the cells around it that are not in k, and the walls to cells
	/// that may be.
	fn boundary_premises(&self, k: Galaxy, cells: &[Cell], inside: impl Fn(Cell) -> bool, except: Cell) -> Vec<Fact> {
		let mut out: Vec<Fact> = Vec::new();
		for &c in cells {
			for &(q, e) in &self.adjacent[c] {
				if q == except || inside(q) || !self.raw(q, k) {
					continue;
				}
				if !self.allowed(q, k) {
					out.push(Fact::Out(q, k));
				} else if self.edge[e] == Some(MarkKind::Wall) {
					out.push(Fact::Wall(e));
				}
			}
		}
		sort_facts(&mut out);
		out
	}

	/// Whether galaxy `k` can go from a cell over edge `e` to cell `q`.
	fn passes(&self, q: Cell, e: usize, k: Galaxy) -> bool {
		self.allowed(q, k) && self.edge[e] != Some(MarkKind::Wall)
	}

	/// Reachability and articulation points of galaxy `k`.
	fn connectivity(&mut self, k: Galaxy) -> Result<(), ()> {
		let stamp = self.scratch.next_stamp();
		// Flood from the center through cells that may be in k.
		let mut stack = std::mem::take(&mut self.scratch.cells);
		stack.clear();
		for &c in &self.center_cells[k] {
			self.scratch.seen[c] = stamp;
			stack.push(c);
		}
		while let Some(c) = stack.pop() {
			for &(q, e) in &self.adjacent[c] {
				if self.scratch.seen[q] != stamp && self.passes(q, e, k) {
					self.scratch.seen[q] = stamp;
					stack.push(q);
				}
			}
		}
		// Components that cannot be reached.
		let mut unreachable = Vec::new();
		for i in 0..self.cands[k].len() {
			let start = self.cands[k][i];
			if self.scratch.seen[start] == stamp || !self.allowed(start, k) {
				continue;
			}
			let mut component = vec![start];
			self.scratch.seen[start] = stamp;
			let mut j = 0;
			while j < component.len() {
				let c = component[j];
				j += 1;
				for &(q, e) in &self.adjacent[c] {
					if self.scratch.seen[q] != stamp && self.passes(q, e, k) {
						self.scratch.seen[q] = stamp;
						component.push(q);
					}
				}
			}
			unreachable.push(component);
		}
		self.scratch.cells = stack;
		for component in unreachable {
			let mut sorted = component.clone();
			sorted.sort_unstable();
			let premises = self.boundary_premises(k, &component, |q| sorted.binary_search(&q).is_ok(), NONE as Cell);
			let id = self.add_reason(Rule::Unreachable, k, false, component.clone(), premises);
			for c in component {
				self.remove(c, k, id)?;
			}
		}
		self.articulation(k)
	}

	/// Cells every path from the center to a fixed cell of `k` goes through.
	fn articulation(&mut self, k: Galaxy) -> Result<(), ()> {
		let root = self.center_cells[k][0];
		let stamp = self.scratch.next_stamp();
		let s = &mut self.scratch;
		s.order.clear();
		s.stack.clear();
		let mut time = 0u32;
		s.seen[root] = stamp;
		s.disc[root] = time;
		s.low[root] = time;
		s.parent[root] = NONE;
		s.witness[root] = root as u32;
		s.order.push(root);
		time += 1;
		s.stack.push((root, 0));
		// (articulation cell, child whose subtree holds a fixed cell)
		let mut forced: Vec<(Cell, Cell)> = Vec::new();
		while let Some(&(v, i)) = s.stack.last() {
			if i < self.adjacent[v].len() {
				s.stack.last_mut().unwrap().1 += 1;
				let (u, e) = self.adjacent[v][i];
				let allowed = self.dom[u * self.words + k / 64] >> (k % 64) & 1 == 1;
				if !allowed || self.edge[e] == Some(MarkKind::Wall) {
					continue;
				}
				if s.seen[u] != stamp {
					s.seen[u] = stamp;
					s.parent[u] = v as u32;
					s.disc[u] = time;
					s.low[u] = time;
					s.witness[u] = if self.count[u] == 1 { u as u32 } else { NONE };
					s.order.push(u);
					time += 1;
					s.stack.push((u, 0));
				} else if u as u32 != s.parent[v] {
					s.low[v] = s.low[v].min(s.disc[u]);
				}
			} else {
				s.stack.pop();
				s.fin[v] = time;
				if let Some(&(pv, _)) = s.stack.last() {
					s.low[pv] = s.low[pv].min(s.low[v]);
					if s.low[v] >= s.disc[pv] && pv != root && s.witness[v] != NONE && self.count[pv] > 1 {
						forced.push((pv, v));
					}
					if s.witness[pv] == NONE {
						s.witness[pv] = s.witness[v];
					}
				}
			}
		}
		// The cells every path from the center to the same known cell goes
		// through make one corridor: one deduction for all of them, from the
		// known cell and the cells ruled out around them.
		let mut corridors: Vec<(Cell, Vec<Cell>, Vec<Fact>)> = Vec::new();
		for (q, child) in forced {
			if self.count[q] == 1 {
				continue;
			}
			let s = &self.scratch;
			let subtree: Vec<Cell> = s.order[s.disc[child] as usize..s.fin[child] as usize].to_vec();
			let witness = s.witness[child] as Cell;
			let (lo, hi) = (s.disc[child], s.fin[child]);
			let disc = &s.disc;
			let seen = &s.seen;
			let inside = |c: Cell| seen[c] == stamp && disc[c] >= lo && disc[c] < hi;
			let boundary = self.boundary_premises(k, &subtree, inside, q);
			match corridors.iter_mut().find(|(w, _, _)| *w == witness) {
				Some((_, cells, premises)) => {
					cells.push(q);
					premises.extend(boundary);
				}
				None => corridors.push((witness, vec![q], boundary)),
			}
		}
		for (witness, cells, boundary) in corridors {
			let cells: Vec<Cell> = cells.into_iter().filter(|&q| self.count[q] > 1).collect();
			if cells.is_empty() {
				continue;
			}
			let mut boundary: Vec<Fact> = boundary.into_iter().filter(|f| !matches!(*f, Fact::Out(c, _) if cells.contains(&c))).collect();
			sort_facts(&mut boundary);
			let mut premises = vec![Fact::In(witness, k)];
			premises.extend(boundary);
			let id = self.add_reason(Rule::Articulation, k, true, cells.clone(), premises);
			for q in cells {
				self.force_in(q, k, id)?;
			}
		}
		Ok(())
	}

	/// Cut-offs (see [`Rule::Cutoff`]): for every galaxy and pair of mirror
	/// cells that may be in it, whether taking them in, with the cells every
	/// path from the center to them goes through, would cut a cell off.
	/// Without costs, stops at the first galaxy with any (the simpler rules
	/// draw their consequences first). Returns whether anything was deduced.
	fn cutoffs(&mut self) -> Result<bool, ()> {
		let mut found: Vec<(Galaxy, Vec<Cell>, Vec<Fact>, Cutoff)> = Vec::new();
		let from = self.cutoff_from.min(self.galaxies);
		let sizes: Vec<u32> = (0..self.galaxies).map(|k| self.cands[k].iter().filter(|&&c| self.allowed(c, k)).count() as u32).collect();
		for k in (from..self.galaxies).chain(0..from) {
			if !self.costs && !found.is_empty() {
				self.cutoff_from = k;
				break;
			}
			let open: Vec<Cell> = self.cands[k]
				.iter()
				.copied()
				.filter(|&c| self.count[c] > 1 && self.allowed(c, k) && self.p.mirror(k, c).is_some_and(|m| c <= m))
				.collect();
			if open.is_empty() {
				continue;
			}
			let tree = self.spanning_tree(k);
			for x in open {
				let m = self.p.mirror(k, x).unwrap();
				let pair: Vec<Cell> = if m == x { vec![x] } else { vec![x, m] };
				let mut taken = pair.clone();
				let tops = [self.corridor(tree, x, &mut taken), self.corridor(tree, m, &mut taken)];
				taken.sort_unstable();
				taken.dedup();
				if self.cut_by(k, &taken, &sizes).is_none() {
					continue;
				}
				// The simplest picture: without the corridors if they are not needed.
				let (taken, tops) = if taken.len() > pair.len() && self.cut_by(k, &pair, &sizes).is_some() {
					(pair.clone(), [None, None])
				} else {
					(taken, tops)
				};
				let (cell, galaxy) = self.cut_by(k, &taken, &sizes).unwrap();
				let mut premises = Vec::new();
				for (top, child) in tops.into_iter().flatten() {
					// The corridor: what closes the region beyond its first cell.
					let s = &self.scratch;
					let subtree: Vec<Cell> = s.order[s.disc[child] as usize..s.fin[child] as usize].to_vec();
					let (lo, hi) = (s.disc[child], s.fin[child]);
					let inside = |c: Cell| s.seen[c] == tree && s.disc[c] >= lo && s.disc[c] < hi;
					premises.extend(self.boundary_premises(k, &subtree, inside, top));
				}
				premises.extend(self.cut_premises(&taken, cell, galaxy));
				sort_facts(&mut premises);
				found.push((k, pair, premises, Cutoff { taken, cell, galaxy }));
			}
		}
		let any = !found.is_empty();
		for (k, pair, premises, cutoff) in found {
			let id = self.add_reason(Rule::Cutoff, k, false, pair.clone(), premises);
			self.reasons[id as usize].cutoff = Some(Box::new(cutoff));
			for c in pair {
				self.remove(c, k, id)?;
			}
		}
		Ok(any)
	}

	/// A depth-first tree of galaxy `k` from its center through the cells it
	/// may be in, with low points, in the scratch. Returns its stamp.
	fn spanning_tree(&mut self, k: Galaxy) -> u32 {
		let root = self.center_cells[k][0];
		let stamp = self.scratch.next_stamp();
		let s = &mut self.scratch;
		s.order.clear();
		s.stack.clear();
		s.seen[root] = stamp;
		s.disc[root] = 0;
		s.low[root] = 0;
		s.parent[root] = NONE;
		s.order.push(root);
		let mut time = 1u32;
		s.stack.push((root, 0));
		while let Some(&(v, i)) = s.stack.last() {
			if i < self.adjacent[v].len() {
				s.stack.last_mut().unwrap().1 += 1;
				let (u, e) = self.adjacent[v][i];
				if self.dom[u * self.words + k / 64] >> (k % 64) & 1 == 0 || self.edge[e] == Some(MarkKind::Wall) {
					continue;
				}
				if s.seen[u] != stamp {
					s.seen[u] = stamp;
					s.parent[u] = v as u32;
					s.disc[u] = time;
					s.low[u] = time;
					s.order.push(u);
					time += 1;
					s.stack.push((u, 0));
				} else if u as u32 != s.parent[v] {
					s.low[v] = s.low[v].min(s.disc[u]);
				}
			} else {
				s.stack.pop();
				s.fin[v] = time;
				if let Some(&(pv, _)) = s.stack.last() {
					s.low[pv] = s.low[pv].min(s.low[v]);
				}
			}
		}
		stamp
	}

	/// Adds to `taken` the undecided cells every path of the galaxy whose
	/// tree (see [`Engine::spanning_tree`]) is `tree` goes through from its
	/// center to `x`. Returns the first of them from the center, with its
	/// child towards `x`.
	fn corridor(&self, tree: u32, x: Cell, taken: &mut Vec<Cell>) -> Option<(Cell, Cell)> {
		let s = &self.scratch;
		if s.seen[x] != tree {
			return None;
		}
		let mut top = None;
		let mut child = x;
		while s.parent[child] != NONE {
			let v = s.parent[child] as Cell;
			if s.low[child] >= s.disc[v] && self.count[v] > 1 {
				taken.push(v);
				top = Some((v, child));
			}
			child = v;
		}
		top
	}

	/// Whether galaxy `k` taking the cells `taken` would cut a cell off: a
	/// known cell from its center (preferred), or a cell from every galaxy it
	/// may be in. Returns the cell, with its galaxy if known. `sizes` are the
	/// numbers of cells each galaxy may be in.
	fn cut_by(&mut self, k: Galaxy, taken: &[Cell], sizes: &[u32]) -> Option<(Cell, Option<Galaxy>)> {
		let t = self.scratch.next_stamp();
		for &c in taken {
			self.scratch.taken[c] = t;
		}
		let mut lose: Vec<Galaxy> = Vec::new();
		for &c in taken {
			for j in self.candidates(c) {
				if j != k && !lose.contains(&j) {
					lose.push(j);
				}
			}
		}
		// The cells each galaxy loses besides the taken ones, counted per cell.
		let mut lost: Vec<Cell> = Vec::new();
		for j in lose {
			let start = lost.len();
			match self.reach_without(j, taken, t, sizes[j]) {
				// Just the mirrors of the taken cells.
				None => lost.extend(taken.iter().filter(|&&c| self.allowed(c, j)).map(|&c| self.p.mirror(j, c).unwrap()).filter(|&m| self.scratch.taken[m] != t)),
				Some(r) => lost.extend(self.cands[j].iter().copied().filter(|&c| self.allowed(c, j) && self.scratch.taken[c] != t && self.scratch.reach[c] != r)),
			}
			for &c in &lost[start..] {
				if self.count[c] == 1 {
					return Some((c, Some(j)));
				}
				let h = &mut self.scratch.losses[c];
				if h.0 != t {
					*h = (t, 0);
				}
				h.1 += 1;
			}
		}
		lost.into_iter().find(|&c| self.scratch.losses[c].1 == self.count[c]).map(|c| (c, None))
	}

	/// Floods galaxy `j` (which may be in `size` cells) from its center
	/// through the cells it may be in but the cells `taken` (stamp `t`) and
	/// their mirrors, leaving out cells whose mirror is not reached, until
	/// nothing is left out. Returns the stamp of the cells reached, or `None`
	/// if the flood reached every cell but those.
	fn reach_without(&mut self, j: Galaxy, taken: &[Cell], t: u32, size: u32) -> Option<u32> {
		let excluded = self.scratch.next_stamp();
		let mut removed = 0;
		for &c in taken {
			if !self.allowed(c, j) {
				continue;
			}
			removed += 1;
			let m = self.p.mirror(j, c).unwrap();
			if self.scratch.taken[m] != t && self.scratch.excluded[m] != excluded {
				self.scratch.excluded[m] = excluded;
				removed += 1;
			}
		}
		let mut stack = std::mem::take(&mut self.scratch.cells);
		let mut list = std::mem::take(&mut self.scratch.list);
		let mut first = true;
		let result = loop {
			let r = self.scratch.next_stamp();
			stack.clear();
			list.clear();
			for &c in &self.center_cells[j] {
				self.scratch.reach[c] = r;
				stack.push(c);
			}
			while let Some(c) = stack.pop() {
				list.push(c);
				for &(q, e) in &self.adjacent[c] {
					let s = &self.scratch;
					if s.reach[q] != r && s.taken[q] != t && s.excluded[q] != excluded && self.passes(q, e, j) {
						self.scratch.reach[q] = r;
						stack.push(q);
					}
				}
			}
			if first && list.len() as u32 + removed == size {
				// The rest is symmetric and reached.
				break None;
			}
			first = false;
			let mut changed = false;
			for &c in &list {
				if self.p.mirror(j, c).is_none_or(|m| self.scratch.reach[m] != r) {
					self.scratch.excluded[c] = excluded;
					changed = true;
				}
			}
			if !changed {
				break Some(r);
			}
		};
		self.scratch.cells = stack;
		self.scratch.list = list;
		result
	}

	/// What a cut-off of `cell` rests on, besides the cells imagined
	/// (`taken`): for a known cell, that it is in its galaxy and what keeps
	/// the galaxy from it; otherwise, for each galaxy the cell may be in,
	/// what keeps that galaxy from it, and for the others that it is not in
	/// them.
	fn cut_premises(&mut self, taken: &[Cell], cell: Cell, galaxy: Option<Galaxy>) -> Vec<Fact> {
		let t = self.scratch.next_stamp();
		for &c in taken {
			self.scratch.taken[c] = t;
		}
		let mut out = Vec::new();
		let galaxies: Vec<Galaxy> = match galaxy {
			Some(j) => {
				out.push(Fact::In(cell, j));
				vec![j]
			}
			None => {
				let mut may = Vec::new();
				for j in self.raw_candidates(cell).collect::<Vec<_>>() {
					if self.allowed(cell, j) {
						may.push(j);
					} else {
						out.push(Fact::Out(cell, j));
					}
				}
				may
			}
		};
		let mut stack = std::mem::take(&mut self.scratch.cells);
		for j in galaxies {
			// Where j could go without the taken cells (before symmetry), and
			// what closes it.
			let r = self.scratch.next_stamp();
			stack.clear();
			let mut region: Vec<Cell> = Vec::new();
			for &c in &self.center_cells[j] {
				self.scratch.reach[c] = r;
				stack.push(c);
			}
			while let Some(c) = stack.pop() {
				region.push(c);
				for &(q, e) in &self.adjacent[c] {
					if self.scratch.reach[q] != r && self.scratch.taken[q] != t && self.passes(q, e, j) {
						self.scratch.reach[q] = r;
						stack.push(q);
					}
				}
			}
			let reach = &self.scratch.reach;
			let taken = &self.scratch.taken;
			out.extend(self.boundary_premises(j, &region, |q| reach[q] == r || taken[q] == t, NONE as Cell));
		}
		self.scratch.cells = stack;
		out
	}

	/// The reasons a fact rests on, premises before conclusions, ending with
	/// the fact's own reasons. Geometric facts and marks have none.
	pub fn explain(&self, facts: &[Fact]) -> Vec<ReasonId> {
		let mut seen = vec![false; self.reasons.len()];
		let mut out = Vec::new();
		let mut stack: Vec<(ReasonId, bool)> = Vec::new();
		for &f in facts {
			for id in self.fact_reasons(f) {
				stack.push((id, false));
			}
		}
		while let Some((id, expanded)) = stack.pop() {
			if expanded {
				out.push(id);
				continue;
			}
			if seen[id as usize] {
				continue;
			}
			seen[id as usize] = true;
			stack.push((id, true));
			for &f in self.reasons[id as usize].premises.iter().rev() {
				for pid in self.fact_reasons(f) {
					if !seen[pid as usize] {
						stack.push((pid, false));
					}
				}
			}
		}
		out
	}

	/// The reasons establishing a fact directly.
	pub fn fact_reasons(&self, fact: Fact) -> Vec<ReasonId> {
		match fact {
			Fact::Out(cell, k) => self.why_out(cell, k).into_iter().collect(),
			Fact::In(cell, k) => {
				let mut ids: Vec<ReasonId> = self
					.raw_candidates(cell)
					.filter(|&j| j != k)
					.filter_map(|j| self.why_out(cell, j))
					.collect();
				ids.sort_unstable();
				ids.dedup();
				ids
			}
			Fact::Wall(e) | Fact::NoWall(e) => {
				let kind = if matches!(fact, Fact::Wall(_)) { MarkKind::Wall } else { MarkKind::NoWall };
				if self.edge[e] == Some(kind) && self.edge_why[e] != NONE { vec![self.edge_why[e]] } else { Vec::new() }
			}
			Fact::Mark(_) => Vec::new(),
		}
	}

	/// Marks used by a set of reasons.
	pub fn marks_used(&self, ids: &[ReasonId]) -> Vec<usize> {
		let mut out: Vec<usize> = ids
			.iter()
			.flat_map(|&id| &self.reasons[id as usize].premises)
			.filter_map(|f| match f {
				Fact::Mark(i) => Some(*i),
				_ => None,
			})
			.collect();
		out.sort_unstable();
		out.dedup();
		out
	}

	/// Facts behind the current contradiction.
	pub fn contradiction_premises(&self) -> Vec<Fact> {
		let Some(c) = &self.contradiction else {
			return Vec::new();
		};
		let mut facts = c.facts.clone();
		for &id in &c.reasons {
			facts.extend(self.reasons[id as usize].premises.iter().copied());
		}
		facts
	}
}

/// The walls the player has: wall marks, and edges between cells painted in
/// different colors. For each edge, the marks that make it a wall.
pub fn player_walls(p: &Puzzle, marks: &[Mark]) -> Vec<Option<Vec<usize>>> {
	let mut wall: Vec<Option<Vec<usize>>> = vec![None; p.num_edges()];
	let mut painted: Vec<Option<(Galaxy, usize)>> = vec![None; p.num_cells()];
	for (i, m) in marks.iter().enumerate() {
		match *m {
			Mark::Edge { edge, kind: MarkKind::Wall } if edge < p.num_edges() => wall[edge] = Some(vec![i]),
			Mark::Paint { cell, galaxy } if cell < p.num_cells() => painted[cell] = Some((galaxy, i)),
			_ => {}
		}
	}
	for (e, w) in wall.iter_mut().enumerate() {
		let (a, b) = p.edge_cells(e);
		if w.is_none()
			&& let (Some((ka, i)), Some((kb, j))) = (painted[a], painted[b])
			&& ka != kb
		{
			*w = Some(vec![i, j]);
		}
	}
	wall
}

/// Indices of set bits.
/// Sorts facts about cells by cell, then edge facts by edge, without repeats.
fn sort_facts(facts: &mut Vec<Fact>) {
	facts.sort_unstable_by_key(|f| match *f {
		Fact::Out(c, k) | Fact::In(c, k) => (0, c, k),
		Fact::Wall(e) | Fact::NoWall(e) => (1, e, 0),
		Fact::Mark(i) => (2, i, 0),
	});
	facts.dedup();
}

fn bits(words: &[u64]) -> impl Iterator<Item = usize> + '_ {
	words.iter().enumerate().flat_map(|(w, &word)| {
		let mut bits = word;
		std::iter::from_fn(move || {
			if bits == 0 {
				return None;
			}
			let b = bits.trailing_zeros() as usize;
			bits &= bits - 1;
			Some(w * 64 + b)
		})
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	fn site(task: &str, w: usize, h: usize) -> Puzzle {
		Puzzle::from_site_task(task, w, h).unwrap()
	}

	fn wall(edge: usize) -> Mark {
		Mark::Edge { edge, kind: MarkKind::Wall }
	}

	fn cross(edge: usize) -> Mark {
		Mark::Edge { edge, kind: MarkKind::NoWall }
	}

	#[test]
	fn propagation_solves_easy_puzzle() {
		let p = site("cdcntdwd", 5, 5);
		let e = Engine::new(&p, &[], Level::Connectivity);
		assert!(e.solved());
		let owner: Vec<Galaxy> = (0..p.num_cells()).map(|c| e.fixed(c).unwrap()).collect();
		#[rustfmt::skip]
		assert_eq!(owner, [
			2, 0, 1, 1, 1,
			2, 3, 3, 3, 3,
			5, 5, 5, 4, 4,
			5, 5, 5, 6, 6,
			7, 7, 7, 6, 6,
		]);
		// Every edge is known and matches the owners.
		for edge in 0..p.num_edges() {
			let (a, b) = p.edge_cells(edge);
			let expected = if owner[a] == owner[b] { MarkKind::NoWall } else { MarkKind::Wall };
			assert_eq!(e.edge_state(edge), Some(expected), "edge {edge}");
		}
		for c in 0..p.num_cells() {
			let ids = e.explain(&[Fact::In(c, owner[c])]);
			assert!(ids.iter().all(|&id| e.reason(id).rule != Rule::Assumption));
		}
	}

	#[test]
	fn wrong_mark_contradicts() {
		let p = site("cdcntdwd", 5, 5);
		// Cells 0 and 1 are in different galaxies; claim they are not.
		let e = Engine::new(&p, &[cross(p.edge_between(0, 1).unwrap())], Level::Connectivity);
		assert!(e.contradiction().is_some());
		let ids = e.explain(&e.contradiction_premises());
		let mut used = e.marks_used(&ids);
		used.extend(e.contradiction_premises().iter().filter_map(|f| match f {
			Fact::Mark(i) => Some(*i),
			_ => None,
		}));
		used.sort_unstable();
		used.dedup();
		assert_eq!(used, [0]);
	}

	#[test]
	fn wrong_paint_contradicts() {
		let p = site("cdcntdwd", 5, 5);
		// Cell (2,0) is in galaxy 5, not 2.
		let e = Engine::new(&p, &[Mark::Paint { cell: p.cell(2, 0), galaxy: 2 }], Level::Connectivity);
		assert!(e.contradiction().is_some());
		let e = Engine::new(&p, &[Mark::Paint { cell: p.cell(2, 0), galaxy: 5 }], Level::Connectivity);
		assert!(e.contradiction().is_none());
	}

	#[test]
	fn wall_between_cells_fixed_by_geometry() {
		let p = site("cdcntdwd", 5, 5);
		// Cells (2,0) and (3,0) are both in galaxy 5 in the only solution.
		let edge = p.edge_between(p.cell(2, 0), p.cell(3, 0)).unwrap();
		let e = Engine::new(&p, &[wall(edge)], Level::Local);
		assert!(e.contradiction().is_some());
	}

	#[test]
	fn walls_do_not_end_at_vertices() {
		// A 2x2 grid with each cell its own galaxy: three walls around the
		// middle vertex force the fourth, and a lone wall is impossible.
		let p = Puzzle::new(2, 2, vec![(0, 0), (0, 2), (2, 0), (2, 2)]).unwrap();
		let e = Engine::new(&p, &[], Level::Local);
		assert!((0..p.num_edges()).all(|edge| e.edge_state(edge) == Some(MarkKind::Wall)));
		// One center in the middle: no walls at all; marking one contradicts.
		let p = Puzzle::new(2, 2, vec![(1, 1)]).unwrap();
		let e = Engine::new(&p, &[wall(0)], Level::Local);
		assert!(e.contradiction().is_some());
		// The vertex rule alone: three crosses force the fourth.
		let p = Puzzle::new(3, 3, vec![(2, 2)]).unwrap();
		let around: Vec<usize> = [(0, 1), (3, 4), (0, 3)].iter().map(|&(a, b)| p.edge_between(a, b).unwrap()).collect();
		let mut e = Engine::new(&p, &[], Level::Local);
		let cp = e.checkpoint();
		for &edge in &around {
			assert!(e.assume(Fact::NoWall(edge)));
		}
		let last = p.edge_between(1, 4).unwrap();
		assert_eq!(e.edge_state(last), Some(MarkKind::NoWall));
		e.undo(cp);
		assert!(e.edge_state(last).is_some(), "the 3x3 single galaxy has no walls anyway");
	}

	/// Cut-offs and walls in reachability never rule out the solution: on
	/// generated puzzles, from scratch and with some of the solution's walls,
	/// crosses and paint marked.
	#[test]
	fn advanced_rules_keep_the_solution() {
		use crate::{assist::Difficulty, generate, search};
		let mut cutoffs = 0;
		for (seed, (w, h, d)) in [(9, 9, Difficulty::Trial), (10, 8, Difficulty::Advanced), (12, 12, Difficulty::Trial), (8, 8, Difficulty::Search)]
			.into_iter()
			.cycle()
			.take(16)
			.enumerate()
		{
			let p = generate::generate(w, h, d, seed as u64 + 1);
			let s = search::solve(&p, &[], 1).solutions.remove(0);
			let mut rng = seed as u64 * 7919 + 1;
			let mut next = move || {
				rng ^= rng << 13;
				rng ^= rng >> 7;
				rng ^= rng << 17;
				rng
			};
			for density in [0, 5, 15] {
				let mut marks = Vec::new();
				for e in 0..p.num_edges() {
					if next() % 100 < density {
						let kind = if s.is_wall(&p, e) { MarkKind::Wall } else { MarkKind::NoWall };
						marks.push(Mark::Edge { edge: e, kind });
					}
				}
				for c in 0..p.num_cells() {
					if next() % 100 < density / 3 {
						marks.push(Mark::Paint { cell: c, galaxy: s.owner[c] });
					}
				}
				let e = Engine::new(&p, &marks, Level::Advanced);
				assert!(e.contradiction().is_none(), "seed {seed}, density {density}");
				for c in 0..p.num_cells() {
					assert!(e.allowed(c, s.owner[c]), "seed {seed}, density {density}: cell {c}");
				}
				cutoffs += e.reasons.iter().filter(|r| r.rule == Rule::Cutoff).count();
			}
		}
		assert!(cutoffs > 0);
	}

	#[test]
	fn undo_restores_state() {
		let p = site("emdsnend", 5, 5);
		let mut e = Engine::new(&p, &[], Level::Local);
		let before: Vec<usize> = (0..p.num_cells()).map(|c| e.count(c)).collect();
		let edges_before: Vec<Option<MarkKind>> = (0..p.num_edges()).map(|x| e.edge_state(x)).collect();
		let cp = e.checkpoint();
		let c = (0..p.num_cells()).find(|&c| e.count(c) > 1).unwrap();
		let k = e.candidates(c).next().unwrap();
		e.assume(Fact::In(c, k));
		e.undo(cp);
		let after: Vec<usize> = (0..p.num_cells()).map(|c| e.count(c)).collect();
		let edges_after: Vec<Option<MarkKind>> = (0..p.num_edges()).map(|x| e.edge_state(x)).collect();
		assert_eq!(before, after);
		assert_eq!(edges_before, edges_after);
	}
}
