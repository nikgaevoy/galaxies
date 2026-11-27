//! The pure-Rust solver against puzzles from puzzle-galaxies.com: a unique
//! solution matching the site's hash.

use galaxies::{
	engine::{Engine, Level},
	puzzle::Puzzle,
	search::solve,
};

fn check_file(name: &str) {
	let path = format!("{}/{name}", env!("CARGO_MANIFEST_DIR"));
	let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
	let (mut local, mut connectivity, mut total) = (0, 0, 0);
	for line in text.lines().filter(|l| !l.trim().is_empty()) {
		let [label, w, h, task, hash] = line.split_whitespace().collect::<Vec<_>>()[..] else {
			panic!("{path}: bad line {line:?}");
		};
		let puzzle = Puzzle::from_site_task(task, w.parse().unwrap(), h.parse().unwrap()).unwrap();
		let found = solve(&puzzle, &[], 2);
		assert_eq!(found.solutions.len(), 1, "{label} {task}: expected a unique solution");
		assert_eq!(found.solutions[0].site_hash(&puzzle, task), hash, "{label} {task}: hash mismatch");
		total += 1;
		local += usize::from(Engine::new(&puzzle, &[], Level::Local).solved());
		connectivity += usize::from(Engine::new(&puzzle, &[], Level::Connectivity).solved());
	}
	println!("{name}: {total} puzzles, solved by local rules: {local}, with connectivity: {connectivity}");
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
