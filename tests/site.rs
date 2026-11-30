//! End-to-end check against puzzles from puzzle-galaxies.com: every puzzle
//! must have a unique solution whose hash matches the site's.

use galaxies::{puzzle::Puzzle, solve::solve};

fn check_file(name: &str) {
	let path = format!("{}/{name}", env!("CARGO_MANIFEST_DIR"));
	let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
	for line in text.lines().filter(|l| !l.trim().is_empty()) {
		let [label, w, h, task, hash] = line.split_whitespace().collect::<Vec<_>>()[..] else {
			panic!("{path}: bad line {line:?}");
		};
		let puzzle = Puzzle::from_site_task(task, w.parse().unwrap(), h.parse().unwrap()).unwrap();
		let report = solve(&puzzle, true);
		let solution = report.solution.unwrap_or_else(|| panic!("{label} {task}: no solution"));
		assert!(report.other.is_none(), "{label} {task}: not unique");
		assert_eq!(solution.site_hash(&puzzle, task), hash, "{label} {task}: hash mismatch");
	}
}

#[test]
fn samples() {
	check_file("samples.txt");
}

#[test]
fn corpus() {
	check_file("corpus.txt");
}

#[test]
fn corpus_site2() {
	check_file("corpus_site2.txt");
}

/// Hard puzzles from our generator (hashes of their intended solutions).
#[test]
fn hard() {
	check_file("hard.txt");
}

/// Generated puzzles have a unique solution, as checked by the SAT solver
/// (the generator itself checks with the engine's search).
#[test]
#[ignore = "slow: generates many puzzles"]
fn generated_unique_by_sat() {
	use galaxies::{assist::Difficulty, generate};
	let mut count = 0;
	for (size, level) in [
		(5, Difficulty::Local),
		(7, Difficulty::Connectivity),
		(10, Difficulty::Trial),
		(10, Difficulty::Search),
		(15, Difficulty::Search),
		(20, Difficulty::Trial),
	] {
		for (holes, merge) in [(false, false), (true, false), (false, true), (true, true)] {
			for seed in 1..=8 {
				let p = generate::generate_with(size, size, level, seed, generate::Options { holes, merge, ..Default::default() });
				let report = solve(&p, true);
				assert!(report.solution.is_some(), "{size} {level:?} {seed}: no solution");
				assert!(report.other.is_none(), "{size} {level:?} holes {holes} merge {merge} seed {seed}: two solutions");
				count += 1;
			}
		}
	}
	println!("{count} generated puzzles, all unique");
}
