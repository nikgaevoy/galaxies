//! Propagation engine: the galaxies each cell may still belong to, narrowed by
//! deduction rules, with the reason of every deduction recorded so that hints
//! and errors can be explained.
//!
//! The state is a set of candidate galaxies per cell. A galaxy whose mirror
//! of the cell is off the grid is never a candidate (geometry, not a fact
//! worth explaining). Every other removal ("the cell is not in galaxy k") is a
//! fact with a [`Reason`].

use std::collections::VecDeque;

use crate::puzzle::Puzzle;

pub type Cell = usize;
pub type Galaxy = usize;
pub type ReasonId = u32;

const NONE: u32 = u32::MAX;

/// A player's mark on an edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MarkKind {
	/// The two cells are in different galaxies.
	Wall,
	/// The two cells are in the same galaxy.
	NoWall,
}

/// A mark on edge `edge` (see [`Puzzle::edge_cells`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Mark {
	pub edge: usize,
	pub kind: MarkKind,
}

/// A fact about the solution.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fact {
	/// The cell is not in the galaxy.
	Out(Cell, Galaxy),
	/// The cell is in the galaxy.
	In(Cell, Galaxy),
	/// The player's mark with this index (in the engine's mark list).
	Mark(usize),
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
	/// A wall separates the cell from a cell of the galaxy.
	Wall,
	/// The cell has no wall to a cell that is not in the galaxy.
	NoWall,
	/// The cells form a region closed by wall marks with this galaxy's
	/// center as its only center.
	Region,
	/// An assumption (search decision or trial).
	Assumption,
	/// Assuming the opposite leads to a contradiction.
	Trial,
}

impl Rule {
	/// Rough difficulty of the rule for a human, used to rank explanations.
	pub fn weight(self) -> u32 {
		match self {
			Rule::Center | Rule::Symmetry | Rule::MirrorIn | Rule::Wall | Rule::NoWall | Rule::Region => 1,
			Rule::Unreachable | Rule::Articulation => 3,
			Rule::Assumption => 0,
			Rule::Trial => 10,
		}
	}
}

/// A deduction: `cells` are in (`positive`) or out of `galaxy` because of
/// `premises` by `rule`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reason {
	pub rule: Rule,
	pub galaxy: Galaxy,
	pub positive: bool,
	pub cells: Vec<Cell>,
	pub premises: Vec<Fact>,
}

/// Which rules the engine applies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
	/// Centers, symmetry, mirrors of fixed cells and the player's marks.
	Local,
	/// Also reachability and articulation points.
	Connectivity,
}

/// A point to return to with [`Engine::undo`].
#[derive(Clone, Copy, Debug)]
pub struct Checkpoint {
	trail: usize,
	reasons: usize,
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
	reasons: Vec<Reason>,
	trail: Vec<(Cell, Galaxy)>,
	qhead: usize,
	dirty: Vec<bool>,
	dirty_queue: VecDeque<Galaxy>,
	level: Level,
	contradiction: Option<Cell>,
	marks: Vec<Mark>,
	/// Marks per cell: (other cell, kind, mark index).
	marks_at: Vec<Vec<(Cell, MarkKind, usize)>>,
	neighbors: Vec<Vec<Cell>>,
	center_cells: Vec<Vec<Cell>>,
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
}

impl Scratch {
	fn next_stamp(&mut self) -> u32 {
		self.stamp = self.stamp.wrapping_add(1);
		if self.stamp == 0 {
			self.seen.fill(0);
			self.stamp = 1;
		}
		self.stamp
	}
}

impl<'p> Engine<'p> {
	/// Creates the engine with the given marks and propagates.
	pub fn new(p: &'p Puzzle, marks: &[Mark], level: Level) -> Self {
		let (n, galaxies) = (p.num_cells(), p.num_galaxies());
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
		let mut marks_at = vec![Vec::new(); n];
		for (i, m) in marks.iter().enumerate() {
			if m.edge < p.num_edges() {
				let (a, b) = p.edge_cells(m.edge);
				marks_at[a].push((b, m.kind, i));
				marks_at[b].push((a, m.kind, i));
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
			reasons: Vec::new(),
			trail: Vec::new(),
			qhead: 0,
			dirty: vec![false; galaxies],
			dirty_queue: VecDeque::new(),
			level,
			contradiction: None,
			marks: marks.to_vec(),
			marks_at,
			neighbors: (0..n).map(|c| p.neighbors(c).collect()).collect(),
			center_cells: (0..galaxies).map(|k| p.center_cells(k)).collect(),
			cands,
			scratch: Scratch {
				seen: vec![0; n],
				disc: vec![0; n],
				low: vec![0; n],
				fin: vec![0; n],
				parent: vec![0; n],
				witness: vec![0; n],
				..Scratch::default()
			},
		};
		// A cell that no galaxy can reach geometrically.
		engine.contradiction = (0..n).find(|&c| engine.count[c] == 0);
		for k in 0..galaxies {
			let cells = engine.center_cells[k].clone();
			let id = engine.add_reason(Rule::Center, k, true, cells.clone(), Vec::new());
			for c in cells {
				if engine.force_in(c, k, id).is_err() {
					break;
				}
			}
		}
		engine.closed_regions();
		// Cells with a single geometric candidate are fixed without any removal.
		for c in 0..n {
			if engine.contradiction.is_none()
				&& let Some(k) = engine.fixed(c)
			{
				let _ = engine.on_fixed(c, k);
			}
		}
		// A no-wall mark rules out the galaxies one of its cells cannot be in at all.
		for i in 0..engine.marks.len() {
			let m = engine.marks[i];
			if m.kind != MarkKind::NoWall || m.edge >= p.num_edges() {
				continue;
			}
			let (a, b) = p.edge_cells(m.edge);
			for (x, y) in [(a, b), (b, a)] {
				let only_y: Vec<Galaxy> = engine.raw_candidates(y).filter(|&k| !engine.raw(x, k)).collect();
				for k in only_y {
					let id = engine.add_reason(Rule::NoWall, k, false, vec![y], vec![Fact::Mark(i)]);
					if engine.remove(y, k, id).is_err() {
						break;
					}
				}
			}
		}
		// Galaxies whose geometric candidates are already disconnected.
		for k in 0..galaxies {
			engine.mark_dirty(k);
		}
		engine.propagate();
		engine
	}

	/// Regions closed by wall marks with a single center belong to its galaxy:
	/// a galaxy is connected, so it cannot cross a wall of the region.
	fn closed_regions(&mut self) {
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
		let mut wall = vec![None; p.num_edges()];
		for (i, m) in self.marks.iter().enumerate() {
			if m.kind == MarkKind::Wall && m.edge < p.num_edges() {
				wall[m.edge] = Some(i);
			}
		}
		if wall.iter().all(Option::is_none) {
			return;
		}
		for (e, w) in wall.iter().enumerate() {
			if w.is_none() {
				let (a, b) = p.edge_cells(e);
				let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
				parent[ra] = rb;
			}
		}
		let roots: Vec<usize> = (0..n).map(|c| find(&mut parent, c)).collect();
		// For each region: its single center, or NONE if none or several.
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
				if let Some(i) = w {
					let (a, b) = p.edge_cells(e);
					if (roots[a] == r) != (roots[b] == r) {
						premises.push(Fact::Mark(*i));
					}
				}
			}
			let id = self.add_reason(Rule::Region, k, true, cells.clone(), premises);
			for c in cells {
				if self.force_in(c, k, id).is_err() {
					return;
				}
			}
		}
	}

	pub fn puzzle(&self) -> &'p Puzzle {
		self.p
	}

	pub fn marks(&self) -> &[Mark] {
		&self.marks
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

	/// The cell whose candidates ran out, if propagation hit a contradiction.
	pub fn contradiction(&self) -> Option<Cell> {
		self.contradiction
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

	/// What is known about an edge: `Some(Wall)` if the cells cannot share a
	/// galaxy, `Some(NoWall)` if both are fixed to the same galaxy.
	pub fn edge_state(&self, e: usize) -> Option<MarkKind> {
		let (a, b) = self.p.edge_cells(e);
		let (da, db) = (self.cell_bits(a), self.cell_bits(b));
		if da.iter().zip(db).all(|(x, y)| x & y == 0) {
			Some(MarkKind::Wall)
		} else if self.count[a] == 1 && self.count[b] == 1 {
			// They intersect and both are singletons, so they are equal.
			Some(MarkKind::NoWall)
		} else {
			None
		}
	}

	fn cell_bits(&self, cell: Cell) -> &[u64] {
		&self.dom[cell * self.words..(cell + 1) * self.words]
	}

	pub fn checkpoint(&self) -> Checkpoint {
		Checkpoint { trail: self.trail.len(), reasons: self.reasons.len() }
	}

	/// Returns to a checkpoint taken at a fixpoint (after a successful
	/// propagation).
	pub fn undo(&mut self, cp: Checkpoint) {
		while self.trail.len() > cp.trail {
			let (cell, k) = self.trail.pop().unwrap();
			self.dom[cell * self.words + k / 64] |= 1 << (k % 64);
			self.count[cell] += 1;
			self.why[cell * self.galaxies + k] = NONE;
		}
		self.reasons.truncate(cp.reasons);
		self.qhead = self.trail.len();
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
			Fact::Mark(_) => true,
		};
		ok && self.propagate()
	}

	/// Records that assuming `assumption` failed, so its opposite holds, with
	/// the facts the contradiction followed from as premises.
	pub fn add_trial(&mut self, assumption: Fact, premises: Vec<Fact>) -> bool {
		let ok = match assumption {
			Fact::In(cell, k) => {
				let id = self.add_reason(Rule::Trial, k, false, vec![cell], premises);
				self.remove(cell, k, id).is_ok()
			}
			Fact::Out(cell, k) => {
				let id = self.add_reason(Rule::Trial, k, true, vec![cell], premises);
				self.force_in(cell, k, id).is_ok()
			}
			Fact::Mark(_) => true,
		};
		ok && self.propagate()
	}

	/// Applies the rules until nothing changes. Returns false on a
	/// contradiction.
	pub fn propagate(&mut self) -> bool {
		loop {
			while self.qhead < self.trail.len() {
				if self.contradiction.is_some() {
					return false;
				}
				let (cell, k) = self.trail[self.qhead];
				self.qhead += 1;
				if self.on_removed(cell, k).is_err() {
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
				return true;
			};
			self.dirty[k] = false;
			if self.connectivity(k).is_err() {
				return false;
			}
		}
	}

	fn add_reason(&mut self, rule: Rule, galaxy: Galaxy, positive: bool, cells: Vec<Cell>, premises: Vec<Fact>) -> ReasonId {
		self.reasons.push(Reason { rule, galaxy, positive, cells, premises });
		(self.reasons.len() - 1) as ReasonId
	}

	fn mark_dirty(&mut self, k: Galaxy) {
		if !self.dirty[k] {
			self.dirty[k] = true;
			self.dirty_queue.push_back(k);
		}
	}

	/// Removes `k` from the candidates of `cell`.
	fn remove(&mut self, cell: Cell, k: Galaxy, id: ReasonId) -> Result<(), ()> {
		if !self.allowed(cell, k) {
			return Ok(());
		}
		self.dom[cell * self.words + k / 64] &= !(1 << (k % 64));
		self.count[cell] -= 1;
		self.why[cell * self.galaxies + k] = id;
		self.trail.push((cell, k));
		if self.count[cell] == 0 {
			self.contradiction = Some(cell);
			return Err(());
		}
		Ok(())
	}

	/// Removes every candidate of `cell` but `k` (`k` must be a candidate,
	/// otherwise the cell runs out of candidates).
	fn force_in(&mut self, cell: Cell, k: Galaxy, id: ReasonId) -> Result<(), ()> {
		let others: Vec<Galaxy> = self.candidates(cell).filter(|&j| j != k).collect();
		if !self.allowed(cell, k) {
			// The cell cannot be in k: removing the rest empties it.
			for j in others {
				self.remove(cell, j, id)?;
			}
			self.contradiction = Some(cell);
			return Err(());
		}
		for j in others {
			self.remove(cell, j, id)?;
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
		for i in 0..self.marks_at[cell].len() {
			let (q, kind, mark) = self.marks_at[cell][i];
			if kind == MarkKind::NoWall && self.allowed(q, k) {
				let id = self.add_reason(Rule::NoWall, k, false, vec![q], vec![Fact::Mark(mark), Fact::Out(cell, k)]);
				self.remove(q, k, id)?;
			}
		}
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
		for i in 0..self.marks_at[cell].len() {
			let (q, kind, mark) = self.marks_at[cell][i];
			if kind == MarkKind::Wall && self.allowed(q, k) {
				let id = self.add_reason(Rule::Wall, k, false, vec![q], vec![Fact::Mark(mark), Fact::In(cell, k)]);
				self.remove(q, k, id)?;
			}
		}
		self.mark_dirty(k);
		Ok(())
	}

	/// Premises saying that `cells`' neighbors outside `inside` cannot be in
	/// `k`, skipping `except`.
	fn boundary_premises(&self, k: Galaxy, cells: &[Cell], inside: impl Fn(Cell) -> bool, except: Cell) -> Vec<Fact> {
		let mut out: Vec<Fact> = cells
			.iter()
			.flat_map(|&c| &self.neighbors[c])
			.filter(|&&q| q != except && !inside(q) && self.raw(q, k) && !self.allowed(q, k))
			.map(|&q| Fact::Out(q, k))
			.collect();
		out.sort_unstable_by_key(|f| match f {
			Fact::Out(c, _) => *c,
			_ => 0,
		});
		out.dedup();
		out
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
			for &q in &self.neighbors[c] {
				if self.scratch.seen[q] != stamp && self.allowed(q, k) {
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
				for &q in &self.neighbors[c] {
					if self.scratch.seen[q] != stamp && self.allowed(q, k) {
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
			if i < self.neighbors[v].len() {
				s.stack.last_mut().unwrap().1 += 1;
				let u = self.neighbors[v][i];
				let allowed = self.dom[u * self.words + k / 64] >> (k % 64) & 1 == 1;
				if !allowed {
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
			let mut premises = vec![Fact::In(witness, k)];
			premises.extend(self.boundary_premises(k, &subtree, inside, q));
			let id = self.add_reason(Rule::Articulation, k, true, vec![q], premises);
			self.force_in(q, k, id)?;
		}
		Ok(())
	}

	/// The reasons a fact rests on, premises before conclusions, ending with
	/// the fact's own reasons. Geometric facts and marks have none.
	pub fn explain(&self, facts: &[Fact]) -> Vec<ReasonId> {
		let mut seen = vec![false; self.reasons.len()];
		let mut out = Vec::new();
		// Iterative post-order over the reason DAG.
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
			Fact::Mark(_) => Vec::new(),
		}
	}

	/// Facts that make the state of edge `e` known (see [`Self::edge_state`]).
	pub fn edge_premises(&self, e: usize) -> Vec<Fact> {
		let (a, b) = self.p.edge_cells(e);
		match self.edge_state(e) {
			Some(MarkKind::NoWall) => {
				let k = self.fixed(a).unwrap();
				vec![Fact::In(a, k), Fact::In(b, k)]
			}
			Some(MarkKind::Wall) => {
				if let (Some(ka), Some(kb)) = (self.fixed(a), self.fixed(b)) {
					return vec![Fact::In(a, ka), Fact::In(b, kb)];
				}
				// One cell is known: the other cannot be in its galaxy.
				for (x, y) in [(a, b), (b, a)] {
					if let Some(k) = self.fixed(x) {
						return vec![Fact::In(x, k), Fact::Out(y, k)];
					}
				}
				self.raw_candidates(a)
					.filter(|&k| self.raw(b, k))
					.map(|k| {
						let (oa, ob) = (self.why_out(a, k), self.why_out(b, k));
						match (oa, ob) {
							(Some(x), Some(y)) if y < x => Fact::Out(b, k),
							(Some(_), _) => Fact::Out(a, k),
							_ => Fact::Out(b, k),
						}
					})
					.collect()
			}
			None => Vec::new(),
		}
	}

	/// Facts behind the current contradiction: the cell could only be in the
	/// galaxy removed last, and cannot be in it either.
	pub fn contradiction_premises(&self) -> Vec<Fact> {
		let Some(cell) = self.contradiction else {
			return Vec::new();
		};
		match self.trail.iter().rev().find(|&&(c, _)| c == cell) {
			Some(&(_, k)) => vec![Fact::In(cell, k), Fact::Out(cell, k)],
			// No candidate even geometrically.
			None => Vec::new(),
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
}

/// Indices of set bits.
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

	#[test]
	fn propagation_solves_easy_puzzle() {
		let p = Puzzle::from_site_task("cdcntdwd", 5, 5).unwrap();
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
		// Every deduction can be explained down to the centers.
		for c in 0..p.num_cells() {
			let ids = e.explain(&[Fact::In(c, owner[c])]);
			assert!(ids.iter().all(|&id| e.reason(id).rule != Rule::Assumption));
		}
	}

	#[test]
	fn wrong_mark_contradicts() {
		let p = Puzzle::from_site_task("cdcntdwd", 5, 5).unwrap();
		// Cells 0 and 1 are in different galaxies; claim they are not.
		let mark = Mark { edge: p.edge_between(0, 1).unwrap(), kind: MarkKind::NoWall };
		let e = Engine::new(&p, &[mark], Level::Connectivity);
		assert!(e.contradiction().is_some());
		let ids = e.explain(&e.contradiction_premises());
		assert_eq!(e.marks_used(&ids), [0]);
	}

	#[test]
	fn wall_between_cells_fixed_by_geometry() {
		let p = Puzzle::from_site_task("cdcntdwd", 5, 5).unwrap();
		// Cells (2,0) and (3,0) are both in galaxy 5 in the only solution.
		let edge = p.edge_between(p.cell(2, 0), p.cell(3, 0)).unwrap();
		let e = Engine::new(&p, &[Mark { edge, kind: MarkKind::Wall }], Level::Local);
		assert!(e.contradiction().is_some());
		assert_eq!(e.marks_used(&e.explain(&e.contradiction_premises())), [0]);
	}

	#[test]
	fn undo_restores_state() {
		let p = Puzzle::from_site_task("emdsnend", 5, 5).unwrap();
		let mut e = Engine::new(&p, &[], Level::Local);
		let before: Vec<usize> = (0..p.num_cells()).map(|c| e.count(c)).collect();
		let cp = e.checkpoint();
		let c = (0..p.num_cells()).find(|&c| e.count(c) > 1).unwrap();
		let k = e.candidates(c).next().unwrap();
		e.assume(Fact::In(c, k));
		e.undo(cp);
		let after: Vec<usize> = (0..p.num_cells()).map(|c| e.count(c)).collect();
		assert_eq!(before, after);
	}
}

