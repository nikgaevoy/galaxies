//! Puzzle formats: puzzle-galaxies.com tasks, puzz.link URLs, the helper's
//! own code (made by the bookmarklet), and free-form input.

use crate::{
	engine::{Mark, MarkKind},
	puzzle::Puzzle,
};

/// A puzzle read from some input, possibly with the player's progress.
#[derive(Clone, Debug)]
pub struct Parsed {
	pub puzzle: Puzzle,
	/// The puzzle-galaxies.com task, if the input had one.
	pub task: Option<String>,
	pub marks: Vec<Mark>,
}

/// Encodes centers as a puzzle-galaxies.com task.
pub fn to_site_task(p: &Puzzle) -> String {
	let stride = 2 * p.width - 1;
	let mut positions: Vec<usize> = p.centers.iter().map(|&(r, c)| r * stride + c).collect();
	positions.sort_unstable();
	let mut out = String::new();
	let mut pos = 0;
	for target in positions {
		let mut gap = target - pos;
		while gap >= 25 {
			out.push('z');
			gap -= 25;
		}
		out.push((b'a' + gap as u8) as char);
		pos = target + 1;
	}
	out
}

/// Decodes a puzz.link (pzprjs) Tentaisho URL.
pub fn from_puzzlink(url: &str) -> Result<Puzzle, String> {
	let query = url.split_once('?').map_or(url, |(_, q)| q);
	let parts: Vec<&str> = query.split('/').collect();
	if !parts.first().is_some_and(|pid| pid.contains("tentai")) {
		return Err("not a Tentaisho (Galaxies) puzz.link URL".into());
	}
	// [variant/][pflag/]cols/rows/body
	let i = (1..parts.len().saturating_sub(1))
		.find(|&i| parts[i].parse::<usize>().is_ok() && parts[i + 1].parse::<usize>().is_ok())
		.ok_or("no size in the URL")?;
	let cols: usize = parts[i].parse().unwrap();
	let rows: usize = parts[i + 1].parse().unwrap();
	if cols == 0 || rows == 0 || cols > 100 || rows > 100 {
		return Err(format!("bad size {cols}x{rows}"));
	}
	let body = parts.get(i + 2).copied().unwrap_or("");
	let width = 2 * cols - 1;
	let max = width * (2 * rows - 1);
	let mut centers = Vec::new();
	let mut s = 0;
	let mut chars = body.chars();
	for ch in chars.by_ref() {
		match ch {
			'0'..='9' | 'a'..='f' => {
				let val = ch.to_digit(16).unwrap() as usize;
				centers.push((s / width, s % width));
				s += (val >> 1) + 1;
			}
			'g'..='z' => s += ch.to_digit(36).unwrap() as usize - 15,
			_ => {}
		}
		if s >= max {
			break;
		}
	}
	// What follows marks empty cells, which this helper does not support.
	let rest: String = chars.collect();
	if rest.chars().any(|c| c != '0') {
		return Err("puzzles with empty cells are not supported".into());
	}
	Puzzle::new(cols, rows, centers)
}

/// Encodes a puzzle as a puzz.link Tentaisho URL.
pub fn to_puzzlink(p: &Puzzle) -> String {
	let width = 2 * p.width - 1;
	let max = width * (2 * p.height - 1);
	let mut dots = vec![false; max];
	for &(r, c) in &p.centers {
		dots[r * width + c] = true;
	}
	let mut out = String::new();
	let mut count = 0;
	let mut s = 0;
	while s < max {
		let mut piece = String::new();
		if dots[s] {
			match (1..=7).find(|&i| s + i < max && dots[s + i]) {
				Some(i) => {
					piece = format!("{:x}", 2 * (i - 1));
					s += i - 1;
				}
				None => {
					piece = "e".into();
					s += 7;
				}
			}
		} else {
			count += 1;
		}
		if count == 0 {
			out += &piece;
		} else if !piece.is_empty() || count == 20 {
			out.push(std::char::from_digit(count + 15, 36).unwrap());
			out += &piece;
			count = 0;
		}
		s += 1;
	}
	if count > 0 {
		out.push(std::char::from_digit(count + 15, 36).unwrap());
	}
	format!("https://puzz.link/p?tentaisho/{}/{}/{out}", p.width, p.height)
}

/// The helper's own code: `galaxies:W:H:TASK[:PROGRESS]`, where PROGRESS has
/// one character per edge: `0` unmarked, `1` wall, `2` no wall. Painted
/// cells are not part of the code.
pub fn to_code(p: &Puzzle, marks: &[Mark]) -> String {
	let mut s = format!("galaxies:{}:{}:{}", p.width, p.height, to_site_task(p));
	if !marks.is_empty() {
		let mut progress = vec!['0'; p.num_edges()];
		for m in marks {
			if let Mark::Edge { edge, kind } = *m {
				progress[edge] = if kind == MarkKind::Wall { '1' } else { '2' };
			}
		}
		s.push(':');
		s.extend(progress);
	}
	s
}

fn from_code(code: &str) -> Result<Parsed, String> {
	let parts: Vec<&str> = code.trim().split(':').collect();
	let [_, w, h, task, rest @ ..] = &parts[..] else {
		return Err("bad code".into());
	};
	let dim = |s: &str| s.parse::<usize>().map_err(|_| format!("bad size {s:?}"));
	let puzzle = Puzzle::from_site_task(task, dim(w)?, dim(h)?)?;
	let mut marks = Vec::new();
	if let Some(progress) = rest.first() {
		for (edge, ch) in progress.chars().enumerate().take(puzzle.num_edges()) {
			match ch {
				'1' => marks.push(Mark::Edge { edge, kind: MarkKind::Wall }),
				'2' => marks.push(Mark::Edge { edge, kind: MarkKind::NoWall }),
				_ => {}
			}
		}
	}
	Ok(Parsed { puzzle, task: Some(task.to_string()), marks })
}

/// Reads a puzzle from any supported input: the helper's code, a puzz.link
/// URL, or a puzzle-galaxies.com task with its size (`TASK W H`, `W H TASK`,
/// `WxH TASK`, or a corpus line `label W H TASK HASH`).
pub fn parse(input: &str) -> Result<Parsed, String> {
	let input = input.trim();
	if input.starts_with("galaxies:") {
		return from_code(input);
	}
	if input.contains("tentai") {
		return from_puzzlink(input).map(|puzzle| Parsed { puzzle, task: None, marks: Vec::new() });
	}
	let tokens: Vec<&str> = input.split(|c: char| c.is_whitespace() || c == ',' || c == ';').filter(|t| !t.is_empty()).collect();
	let mut sizes = Vec::new();
	let mut task = None;
	for t in &tokens {
		if let Some((a, b)) = t.split_once(['x', 'X', '×'])
			&& let (Ok(a), Ok(b)) = (a.parse::<usize>(), b.parse::<usize>())
		{
			sizes.extend([a, b]);
		} else if let Ok(n) = t.parse::<usize>() {
			sizes.push(n);
		} else if t.chars().all(|c| c.is_ascii_lowercase()) && task.is_none_or(|old: &str| t.len() > old.len()) {
			// The longest such token: a label like "daily" is shorter than the task.
			task = Some(*t);
		}
	}
	// In a corpus line the label comes first and the hash (hex) last; the
	// task is the token made only of letters a-z (a hash has digits).
	let task = task.ok_or("no task found: expected letters a-z")?;
	let [w, h, ..] = sizes[..] else {
		return Err("no size found: expected width and height".into());
	};
	if w == 0 || h == 0 || w > 100 || h > 100 {
		return Err(format!("bad size {w}x{h}"));
	}
	let puzzle = Puzzle::from_site_task(task, w, h)?;
	Ok(Parsed { puzzle, task: Some(task.to_string()), marks: Vec::new() })
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn site_task_round_trip() {
		for (task, w, h) in [("cdcntdwd", 5, 5), ("bhlmvcgfzjqyuvljziffzmizncmenbxozlsfnzzrmuzmenzkxqdzudpfp", 15, 15)] {
			let p = Puzzle::from_site_task(task, w, h).unwrap();
			assert_eq!(to_site_task(&p), task);
		}
	}

	#[test]
	fn puzzlink_round_trip() {
		let p = Puzzle::from_site_task("bhlmvcgfzjqyuvljziffzmizncmenbxozlsfnzzrmuzmenzkxqdzudpfp", 15, 15).unwrap();
		let url = to_puzzlink(&p);
		let q = from_puzzlink(&url).unwrap();
		assert_eq!((q.width, q.height), (15, 15));
		assert_eq!(q.centers, p.centers);
		// Hand-made: 2x1 grid, one center on the edge between the cells
		// (dot index 1 of 3), encoded as "g" (skip 1) then "e" (dot, none after).
		let q = from_puzzlink("https://puzz.link/p?tentaisho/2/1/ge").unwrap();
		assert_eq!(q.centers, [(0, 1)]);
		assert_eq!(to_puzzlink(&q), "https://puzz.link/p?tentaisho/2/1/ge");
	}

	#[test]
	fn parses_inputs() {
		let monthly = parse("daily 5 5 cdcntdwd 0123abcd").unwrap();
		assert_eq!(monthly.task.as_deref(), Some("cdcntdwd"));
		for input in ["cdcntdwd 5 5", "5 5 cdcntdwd", "5x5 cdcntdwd", "5x5-normal 5 5 cdcntdwd fcef4564ef5a5368c4d8dd1ffeb65d74"] {
			let parsed = parse(input).unwrap();
			assert_eq!(parsed.puzzle.centers.len(), 8, "{input}");
			assert_eq!(parsed.task.as_deref(), Some("cdcntdwd"));
		}
		let p = Puzzle::from_site_task("cdcntdwd", 5, 5).unwrap();
		let marks = [Mark::Edge { edge: 3, kind: MarkKind::Wall }, Mark::Edge { edge: 7, kind: MarkKind::NoWall }];
		let parsed = parse(&to_code(&p, &marks)).unwrap();
		assert_eq!(parsed.marks, marks);
		assert!(parse(&to_puzzlink(&p)).is_ok());
	}
}
