//! WASM API of the Galaxies helper.
//!
//! JavaScript writes a JSON request into memory from [`alloc`] and calls
//! [`call`], which returns a pointer to a little-endian `u32` length followed
//! by the JSON response. The response stays valid until the next call.
//!
//! The loaded puzzle and its solution are kept between calls.

use std::cell::RefCell;

use galaxies::{
	assist::{self, ContradictionOutcome, Difficulty, HintOutcome, Step, StepKind, Target},
	engine::{Engine, Level, Mark, MarkKind, Rule},
	formats,
	generate,
	puzzle::{Puzzle, Solution},
	search,
};
use serde_json::{Value, json};

struct Loaded {
	puzzle: Puzzle,
	solution: Solution,
}

thread_local! {
	static LOADED: RefCell<Option<Loaded>> = const { RefCell::new(None) };
	static OUTPUT: RefCell<Vec<u8>> = const { RefCell::new(Vec::new()) };
}

/// Allocates `len` bytes for a request.
#[unsafe(no_mangle)]
pub extern "C" fn alloc(len: usize) -> *mut u8 {
	let mut buf = Vec::<u8>::with_capacity(len);
	let ptr = buf.as_mut_ptr();
	std::mem::forget(buf);
	ptr
}

/// Frees a request buffer from [`alloc`].
///
/// # Safety
///
/// `ptr` and `len` must come from one [`alloc`] call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn dealloc(ptr: *mut u8, len: usize) {
	drop(unsafe { Vec::from_raw_parts(ptr, 0, len) });
}

/// Handles a JSON request of `len` bytes at `ptr`.
///
/// # Safety
///
/// `ptr` must point to `len` initialized bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn call(ptr: *const u8, len: usize) -> *const u8 {
	let request = unsafe { std::slice::from_raw_parts(ptr, len) };
	let response = match serde_json::from_slice::<Value>(request) {
		Ok(req) => handle(&req).unwrap_or_else(|e| json!({ "error": e })),
		Err(e) => json!({ "error": format!("bad request: {e}") }),
	};
	OUTPUT.with_borrow_mut(|out| {
		let body = response.to_string().into_bytes();
		out.clear();
		out.extend((body.len() as u32).to_le_bytes());
		out.extend(body);
		out.as_ptr()
	})
}

fn handle(req: &Value) -> Result<Value, String> {
	match req["cmd"].as_str().unwrap_or("") {
		"load" => load(req["input"].as_str().ok_or("no input")?),
		"hint" => with_loaded(|l| {
			let focus: Vec<usize> =
				req["questions"].as_array().map(|a| a.iter().filter_map(|v| v.as_u64()).map(|v| v as usize).collect()).unwrap_or_default();
			Ok(hint(l, &marks(req)?, &focus))
		}),
		"contradiction" => with_loaded(|l| Ok(contradiction(l, &marks(req)?))),
		"generate" => {
			let w = req["width"].as_u64().unwrap_or(7) as usize;
			let h = req["height"].as_u64().unwrap_or(w as u64) as usize;
			let level = difficulty_from(req["difficulty"].as_str().unwrap_or("local"));
			let seed = req["seed"].as_u64().unwrap_or(1);
			if !(2..=30).contains(&w) || !(2..=30).contains(&h) {
				return Err("size must be from 2 to 30".into());
			}
			let mut options = generate::Options { holes: req["holes"].as_bool().unwrap_or(false), ..generate::Options::default() };
			// The older partition (more single-cell galaxies), for comparison.
			if let Some(merge) = req["merge"].as_bool() {
				options.merge = merge;
			}
			if let Some(singles) = req["singles"].as_u64() {
				options.singles = singles.min(100) as usize;
			}
			let p = generate::generate_with(w, h, level, seed, options);
			load(&formats::to_code(&p, &[]))
		}
		other => Err(format!("unknown command {other:?}")),
	}
}

fn with_loaded(f: impl FnOnce(&Loaded) -> Result<Value, String>) -> Result<Value, String> {
	LOADED.with_borrow(|l| f(l.as_ref().ok_or("no puzzle loaded")?))
}

/// The player's marks: `marks` as `[edge, 1 wall | 2 cross]`, `paints` as
/// `[cell, galaxy]`.
fn marks(req: &Value) -> Result<Vec<Mark>, String> {
	let mut out = Vec::new();
	for m in req["marks"].as_array().ok_or("no marks")? {
		let edge = m[0].as_u64().ok_or("bad mark")? as usize;
		let kind = match m[1].as_u64() {
			Some(1) => MarkKind::Wall,
			Some(2) => MarkKind::NoWall,
			_ => return Err("bad mark kind".to_string()),
		};
		out.push(Mark::Edge { edge, kind });
	}
	if let Some(paints) = req["paints"].as_array() {
		for m in paints {
			let cell = m[0].as_u64().ok_or("bad paint")? as usize;
			let galaxy = m[1].as_u64().ok_or("bad paint")? as usize;
			out.push(Mark::Paint { cell, galaxy });
		}
	}
	Ok(out)
}

/// Marks as JSON: `{"marks": [[edge, kind]], "paints": [[cell, galaxy]]}`.
fn marks_json(marks: &[Mark]) -> Value {
	let edges: Vec<(usize, u8)> = marks
		.iter()
		.filter_map(|m| match *m {
			Mark::Edge { edge, kind } => Some((edge, mark_kind(kind))),
			_ => None,
		})
		.collect();
	let paints: Vec<(usize, usize)> = marks
		.iter()
		.filter_map(|m| match *m {
			Mark::Paint { cell, galaxy } => Some((cell, galaxy)),
			_ => None,
		})
		.collect();
	json!({ "marks": edges, "paints": paints })
}

fn load(input: &str) -> Result<Value, String> {
	let parsed = formats::parse(input)?;
	let p = parsed.puzzle;
	let found = search::solve(&p, &[], 2);
	let Some(solution) = found.solutions.first().cloned() else {
		return Err("the puzzle has no solution".into());
	};
	let unique = found.solutions.len() == 1;
	let (difficulty, trials) = assist::rate_detail(&p);
	let touch = possible_neighbors(&p);
	let response = json!({
		"width": p.width,
		"height": p.height,
		"centers": p.centers,
		"edges": (0..p.num_edges()).map(|e| p.edge_cells(e)).collect::<Vec<_>>(),
		"walls": (0..p.num_edges()).map(|e| solution.is_wall(&p, e)).collect::<Vec<_>>(),
		"owner": solution.owner,
		"unique": unique,
		"marks": marks_json(&parsed.marks)["marks"],
		"code": formats::to_code(&p, &[]),
		"puzzlink": formats::to_puzzlink(&p),
		"task": parsed.task.unwrap_or_else(|| formats::to_site_task(&p)),
		"difficulty": difficulty_name(difficulty),
		"trials": trials,
		"grade": match assist::grade(difficulty, trials, p.num_cells()) {
			assist::Grade::Easy => "easy",
			assist::Grade::Medium => "medium",
			assist::Grade::Advanced => "advanced",
			assist::Grade::Hard => "hard",
			assist::Grade::VeryHard => "very_hard",
		},
		"touch": touch,
	});
	LOADED.with_borrow_mut(|l| *l = Some(Loaded { puzzle: p, solution }));
	Ok(response)
}

/// Pairs of galaxies that may touch, as far as the rules tell from the
/// start (no marks): `[i, j, n]` with `n` adjacent cell pairs where one cell
/// may be in `i` and the other in `j`. Used to color galaxies apart; it
/// tells nothing the rules do not.
fn possible_neighbors(p: &Puzzle) -> Vec<(usize, usize, usize)> {
	use std::collections::HashMap;
	let e = Engine::new(p, &[], Level::Connectivity);
	let mut count: HashMap<(usize, usize), usize> = HashMap::new();
	for edge in 0..p.num_edges() {
		let (a, b) = p.edge_cells(edge);
		for i in e.candidates(a) {
			for j in e.candidates(b) {
				if i != j {
					*count.entry((i.min(j), i.max(j))).or_default() += 1;
				}
			}
		}
	}
	let mut out: Vec<(usize, usize, usize)> = count.into_iter().map(|((i, j), n)| (i, j, n)).collect();
	out.sort_unstable();
	out
}

fn mark_kind(kind: MarkKind) -> u8 {
	match kind {
		MarkKind::Wall => 1,
		MarkKind::NoWall => 2,
	}
}

fn difficulty_name(d: Difficulty) -> &'static str {
	match d {
		Difficulty::Local => "local",
		Difficulty::Connectivity => "connectivity",
		Difficulty::Advanced => "advanced",
		Difficulty::Trial => "trial",
		Difficulty::Search => "search",
	}
}

fn difficulty_from(s: &str) -> Difficulty {
	match s {
		"connectivity" => Difficulty::Connectivity,
		"advanced" => Difficulty::Advanced,
		"trial" => Difficulty::Trial,
		"search" => Difficulty::Search,
		_ => Difficulty::Local,
	}
}

fn rule_name(r: Rule) -> &'static str {
	match r {
		Rule::Center => "center",
		Rule::Symmetry => "symmetry",
		Rule::MirrorIn => "mirror_in",
		Rule::Unreachable => "unreachable",
		Rule::Articulation => "articulation",
		Rule::Cutoff => "cutoff",
		Rule::Wall => "wall",
		Rule::NoWall => "nowall",
		Rule::Region => "region",
		Rule::Separate => "separate",
		Rule::Join => "join",
		Rule::Vertex => "vertex",
		Rule::Mark => "mark",
		Rule::Assumption => "assumption",
		Rule::Trial => "trial",
	}
}

fn step_json(s: &Step) -> Value {
	let (kind, rule) = match s.kind {
		StepKind::Rule(r) => ("rule", rule_name(r)),
		StepKind::Only => ("only", ""),
		StepKind::Contradiction => ("contradiction", ""),
	};
	let marks = marks_json(&s.marks);
	json!({
		"kind": kind,
		"rule": rule,
		"galaxy": s.galaxy,
		"positive": s.positive,
		"cells": s.cells,
		"edges": s.edges,
		"premise_cells": s.premise_cells,
		"premise_edges": s.premise_edges,
		"marks": marks["marks"],
		"paints": marks["paints"],
		"inner": s.inner.iter().map(step_json).collect::<Vec<_>>(),
		"premise_steps": s.premise_steps,
		"in_sight": s.in_sight,
		"outer_steps": s.outer_steps,
		// A cut-off: the cells imagined in the galaxy, the cell cut off, and
		// its galaxy if it is known (else no galaxy could reach it).
		"taken": s.cutoff.as_ref().map(|c| c.taken.clone()),
		"cut": s.cutoff.as_ref().map(|c| c.cell),
		"cut_galaxy": s.cutoff.as_ref().and_then(|c| c.galaxy),
	})
}

fn hint(l: &Loaded, marks: &[Mark], focus: &[usize]) -> Value {
	match assist::hint_focused(&l.puzzle, &l.solution, marks, focus) {
		HintOutcome::Errors => json!({ "status": "errors" }),
		HintOutcome::Done => json!({ "status": "done" }),
		HintOutcome::Hint(h) => {
			let target = match h.target {
				Target::Wall(edge) => json!({ "type": "wall", "edge": edge }),
				Target::Paint(cell, galaxy) => json!({ "type": "paint", "cell": cell, "galaxy": galaxy }),
			};
			json!({
				"status": "hint",
				"difficulty": difficulty_name(h.difficulty),
				"target": target,
				"area": h.area,
				"steps": h.steps.iter().map(step_json).collect::<Vec<_>>(),
			})
		}
	}
}

fn contradiction(l: &Loaded, marks: &[Mark]) -> Value {
	match assist::contradiction(&l.puzzle, &l.solution, marks) {
		ContradictionOutcome::Consistent => json!({ "status": "consistent" }),
		ContradictionOutcome::Contradiction { marks, steps, story, difficulty } => {
			let set = marks_json(&marks);
			json!({
				"status": "contradiction",
				"marks": set["marks"],
				"paints": set["paints"],
				"difficulty": difficulty_name(difficulty),
				"steps": steps.iter().map(step_json).collect::<Vec<_>>(),
				"story": story.iter().map(step_json).collect::<Vec<_>>(),
			})
		}
	}
}
