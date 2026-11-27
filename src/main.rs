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
                                            generated puzzles as corpus lines (label w h task hash)";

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
