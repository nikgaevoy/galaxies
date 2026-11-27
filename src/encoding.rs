//! CNF encoding of the cell-to-galaxy assignment.
//!
//! There is one variable per orbit {p, mirror_k(p)} of each galaxy k, so every
//! galaxy is symmetric about its center by construction. Clauses state that
//! each cell belongs to exactly one galaxy. Each edge has a wall variable,
//! true exactly when its cells are in different galaxies, so the player's
//! marks can be solver assumptions. Connectivity is left to the theory (see
//! `theory`).

use pindakaas::{BoolVal, ClauseDatabase, ClauseDatabaseTools, Lit, Unsatisfiable, Var};

use crate::{
	domains::Domains,
	puzzle::{Puzzle, Solution},
};

/// Up to this many candidates, at-most-one is encoded pairwise; above it, by a
/// sequential counter.
const PAIRWISE_LIMIT: usize = 6;

/// The variables of an encoded puzzle.
#[derive(Clone, Debug)]
pub struct Encoding {
	/// `member[k][cell]`: whether `cell` belongs to galaxy `k`.
	pub member: Vec<Vec<BoolVal>>,
	/// The orbit variables, in creation order.
	pub vars: Vec<Var>,
	/// `walls[e]`: whether edge `e` has a wall.
	pub walls: Vec<Lit>,
	/// Number of clauses added.
	pub num_clauses: usize,
}

impl Encoding {
	/// Creates the variables and adds the exactly-one clauses to `db`.
	pub fn new<Db: ClauseDatabase>(p: &Puzzle, d: &Domains, db: &mut Db) -> Result<Self, Unsatisfiable> {
		let n = p.num_cells();
		let fixed: Vec<bool> = (0..n).map(|cell| d.fixed(cell).is_some()).collect();
		let mut member = vec![vec![BoolVal::Const(false); n]; p.num_galaxies()];
		let mut vars = Vec::new();
		for (k, member_k) in member.iter_mut().enumerate() {
			for cell in 0..n {
				if !d.allowed[k][cell] {
					continue;
				}
				let m = p.mirror(k, cell).expect("domains keep only cells with a mirror");
				member_k[cell] = if m < cell {
					member_k[m]
				} else if fixed[cell] || fixed[m] {
					BoolVal::Const(true)
				} else {
					let v = db.new_var_range(1).start();
					vars.push(v);
					BoolVal::Lit(v.into())
				};
			}
		}

		let mut num_clauses = 0;
		let mut add = |db: &mut Db, clause: &[Lit]| {
			num_clauses += 1;
			db.add_clause(clause.iter().copied())
		};
		for cell in 0..n {
			if fixed[cell] {
				continue;
			}
			let lits: Vec<Lit> = d
				.candidates(cell)
				.map(|k| match member[k][cell] {
					BoolVal::Lit(l) => l,
					BoolVal::Const(_) => unreachable!("only fixed cells have constant membership"),
				})
				.collect();
			add(db, &lits)?;
			if lits.len() <= PAIRWISE_LIMIT {
				for (i, &a) in lits.iter().enumerate() {
					for &b in &lits[i + 1..] {
						add(db, &[!a, !b])?;
					}
				}
			} else {
				// s[i] means "one of lits[..=i] is true".
				let s: Vec<Lit> = db.new_var_range(lits.len() - 1).map(Lit::from).collect();
				for i in 0..lits.len() {
					if i + 1 < lits.len() {
						add(db, &[!lits[i], s[i]])?;
					}
					if i > 0 {
						add(db, &[!lits[i], !s[i - 1]])?;
						if i + 1 < lits.len() {
							add(db, &[!s[i - 1], s[i]])?;
						}
					}
				}
			}
		}
		// Walls: an edge has a wall iff its cells are in different galaxies.
		let walls: Vec<Lit> = db.new_var_range(p.num_edges()).map(Lit::from).collect();
		let mut add = |db: &mut Db, clause: &[BoolVal]| {
			num_clauses += 1;
			db.add_clause(clause.iter().copied())
		};
		for (e, &w) in walls.iter().enumerate() {
			let (a, b) = p.edge_cells(e);
			let w = BoolVal::Lit(w);
			for k in 0..p.num_galaxies() {
				let (xa, xb) = (member[k][a], member[k][b]);
				match (xa, xb) {
					(BoolVal::Const(false), BoolVal::Const(false)) => {}
					_ => {
						// Same galaxy: no wall. No wall: same galaxy.
						add(db, &[!xa, !xb, !w])?;
						add(db, &[w, !xa, xb])?;
						add(db, &[w, !xb, xa])?;
					}
				}
			}
		}
		// Redundant: walls do not end at a vertex.
		for r in 1..p.height {
			for c in 1..p.width {
				let cell = |r: usize, c: usize| p.cell(r, c);
				let e = |x, y| BoolVal::Lit(walls[p.edge_between(x, y).unwrap()]);
				let around = [
					e(cell(r - 1, c - 1), cell(r - 1, c)),
					e(cell(r, c - 1), cell(r, c)),
					e(cell(r - 1, c - 1), cell(r, c - 1)),
					e(cell(r - 1, c), cell(r, c)),
				];
				for i in 0..4 {
					let mut clause = vec![!around[i]];
					clause.extend((0..4).filter(|&j| j != i).map(|j| around[j]));
					add(db, &clause)?;
				}
			}
		}
		Ok(Encoding { member, vars, walls, num_clauses })
	}

	/// Reads the solution off a model.
	pub fn solution(&self, value: impl Fn(Lit) -> bool) -> Solution {
		let n = self.member.first().map_or(0, Vec::len);
		let owner = (0..n)
			.map(|cell| {
				(0..self.member.len())
					.find(|&k| match self.member[k][cell] {
						BoolVal::Const(b) => b,
						BoolVal::Lit(l) => value(l),
					})
					.expect("every cell belongs to a galaxy in a model")
			})
			.collect();
		Solution { owner }
	}
}
