//! Playing corpus puzzles with hints only: every hint must be right, and
//! hints must finish the puzzle.

use std::time::Instant;

use galaxies::{
	assist::{Difficulty, Hint, HintOutcome, Target, hint},
	engine::{Mark, MarkKind},
	puzzle::{Puzzle, Solution},
	search,
};

/// The mark a hint asks for, checked against the solution.
fn apply(p: &Puzzle, s: &Solution, h: &Hint, what: &str) -> Mark {
	match h.target {
		Target::Wall(e) => {
			assert!(s.is_wall(p, e), "{what}: wrong wall hint");
			Mark::Edge { edge: e, kind: MarkKind::Wall }
		}
		Target::Paint(c, k) => {
			assert_eq!(s.owner[c], k, "{what}: wrong paint hint");
			Mark::Paint { cell: c, galaxy: k }
		}
	}
}

#[test]
fn play_small_corpus_with_hints() {
	play(10);
}

#[test]
#[ignore = "slow: plays every puzzle up to 15x15"]
fn play_corpus_with_hints() {
	play(15);
}

fn play(max_size: usize) {
	let path = format!("{}/corpus.txt", env!("CARGO_MANIFEST_DIR"));
	let text = std::fs::read_to_string(&path).unwrap();
	let mut counts = [0usize; 6];
	let mut slowest = (0.0f64, String::new());
	for line in text.lines() {
		let [label, w, h, task, _] = line.split_whitespace().collect::<Vec<_>>()[..] else { continue };
		let (w, h): (usize, usize) = (w.parse().unwrap(), h.parse().unwrap());
		if w > max_size {
			continue;
		}
		let p = Puzzle::from_site_task(task, w, h).unwrap();
		let s = search::solve(&p, &[], 1).solutions.remove(0);
		let mut marks: Vec<Mark> = Vec::new();
		loop {
			let start = Instant::now();
			let outcome = hint(&p, &s, &marks);
			let t = start.elapsed().as_secs_f64() * 1e3;
			if t > slowest.0 {
				slowest = (t, format!("{label} {task} after {} marks", marks.len()));
			}
			match outcome {
				HintOutcome::Hint(hnt) => {
					counts[hnt.difficulty as usize] += 1;
					marks.push(apply(&p, &s, &hnt, &format!("{label} {task}")));
				}
				HintOutcome::Done => break,
				HintOutcome::Errors => panic!("{label} {task}: errors reported for right marks"),
			}
		}
	}
	println!(
		"hints by difficulty: local {}, connectivity {}, advanced {}, trial {}, search {}; slowest hint {:.1} ms ({})",
		counts[Difficulty::Local as usize],
		counts[Difficulty::Connectivity as usize],
		counts[Difficulty::Advanced as usize],
		counts[Difficulty::Trial as usize],
		counts[Difficulty::Search as usize],
		slowest.0,
		slowest.1
	);
}

#[test]
fn contradictions_in_corpus() {
	use galaxies::assist::{ContradictionOutcome, contradiction, is_wrong};
	let path = format!("{}/corpus.txt", env!("CARGO_MANIFEST_DIR"));
	let text = std::fs::read_to_string(&path).unwrap();
	let mut seed = 12345u64;
	let mut rand = move |n: usize| {
		seed ^= seed << 13;
		seed ^= seed >> 7;
		seed ^= seed << 17;
		(seed % n as u64) as usize
	};
	let mut by_level = [0usize; 6];
	for line in text.lines().step_by(3) {
		let [label, w, h, task, _] = line.split_whitespace().collect::<Vec<_>>()[..] else { continue };
		let p = Puzzle::from_site_task(task, w.parse().unwrap(), h.parse().unwrap()).unwrap();
		let s = search::solve(&p, &[], 1).solutions.remove(0);
		// A third of the edges marked right, then one wrong mark.
		let mut marks: Vec<Mark> = (0..p.num_edges())
			.filter(|_| rand(3) == 0)
			.map(|e| Mark::Edge { edge: e, kind: if s.is_wall(&p, e) { MarkKind::Wall } else { MarkKind::NoWall } })
			.collect();
		let e = rand(p.num_edges());
		marks.retain(|m| !matches!(m, Mark::Edge { edge, .. } if *edge == e));
		let kind = if s.is_wall(&p, e) { MarkKind::NoWall } else { MarkKind::Wall };
		marks.push(Mark::Edge { edge: e, kind });
		match contradiction(&p, &s, &marks) {
			ContradictionOutcome::Consistent => panic!("{label} {task}: missed a wrong mark"),
			ContradictionOutcome::Contradiction { marks: set, difficulty, .. } => {
				by_level[difficulty as usize] += 1;
				assert!(set.iter().any(|m| is_wrong(&p, &s, m)), "{label} {task}: no wrong mark in the set");
				assert!(search::solve(&p, &set, 1).solutions.is_empty(), "{label} {task}: the set is satisfiable");
			}
		}
	}
	println!("contradictions by difficulty: {by_level:?}");
}

#[test]
fn single_wrong_marks_are_their_own_contradiction() {
	use galaxies::assist::{ContradictionOutcome, contradiction};
	let path = format!("{}/corpus.txt", env!("CARGO_MANIFEST_DIR"));
	let text = std::fs::read_to_string(&path).unwrap();
	let mut by_level = [0usize; 6];
	for line in text.lines().step_by(2) {
		let [label, w, h, task, _] = line.split_whitespace().collect::<Vec<_>>()[..] else { continue };
		let p = Puzzle::from_site_task(task, w.parse().unwrap(), h.parse().unwrap()).unwrap();
		let s = search::solve(&p, &[], 1).solutions.remove(0);
		for e in (0..p.num_edges()).step_by(7) {
			let kind = if s.is_wall(&p, e) { MarkKind::NoWall } else { MarkKind::Wall };
			let wrong = Mark::Edge { edge: e, kind };
			match contradiction(&p, &s, &[wrong]) {
				ContradictionOutcome::Contradiction { marks, difficulty, .. } => {
					assert_eq!(marks, [wrong], "{label} {task} edge {e}");
					by_level[difficulty as usize] += 1;
				}
				ContradictionOutcome::Consistent => panic!("{label} {task} edge {e}: missed"),
			}
		}
	}
	println!("single wrong marks by difficulty: {by_level:?}");
}

#[test]
#[ignore = "statistics of explanation lengths"]
fn explanation_lengths() {
	let path = format!("{}/corpus.txt", env!("CARGO_MANIFEST_DIR"));
	let text = std::fs::read_to_string(&path).unwrap();
	let mut lengths: Vec<(usize, String)> = Vec::new();
	for line in text.lines() {
		let [label, w, h, task, _] = line.split_whitespace().collect::<Vec<_>>()[..] else { continue };
		let (w, h): (usize, usize) = (w.parse().unwrap(), h.parse().unwrap());
		if w > 15 {
			continue;
		}
		let p = Puzzle::from_site_task(task, w, h).unwrap();
		let s = search::solve(&p, &[], 1).solutions.remove(0);
		let mut marks: Vec<Mark> = Vec::new();
		while let HintOutcome::Hint(hnt) = hint(&p, &s, &marks) {
			let inner: usize = hnt.steps.iter().map(|st| st.inner.len()).sum();
			lengths.push((hnt.steps.len() + inner, format!("{label} {task} {:?}", hnt.difficulty)));
			marks.push(apply(&p, &s, &hnt, label));
		}
	}
	lengths.sort();
	let n = lengths.len();
	println!(
		"{n} hints; steps: median {}, p90 {}, p99 {}, max {} ({})",
		lengths[n / 2].0,
		lengths[n * 9 / 10].0,
		lengths[n * 99 / 100].0,
		lengths[n - 1].0,
		lengths[n - 1].1
	);
}

#[test]
#[ignore = "prints a long explanation"]
fn show_long_explanation() {
	let p = Puzzle::from_site_task("dizaunmhezzileygwmnzvdhezh", 10, 10).unwrap();
	let s = search::solve(&p, &[], 1).solutions.remove(0);
	let mut marks: Vec<Mark> = Vec::new();
	while let HintOutcome::Hint(hnt) = hint(&p, &s, &marks) {
		if hnt.steps.len() > 30 {
			println!("after {} marks, {} steps, {:?}", marks.len(), hnt.steps.len(), hnt.difficulty);
			let mut counts = std::collections::BTreeMap::new();
			for st in &hnt.steps {
				*counts.entry(format!("{:?}", st.kind)).or_insert(0) += 1;
			}
			println!("{counts:?}");
			for st in hnt.steps.iter().rev().take(12) {
				println!("  {:?} g{:?} {} cells {:?} premises {:?}", st.kind, st.galaxy, st.positive, st.cells, st.premise_cells);
			}
			break;
		}
		marks.push(apply(&p, &s, &hnt, "show"));
	}
}

#[test]
#[ignore = "statistics of puzzle ratings"]
fn rating_distribution() {
	for file in ["corpus.txt", "corpus_site2.txt", "hard.txt"] {
		let text = std::fs::read_to_string(format!("{}/{file}", env!("CARGO_MANIFEST_DIR"))).unwrap();
		let mut by: std::collections::BTreeMap<String, Vec<usize>> = Default::default();
		for line in text.lines() {
			let [label, w, h, task, _] = line.split_whitespace().collect::<Vec<_>>()[..] else { continue };
			let p = Puzzle::from_site_task(task, w.parse().unwrap(), h.parse().unwrap()).unwrap();
			let (d, trials) = galaxies::assist::rate_detail(&p);
			let key = format!("{} {:?}", label.split('-').take(2).collect::<Vec<_>>().join("-"), d);
			by.entry(key).or_default().push(trials);
		}
		for (k, v) in by {
			println!("{file}: {k}: {} puzzles, trials {:?}", v.len(), v);
		}
	}
}
