use std::{fs, process::ExitCode, time::Duration};

use galaxies::{
	puzzle::Puzzle,
	search,
	solve::{Options, solve, solve_with},
};

const USAGE: &str = "usage:
  galaxies solve TASK WIDTH HEIGHT [HASH]   solve a puzzle-galaxies.com task
  galaxies bench FILE [check|propagate]     solve every `label width height task hash` line with
                                            CaDiCaL (theory checking models only, or propagating;
                                            default propagate) and with the engine's search
  galaxies gen WIDTH HEIGHT LEVEL [SEEDS]   generate puzzles (LEVEL: local, connectivity, trial, search)
  galaxies corpus WIDTH HEIGHT LEVEL N [FIRST_SEED]
                                            generated puzzles as corpus lines (label w h task hash)
  galaxies stats WIDTH HEIGHT LEVEL N [old|new] [SINGLES%] [holes]
                                            galaxy sizes, grades and times of N generated puzzles
                                            (the new generator or the old one; without holes by default)
  galaxies sizes FILE...                    galaxy sizes of the corpus puzzles, by label
  galaxies hints FILE [LIMIT]               solve each corpus puzzle (up to LIMIT) by taking hints;
                                            sizes of the explanations of hints with trials
  galaxies long FILE N                      the N hints with the longest trials met that way, told
                                            step by step, and the commonest runs of rules in trials";

fn main() -> ExitCode {
	let args: Vec<String> = std::env::args().skip(1).collect();
	let result = match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
		["solve", task, w, h] => cmd_solve(task, w, h, None),
		["solve", task, w, h, hash] => cmd_solve(task, w, h, Some(hash)),
		["bench", file] => cmd_bench(file, true),
		["bench", file, "check"] => cmd_bench(file, false),
		["bench", file, "propagate"] => cmd_bench(file, true),
		["gen", w, h, level] => cmd_gen(w, h, level, "1"),
		["gen", w, h, level, seeds] => cmd_gen(w, h, level, seeds),
		["corpus", w, h, level, n] => cmd_corpus(w, h, level, n, "1"),
		["corpus", w, h, level, n, first] => cmd_corpus(w, h, level, n, first),
		["stats", w, h, level, n, ref rest @ ..] => cmd_stats(w, h, level, n, rest),
		["sizes", ref files @ ..] if !files.is_empty() => cmd_sizes(files),
		["hints", file] => cmd_hints(file, usize::MAX),
		["long", file, n] => n.parse().map_err(|e| format!("bad number: {e}")).and_then(|n| cmd_long(file, n)),
		["hints", file, limit] => cmd_hints(file, limit.parse().map_err(|e| format!("bad limit: {e}")).unwrap_or(usize::MAX)),
		_ => Err(USAGE.to_string()),
	};
	match result {
		Ok(true) => ExitCode::SUCCESS,
		Ok(false) => ExitCode::FAILURE,
		Err(e) => {
			eprintln!("{e}");
			ExitCode::from(2)
		}
	}
}

fn parse_puzzle(task: &str, w: &str, h: &str) -> Result<Puzzle, String> {
	let dim = |s: &str| s.parse::<usize>().map_err(|e| format!("bad size {s:?}: {e}"));
	Puzzle::from_site_task(task, dim(w)?, dim(h)?)
}

fn ms(d: Duration) -> f64 {
	d.as_secs_f64() * 1e3
}

fn cmd_solve(task: &str, w: &str, h: &str, hash: Option<&str>) -> Result<bool, String> {
	let puzzle = parse_puzzle(task, w, h)?;
	print!("{}", puzzle.render(None));
	let report = solve(&puzzle, true);
	let s = &report.stats;
	println!(
		"{} galaxies, {} of {} cells fixed by preprocessing, {} vars, {} clauses",
		puzzle.num_galaxies(),
		s.fixed_cells,
		puzzle.num_cells(),
		s.vars,
		s.clauses
	);
	println!(
		"theory: {} checks, {} cuts; time: preprocess {:.2} ms, solve {:.2} ms",
		s.checks,
		s.cuts,
		ms(s.preprocess_time),
		ms(s.solve_time)
	);
	let Some(solution) = &report.solution else {
		println!("no solution");
		return Ok(false);
	};
	print!("{}", puzzle.render(Some(solution)));
	let mut ok = true;
	if let Some(other) = &report.other {
		println!("NOT unique, another solution:");
		print!("{}", puzzle.render(Some(other)));
		ok = false;
	} else {
		println!("unique");
	}
	if let Some(hash) = hash {
		let matches = solution.site_hash(&puzzle, task) == hash;
		println!("site hash: {}", if matches { "match" } else { "MISMATCH" });
		ok &= matches;
	}
	Ok(ok)
}

fn cmd_bench(file: &str, propagate: bool) -> Result<bool, String> {
	let text = fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
	println!(
		"{:<22} {:>5} {:>4} {:>6} {:>5} {:>6} {:>6} {:>6} {:>9} {:>9} {:>7}",
		"label", "size", "K", "fixed", "vars", "clause", "checks", "cuts", "sat ms", "dfs ms", "result"
	);
	let (mut sat_total, mut dfs_total) = (0.0, 0.0);
	let (mut total, mut failed) = (0, 0);
	for (lineno, line) in text.lines().enumerate() {
		let fields: Vec<&str> = line.split_whitespace().collect();
		let [label, w, h, task, hash] = fields[..] else {
			if !fields.is_empty() {
				eprintln!("{file}:{}: expected 5 fields", lineno + 1);
			}
			continue;
		};
		let puzzle = parse_puzzle(task, w, h)?;
		let report = solve_with(&puzzle, &[], Options { check_unique: true, propagate });
		let s = &report.stats;
		let start = std::time::Instant::now();
		let found = search::solve(&puzzle, &[], 2);
		let dfs = ms(start.elapsed());
		let sat = ms(s.preprocess_time + s.solve_time);
		sat_total += sat;
		dfs_total += dfs;
		let dfs_ok = found.solutions.len() == 1 && found.solutions[0].site_hash(&puzzle, task) == hash;
		let result = match &report.solution {
			None => "NO SOL",
			Some(_) if report.other.is_some() => "NOT UNQ",
			Some(sol) if sol.site_hash(&puzzle, task) != hash => "BAD HASH",
			Some(_) if !dfs_ok => "BAD DFS",
			Some(_) => "ok",
		};
		total += 1;
		failed += usize::from(result != "ok");
		println!(
			"{:<22} {:>5} {:>4} {:>5}% {:>5} {:>6} {:>6} {:>6} {:>9.2} {:>9.2} {:>7}",
			label,
			format!("{w}x{h}"),
			puzzle.num_galaxies(),
			100 * s.fixed_cells / puzzle.num_cells(),
			s.vars,
			s.clauses,
			s.checks,
			s.cuts,
			sat,
			dfs,
			result
		);
	}
	println!("total: sat {sat_total:.0} ms, dfs {dfs_total:.0} ms");
	println!("{} of {total} solved, unique and matching the site's hash", total - failed);
	Ok(failed == 0)
}

fn cmd_gen(w: &str, h: &str, level: &str, seeds: &str) -> Result<bool, String> {
	use galaxies::{assist::Difficulty, formats, generate, search};
	let dim = |s: &str| s.parse::<usize>().map_err(|e| format!("bad number {s:?}: {e}"));
	let target = match level {
		"local" => Difficulty::Local,
		"connectivity" => Difficulty::Connectivity,
		"advanced" => Difficulty::Advanced,
		"trial" => Difficulty::Trial,
		"search" => Difficulty::Search,
		_ => return Err(format!("unknown level {level:?}")),
	};
	let mut hits = 0;
	let seeds = dim(seeds)?;
	for seed in 1..=seeds as u64 {
		let start = std::time::Instant::now();
		let p = generate::generate(dim(w)?, dim(h)?, target, seed);
		let t = ms(start.elapsed());
		let unique = search::solve(&p, &[], 2).solutions.len() == 1;
		let (d, trials) = galaxies::assist::rate_detail(&p);
		hits += usize::from(d == target);
		if seeds == 1 {
			print!("{}", p.render(None));
		}
		println!(
			"seed {seed}: {} galaxies, {d:?} ({trials} trials), unique {unique}, {t:.1} ms, {}",
			p.num_galaxies(),
			formats::to_code(&p, &[])
		);
	}
	println!("{hits} of {seeds} at the requested level");
	Ok(true)
}

fn cmd_corpus(w: &str, h: &str, level: &str, n: &str, first: &str) -> Result<bool, String> {
	use galaxies::{assist::Difficulty, formats, generate, search};
	let num = |s: &str| s.parse::<usize>().map_err(|e| format!("bad number {s:?}: {e}"));
	let (w, h, n, first) = (num(w)?, num(h)?, num(n)?, num(first)?);
	let target = match level {
		"local" => Difficulty::Local,
		"connectivity" => Difficulty::Connectivity,
		"advanced" => Difficulty::Advanced,
		"trial" => Difficulty::Trial,
		"search" => Difficulty::Search,
		_ => return Err(format!("unknown level {level:?}")),
	};
	for seed in first..first + n {
		let start = std::time::Instant::now();
		let p = generate::generate_with_effort(w, h, target, seed as u64, 4);
		let found = search::solve(&p, &[], 2);
		if found.solutions.len() != 1 {
			return Err(format!("seed {seed}: not unique"));
		}
		let (d, trials) = galaxies::assist::rate_detail(&p);
		let task = formats::to_site_task(&p);
		let hash = found.solutions[0].site_hash(&p, &task);
		println!("gen-{w}x{h}-{level}-{seed} {w} {h} {task} {hash}");
		eprintln!("seed {seed}: {} galaxies, {d:?}, {trials} trials, {:.0} ms", p.num_galaxies(), ms(start.elapsed()));
	}
	Ok(true)
}

fn parse_level(level: &str) -> Result<galaxies::assist::Difficulty, String> {
	use galaxies::assist::Difficulty;
	match level {
		"local" => Ok(Difficulty::Local),
		"connectivity" => Ok(Difficulty::Connectivity),
		"advanced" => Ok(Difficulty::Advanced),
		"trial" => Ok(Difficulty::Trial),
		"search" => Ok(Difficulty::Search),
		_ => Err(format!("unknown level {level:?}")),
	}
}

/// Galaxy size statistics of a set of puzzles.
#[derive(Default)]
struct Sizes {
	puzzles: usize,
	galaxies: usize,
	cells: usize,
	singles: usize,
	small: usize,
	max_singles: usize,
}

impl Sizes {
	/// Adds a puzzle with these galaxy sizes.
	fn add(&mut self, sizes: &[usize]) {
		let singles = sizes.iter().filter(|&&n| n == 1).count();
		self.puzzles += 1;
		self.galaxies += sizes.len();
		self.cells += sizes.iter().sum::<usize>();
		self.singles += singles;
		self.small += sizes.iter().filter(|&&n| n <= 2).count();
		self.max_singles = self.max_singles.max(singles);
	}

	fn summary(&self) -> String {
		let per = |x: usize| x as f64 / self.puzzles.max(1) as f64;
		let share = |x: usize| 100.0 * x as f64 / self.galaxies.max(1) as f64;
		format!(
			"{:5.1} galaxies, size {:4.1}, singles {:4.1} ({:4.1}%, max {}), size <= 2 {:4.1}%",
			per(self.galaxies),
			self.cells as f64 / self.galaxies.max(1) as f64,
			per(self.singles),
			share(self.singles),
			self.max_singles,
			share(self.small)
		)
	}
}

/// The galaxy sizes of a puzzle's solution (`None` if there is none).
fn galaxy_sizes(p: &Puzzle, owner: Option<&[usize]>) -> Option<Vec<usize>> {
	let found;
	let owner = match owner {
		Some(o) => o,
		None => {
			found = search::solve(p, &[], 1);
			&found.solutions.first()?.owner
		}
	};
	let mut sizes = vec![0; p.num_galaxies()];
	for &k in owner {
		sizes[k] += 1;
	}
	Some(sizes)
}

fn cmd_stats(w: &str, h: &str, level: &str, n: &str, rest: &[&str]) -> Result<bool, String> {
	use galaxies::{assist, generate};
	let num = |s: &str| s.parse::<usize>().map_err(|e| format!("bad number {s:?}: {e}"));
	let (w, h, n) = (num(w)?, num(h)?, num(n)?);
	let target = parse_level(level)?;
	let mut options = generate::Options { holes: false, ..generate::Options::default() };
	for &arg in rest {
		match arg {
			"old" => options.merge = false,
			"new" => options.merge = true,
			"holes" => options.holes = true,
			_ => options.singles = num(arg.trim_end_matches('%'))?,
		}
	}
	let mut sizes = Sizes::default();
	let mut grades = [0usize; 5];
	let mut trial_counts: std::collections::BTreeMap<usize, usize> = Default::default();
	let (mut trials_sum, mut time_sum, mut time_max) = (0, 0.0f64, 0.0f64);
	for seed in 1..=n as u64 {
		let start = std::time::Instant::now();
		let p = generate::generate_with(w, h, target, seed, options);
		let t = ms(start.elapsed());
		time_sum += t;
		time_max = time_max.max(t);
		let found = search::solve(&p, &[], 2);
		if found.solutions.len() != 1 {
			return Err(format!("seed {seed}: {} solutions", found.solutions.len()));
		}
		let (d, trials) = assist::rate_detail(&p);
		grades[assist::grade(d, trials, p.num_cells()) as usize] += 1;
		trials_sum += trials;
		if d >= assist::Difficulty::Trial {
			*trial_counts.entry(if d == assist::Difficulty::Search { usize::MAX } else { trials }).or_insert(0) += 1;
		}
		sizes.add(&galaxy_sizes(&p, Some(&found.solutions[0].owner)).unwrap());
	}
	let want = match target {
		galaxies::assist::Difficulty::Local => 0,
		galaxies::assist::Difficulty::Connectivity => 1,
		galaxies::assist::Difficulty::Advanced => 2,
		galaxies::assist::Difficulty::Trial => 3,
		galaxies::assist::Difficulty::Search => 4,
	};
	println!(
		"{w}x{h} {level} {}{}: {}; on target {}/{n} (grades {grades:?}), trials {:.1}, {:.0} ms avg, {:.0} max; all unique",
		if options.merge { format!("new {}%", options.singles) } else { "old".into() },
		if options.holes { " holes" } else { "" },
		sizes.summary(),
		grades[want],
		trials_sum as f64 / n as f64,
		time_sum / n as f64,
		time_max,
	);
	if !trial_counts.is_empty() {
		let counts: Vec<String> =
			trial_counts.iter().map(|(t, n)| if *t == usize::MAX { format!("more:{n}") } else { format!("{t}:{n}") }).collect();
		println!("  puzzles by trials needed: {}", counts.join(" "));
	}
	Ok(true)
}

fn cmd_sizes(files: &[&str]) -> Result<bool, String> {
	let mut by: std::collections::BTreeMap<String, Sizes> = Default::default();
	for file in files {
		let text = fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
		for line in text.lines() {
			let f: Vec<&str> = line.split_whitespace().collect();
			if f.len() < 4 {
				continue;
			}
			let p = parse_puzzle(f[3], f[1], f[2])?;
			// Generated puzzles are labeled `gen-WxH-level-seed`.
			let label = if f[0].starts_with("gen-") { f[0].rsplit_once('-').map_or(f[0], |(a, _)| a) } else { f[0] };
			if let Some(s) = galaxy_sizes(&p, None) {
				by.entry(format!("{file}: {label}")).or_default().add(&s);
			}
		}
	}
	for (label, s) in &by {
		println!("{label:32} {:3} puzzles: {}", s.puzzles, s.summary());
	}
	Ok(true)
}

/// Explanation sizes of hints with trials.
#[derive(Default)]
struct TrialHints {
	/// Per hint: steps in the chain, counting the steps inside trials.
	total: Vec<usize>,
	/// Per hint: trials in the chain.
	trials: Vec<usize>,
	/// Per trial: steps from the assumption to the contradiction.
	inner: Vec<usize>,
	/// Per trial: beats it is told in on the page (see [`beats`]).
	beats: Vec<usize>,
	/// Hints of every level.
	hints: usize,
	/// Hints without a deduction (only the solution says so).
	unexplained: usize,
	/// Kinds of steps: in hints without trials, outside trials, inside trials.
	kinds: [std::collections::BTreeMap<String, usize>; 3],
	only_premises: Vec<usize>,
	/// Per hint with trials: steps that are not in plain sight (see
	/// [`step_kind`]), and connectivity steps.
	substantive: Vec<usize>,
	connectivity: Vec<usize>,
	/// Per hint without trials: steps, and steps not in plain sight.
	plain_steps: Vec<usize>,
	plain_substantive: Vec<usize>,
	time_ms: f64,
	max_ms: f64,
}

impl TrialHints {
	fn summary(&self) -> String {
		fn dist(v: &[usize]) -> String {
			if v.is_empty() {
				return "-".into();
			}
			let mut v = v.to_vec();
			v.sort_unstable();
			let at = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
			format!("median {}, p90 {}, max {}", at(0.5), at(0.9), v[v.len() - 1])
		}
		format!(
			"{} hints, {} with trials, {} unexplained; steps per hint: {}; trials per hint: {}; steps per trial: {}; beats per trial: {}; {:.0} ms per hint (max {:.0})",
			self.hints,
			self.total.len(),
			self.unexplained,
			dist(&self.total),
			dist(&self.trials),
			dist(&self.inner),
			dist(&self.beats),
			self.time_ms / self.hints.max(1) as f64,
			self.max_ms
		)
	}
}

fn cmd_hints(file: &str, limit: usize) -> Result<bool, String> {
	use galaxies::{
		assist::{self, Difficulty, HintOutcome, StepKind, Target},
		engine::{Mark, MarkKind, Rule},
	};
	let text = fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
	let mut by: std::collections::BTreeMap<String, TrialHints> = Default::default();
	for line in text.lines().take(limit) {
		let f: Vec<&str> = line.split_whitespace().collect();
		if f.len() < 4 {
			continue;
		}
		let p = parse_puzzle(f[3], f[1], f[2])?;
		let label = if f[0].starts_with("gen-") { f[0].rsplit_once('-').map_or(f[0], |(a, _)| a) } else { f[0] };
		let found = search::solve(&p, &[], 1);
		let Some(solution) = found.solutions.first() else { continue };
		let stats = by.entry(label.to_string()).or_default();
		let mut marks: Vec<Mark> = Vec::new();
		loop {
			let start = std::time::Instant::now();
			let outcome = assist::hint(&p, solution, &marks);
			let t = ms(start.elapsed());
			stats.time_ms += t;
			stats.max_ms = stats.max_ms.max(t);
			let HintOutcome::Hint(h) = outcome else { break };
			stats.hints += 1;
			stats.unexplained += usize::from(h.difficulty == Difficulty::Search);
			let has_trial = h.steps.iter().any(|s| s.kind == StepKind::Rule(Rule::Trial));
			let all: Vec<&galaxies::assist::Step> = h.steps.iter().chain(h.steps.iter().flat_map(|s| s.inner.iter())).collect();
			let trivial = ["symmetry-center", "symmetry-mark", "assumption", "contradiction", "only-geom"];
			let substantive = all.iter().filter(|s| !trivial.contains(&step_kind(&p, s).as_str())).count();
			let connectivity = all.iter().filter(|s| matches!(s.kind, StepKind::Rule(Rule::Unreachable | Rule::Articulation))).count();
			if h.difficulty == Difficulty::Trial {
				stats.substantive.push(substantive);
				stats.connectivity.push(connectivity);
			} else if h.difficulty != Difficulty::Search {
				stats.plain_steps.push(all.len());
				stats.plain_substantive.push(substantive);
			}
			for st in &h.steps {
				*stats.kinds[if has_trial { 1 } else { 0 }].entry(step_kind(&p, st)).or_default() += 1;
				if st.kind == StepKind::Only { stats.only_premises.push(st.premise_steps.len()); }
				for inner in &st.inner {
					*stats.kinds[2].entry(step_kind(&p, inner)).or_default() += 1;
					if inner.kind == StepKind::Only { stats.only_premises.push(inner.premise_steps.len()); }
				}
			}
			if h.difficulty == Difficulty::Trial {
				let trials: Vec<_> = h.steps.iter().filter(|s| s.kind == StepKind::Rule(Rule::Trial)).collect();
				stats.trials.push(trials.len());
				stats.inner.extend(trials.iter().map(|s| s.inner.len()));
				stats.beats.extend(trials.iter().map(|s| beats(&s.inner)));
				stats.total.push(h.steps.len() + trials.iter().map(|s| s.inner.len()).sum::<usize>());
			}
			marks.push(match h.target {
				Target::Wall(edge) => Mark::Edge { edge, kind: MarkKind::Wall },
				Target::Paint(cell, galaxy) => Mark::Paint { cell, galaxy },
			});
		}
	}
	for (label, s) in &by {
		println!("{label:20} {}", s.summary());
		for (name, m) in ["no trial", "outer", "inner"].iter().zip(&s.kinds) {
			let total: usize = m.values().sum();
			let mut v: Vec<_> = m.iter().collect();
			v.sort_by_key(|(_, n)| std::cmp::Reverse(**n));
			println!("    {name:8} {total:6} steps: {}", v.iter().map(|(k, n)| format!("{k} {:.0}%", 100.0 * **n as f64 / total as f64)).collect::<Vec<_>>().join(", "));
		}
		let d = |v: &[usize]| {
			let mut v = v.to_vec();
			v.sort_unstable();
			if v.is_empty() { return "-".to_string(); }
			format!("median {}, p90 {}, max {}, mean {:.1}", v[v.len() / 2], v[v.len() * 9 / 10], v[v.len() - 1], v.iter().sum::<usize>() as f64 / v.len() as f64)
		};
		println!("    with trials: substantive steps {}; connectivity steps {}", d(&s.substantive), d(&s.connectivity));
		println!("    without trials: steps {}; substantive {}", d(&s.plain_steps), d(&s.plain_substantive));
		let mut o = s.only_premises.clone();
		o.sort_unstable();
		if !o.is_empty() {
			println!("    only: premises median {}, p90 {}, max {}", o[o.len() / 2], o[o.len() * 9 / 10], o[o.len() - 1]);
		}
	}
	Ok(true)
}

/// A name for a step's kind of observation: its rule, telling apart the
/// symmetry steps whose mirror is another center's cell or a painted cell,
/// and geometric steps.
fn step_kind(p: &Puzzle, s: &galaxies::assist::Step) -> String {
	use galaxies::{assist::StepKind, engine::Rule};
	match s.kind {
		StepKind::Only => if s.premise_steps.is_empty() { "only-geom".into() } else { "only".into() },
		StepKind::Contradiction => "contradiction".into(),
		StepKind::Rule(r) => {
			let geom = s.premise_cells.is_empty();
			match r {
				Rule::Symmetry if geom => "symmetry-mark".into(),
				Rule::Symmetry if s.galaxy.is_some_and(|k| (0..p.num_galaxies()).any(|j| j != k && p.center_cells(j).contains(&s.premise_cells[0]))) => "symmetry-center".into(),
				Rule::Separate if geom => "separate-geom".into(),
				Rule::NoWall if geom => "nowall-geom".into(),
				_ => format!("{r:?}").to_lowercase(),
			}
		}
	}
}

/// How many beats the page tells a trial's chain in (as `beatsOf` in the
/// page): an exclusion used once goes with the step using it, a cell's
/// galaxy found goes with the mirror or path it gives, the assumption with
/// its mirror, and the same deduction from the same facts is one beat.
fn beats(list: &[galaxies::assist::Step]) -> usize {
	use galaxies::{assist::StepKind, engine::Rule};
	let mut users = vec![Vec::new(); list.len()];
	for (i, s) in list.iter().enumerate() {
		for &j in &s.premise_steps {
			users[j].push(i);
		}
	}
	let rule = |s: &galaxies::assist::Step| match s.kind {
		StepKind::Rule(r) => Some(r),
		_ => None,
	};
	let own = |s: &galaxies::assist::Step| s.kind == StepKind::Contradiction || matches!(rule(s), Some(Rule::Assumption | Rule::Unreachable | Rule::Cutoff | Rule::Trial));
	// An edge assumed open: what follows about its two cells' galaxies from
	// it alone goes with it.
	let mut opening = std::collections::HashSet::new();
	let a0 = list.iter().position(|s| rule(s) == Some(Rule::Assumption));
	if let Some(a0) = a0
		&& !list[a0].edges.is_empty()
		&& list[a0].positive
	{
		for (j, s) in list.iter().enumerate() {
			let about = s.edges.is_empty() && s.cells.len() == 1 && list[a0].cells.contains(&s.cells[0]);
			let from_here = s.premise_steps.iter().all(|i| *i == a0 || opening.contains(i));
			if j != a0 && about && from_here && (s.kind == StepKind::Only || (rule(s).is_some() && !s.positive)) {
				opening.insert(j);
			}
		}
	}
	let into: Vec<Option<usize>> = list
		.iter()
		.enumerate()
		.map(|(j, s)| {
			if opening.contains(&j) {
				return a0;
			}
			if rule(s) == Some(Rule::Assumption) {
				return users[j].iter().copied().find(|&i| rule(&list[i]) == Some(Rule::MirrorIn) && list[i].premise_steps.len() == 1);
			}
			if own(s) || users[j].len() != 1 {
				return None;
			}
			let u = &list[users[j][0]];
			let exclusion = rule(s).is_some() && (!s.edges.is_empty() || !s.positive);
			let found = s.kind == StepKind::Only || rule(s) == Some(Rule::Articulation);
			let leads = found && (rule(u) == Some(Rule::MirrorIn) || (s.kind == StepKind::Only && rule(u) == Some(Rule::Articulation)));
			(exclusion || leads).then_some(users[j][0])
		})
		.collect();
	let mut keys = std::collections::HashSet::new();
	for (j, s) in list.iter().enumerate() {
		if into[j].is_none() {
			let key = if own(s) { format!("#{j}") } else { format!("{:?}/{:?}/{}/{:?}", s.kind, s.galaxy, s.positive, s.premise_steps) };
			keys.insert(key);
		}
	}
	keys.len()
}

/// A step in a line: its rule, galaxy (by its center, 1-based), cells and
/// edges (1-based), and the steps it follows from.
fn step_line(p: &Puzzle, s: &galaxies::assist::Step) -> String {
	use galaxies::assist::StepKind;
	let rc = |c: usize| format!("{},{}", c / p.width + 1, c % p.width + 1);
	let kind = match s.kind {
		StepKind::Rule(r) => format!("{r:?}"),
		StepKind::Only => "Only".into(),
		StepKind::Contradiction => "CONTRADICTION".into(),
	};
	let galaxy = s.galaxy.map(|k| {
		let (r, c) = p.centers[k];
		format!(" [{}{}]", if r % 2 == 0 { format!("{}", r / 2 + 1) } else { format!("{}.5", r / 2 + 1) }, if c % 2 == 0 { format!(",{}", c / 2 + 1) } else { format!(",{}.5", c / 2 + 1) })
	});
	let what = if !s.edges.is_empty() {
		s.edges.iter().map(|&e| { let (a, b) = p.edge_cells(e); format!("{}|{}", rc(a), rc(b)) }).collect::<Vec<_>>().join(" ") + if s.positive { " open" } else { " wall" }
	} else {
		format!("{} {}", if s.positive { "in" } else { "out" }, s.cells.iter().map(|&c| rc(c)).collect::<Vec<_>>().join(" "))
	};
	format!("{kind}{} {what} <- {:?}{}", galaxy.unwrap_or_default(), s.premise_steps, if s.in_sight { " (in sight)" } else { "" })
}

fn cmd_long(file: &str, n: usize) -> Result<bool, String> {
	use galaxies::{
		assist::{self, HintOutcome, StepKind, Target},
		engine::{Mark, MarkKind, Rule},
	};
	let text = fs::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
	// (beats, label, hint index, puzzle, hint)
	let mut found: Vec<(usize, String, usize, Puzzle, galaxies::assist::Hint)> = Vec::new();
	let mut runs: std::collections::HashMap<String, usize> = Default::default();
	for line in text.lines() {
		let f: Vec<&str> = line.split_whitespace().collect();
		if f.len() < 4 {
			continue;
		}
		let p = parse_puzzle(f[3], f[1], f[2])?;
		let Some(solution) = search::solve(&p, &[], 1).solutions.into_iter().next() else { continue };
		let mut marks: Vec<Mark> = Vec::new();
		let mut index = 0;
		while let HintOutcome::Hint(h) = assist::hint(&p, &solution, &marks) {
			index += 1;
			let target = match h.target {
				Target::Wall(edge) => Mark::Edge { edge, kind: MarkKind::Wall },
				Target::Paint(cell, galaxy) => Mark::Paint { cell, galaxy },
			};
			let trials: Vec<&galaxies::assist::Step> = h.steps.iter().filter(|s| s.kind == StepKind::Rule(Rule::Trial)).collect();
			if !trials.is_empty() {
				for t in &trials {
					let kinds: Vec<String> = t.inner.iter().map(|s| match s.kind {
						StepKind::Rule(r) => format!("{r:?}"),
						StepKind::Only => "Only".into(),
						StepKind::Contradiction => "Contra".into(),
					}).collect();
					for len in [2, 3] {
						for w in kinds.windows(len) {
							*runs.entry(w.join(" > ")).or_default() += 1;
						}
					}
				}
				let b = trials.iter().map(|t| beats(&t.inner)).sum();
				found.push((b, format!("{} {}", f[0], f[3]), index, p.clone(), h.clone()));
			}
			marks.push(target);
		}
	}
	found.sort_by_key(|x| std::cmp::Reverse(x.0));
	for (b, label, index, p, h) in found.iter().take(n) {
		let target = match h.target {
			Target::Wall(e) => { let (a, c) = p.edge_cells(e); format!("wall {},{}|{},{}", a / p.width + 1, a % p.width + 1, c / p.width + 1, c % p.width + 1) }
			Target::Paint(c, k) => format!("paint {},{} in galaxy {k}", c / p.width + 1, c % p.width + 1),
		};
		println!("=== {label}, hint {index}: {target}; {b} beats");
		for (i, s) in h.steps.iter().enumerate() {
			println!("  {i:>2}. {}", step_line(p, s));
			for (j, t) in s.inner.iter().enumerate() {
				println!("        {j:>2}. {}", step_line(p, t));
			}
		}
	}
	let mut runs: Vec<_> = runs.into_iter().collect();
	runs.sort_by_key(|(k, v)| (std::cmp::Reverse(*v), k.clone()));
	println!("=== commonest runs of rules in trials:");
	for (k, v) in runs.iter().take(30) {
		println!("{v:>5}  {k}");
	}
	Ok(true)
}
