//! UAX #9 bidirectional text over grapheme clusters: the paragraph's
//! embedding levels (resolved by `unicode-bidi`, rules P to I), and the line
//! rules L1 (white space and separators back to the paragraph level) and L2
//! (reversing runs from the highest level down to the lowest odd one).
//!
//! A left-to-right paragraph without a right-to-left character never gets
//! here: [`base_level`] returns `None` and layout keeps its plain
//! left-to-right path.

use std::ops::Range;

use unicode_bidi::{BidiClass, BidiInfo, Level, bidi_class};

/// Base direction of a paragraph (CSS `direction`, HTML `dir`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Direction {
	/// Left to right.
	#[default]
	Ltr,
	/// Right to left.
	Rtl,
	/// Each line, up to a line break, the way its text reads
	/// ([`stencil_i18n::reads_rtl`]; without a letter as the line before it,
	/// the first left to right): CSS `unicode-bidi: plaintext`, but a leading
	/// name does not turn prose that mostly reads the other way, and a line
	/// that reads right to left keeps its left-to-right stretches
	/// ([`ltr_chunks`]) whole.
	Auto,
	/// CSS `unicode-bidi: bidi-override` left to right: logical order, every
	/// run shaped left to right (cell grids such as terminals).
	LtrOverride,
}

impl Direction {
	/// Whether a paragraph of `text` in this direction reads right to left
	/// (`Auto`: whether its first line does), for
	/// mapping `text-align: start` / `end`.
	pub fn resolves_rtl(self, text: &str) -> bool {
		base_level(text, self).is_some_and(|level| level.is_rtl())
	}

	/// Whether the lines of `text` may read in different directions.
	pub fn varies(self, text: &str) -> bool {
		self == Self::Auto && text.contains('\n') && has_rtl(text)
	}
}

/// How rule L1 treats a cluster.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reset {
	/// Keeps its resolved level.
	Keep,
	/// White space or isolate formatting: back to the paragraph level before
	/// a separator and at the line end.
	White,
	/// Segment or paragraph separator (tab, line break): always back to the
	/// paragraph level.
	Separator,
}

/// Whether original bidi class `class` is white space for rule L1 (white
/// space and isolate formatting characters).
pub const fn is_white(class: BidiClass) -> bool {
	matches!(
		class,
		BidiClass::WS | BidiClass::FSI | BidiClass::LRI | BidiClass::RLI | BidiClass::PDI
	)
}

/// Whether `text` holds a character that can open a right-to-left level in
/// a left-to-right paragraph: a right-to-left letter, an Arabic number, or a
/// right-to-left (or first-strong) embedding, override or isolate.
fn has_rtl(text: &str) -> bool {
	use BidiClass::{AL, AN, FSI, R, RLE, RLI, RLO};
	// Every such character is U+0590 or above, whose UTF-8 lead byte is 0xD6
	// or more (continuation bytes stay below): plain text skips the lookups.
	text.bytes().any(|b| b >= 0xd6)
		&& text
			.chars()
			.any(|c| c >= '\u{590}' && matches!(bidi_class(c), R | AL | AN | RLE | RLO | RLI | FSI))
}

/// The paragraph embedding level of `text` laid out in `direction`; `None`
/// when it lays out left to right as it is (no bidi work at all).
pub fn base_level(text: &str, direction: Direction) -> Option<Level> {
	match direction {
		Direction::Rtl => Some(Level::rtl()),
		Direction::LtrOverride => None,
		_ if !has_rtl(text) => None,
		Direction::Ltr => Some(Level::ltr()),
		Direction::Auto => {
			let first = text.split('\n').next().unwrap_or(text);
			Some(level(stencil_i18n::reads_rtl(first) == Some(true)))
		},
	}
}

/// The paragraph level of text that reads right to left (`rtl`) or not.
fn level(rtl: bool) -> Level {
	if rtl { Level::rtl() } else { Level::ltr() }
}

/// [`resolve`] for [`Direction::Auto`]: what it gives for each cluster, and
/// the level of each line by the index of its first cluster.
pub fn resolve_auto(text: &str, starts: &[u32]) -> (Vec<(u8, bool)>, Vec<(u32, u8)>) {
	let count = starts.len() - 1;
	let mut clusters = Vec::with_capacity(count);
	let mut lines = Vec::new();
	let (mut at, mut rtl) = (0, false);
	for line in text.split_inclusive('\n') {
		rtl = stencil_i18n::reads_rtl(line).unwrap_or(rtl);
		let base = level(rtl);
		lines.push((clusters.len() as u32, base.number()));
		// The line with its chunks isolated; where each control went in.
		let mut isolated = String::new();
		let mut controls = Vec::new();
		if rtl {
			let mut done = 0;
			for chunk in ltr_chunks(line) {
				for (to, control) in [(chunk.start, '\u{2066}'), (chunk.end, '\u{2069}')] {
					isolated.push_str(&line[done..to]);
					isolated.push(control);
					controls.push(to);
					done = to;
				}
			}
			isolated.push_str(&line[done..]);
		} else {
			isolated.push_str(line);
		}
		let info = BidiInfo::new(&isolated, Some(base));
		let mut passed = 0;
		while clusters.len() < count && (starts[clusters.len()] as usize) < at + line.len() {
			let start = starts[clusters.len()] as usize - at;
			let empty = starts[clusters.len() + 1] == starts[clusters.len()];
			while controls
				.get(passed)
				.is_some_and(|&control| control <= start)
			{
				passed += 1;
			}
			let moved = start + passed * '\u{2066}'.len_utf8();
			clusters.push(if empty {
				(base.number(), false)
			} else {
				(info.levels[moved].number(), is_white(info.original_classes[moved]))
			});
		}
		at += line.len();
	}
	let last = level(rtl).number();
	if text.is_empty() || text.ends_with('\n') {
		lines.push((clusters.len() as u32, last));
	}
	clusters.resize(count, (last, false));
	(clusters, lines)
}

/// The stretches of `line`, which reads right to left, that would not keep
/// their order without an isolate: left-to-right words with punctuation of
/// their own at an end, such as `--help`, `/tmp` or `cd ../src/`.
///
/// Punctuation and brackets of the sentence around a stretch are not its own,
/// except on a side of its own in a line written in two languages
/// (`به‌روز کنم؟ / Upgrade?`).
fn ltr_chunks(line: &str) -> Vec<Range<usize>> {
	const SIDES: [&str; 2] = ["/", "|"];
	/// Arguments of a command that hold no letter: `npm run dev --`.
	const ARGS: [&str; 5] = ["--", ".", "..", "*", "~"];
	let mut chunks = Vec::new();
	// The stretch at hand, and whether it starts a side.
	let mut chunk: Option<(Range<usize>, bool)> = None;
	let mut side = false;
	let mut close = |chunk: Option<(Range<usize>, bool)>, ends_side: bool| {
		let Some((range, starts_side)) = chunk else {
			return;
		};
		let range = if starts_side && ends_side {
			range
		} else {
			own_text(line, range)
		};
		let text = &line[range.clone()];
		let letter = |c: Option<char>| c.is_some_and(|c| bidi_class(c) == BidiClass::L);
		let last = text.chars().next_back();
		if !letter(text.chars().next()) || !(letter(last) || last.is_some_and(char::is_numeric)) {
			chunks.push(range);
		}
	};
	let mut at = 0;
	for word in line.split_inclusive(char::is_whitespace) {
		let start = at;
		at += word.len();
		let word = word.trim_end();
		if word.is_empty() {
			continue;
		}
		let end = start + word.len();
		if SIDES.contains(&word) {
			close(chunk.take(), true);
			side = true;
			continue;
		}
		let (mut ltr, mut other) = (false, false);
		for c in word.chars() {
			match bidi_class(c) {
				BidiClass::L => ltr = true,
				BidiClass::R
				| BidiClass::AL
				| BidiClass::AN
				| BidiClass::LRI
				| BidiClass::RLI
				| BidiClass::FSI
				| BidiClass::PDI => other = true,
				_ => {},
			}
		}
		if other {
			close(chunk.take(), false);
		} else if ltr {
			match &mut chunk {
				Some((range, _)) => range.end = end,
				None => chunk = Some((start..end, side)),
			}
		} else if let Some((range, _)) = &mut chunk {
			if ARGS.contains(&word) {
				range.end = end;
			}
			// Signs and numbers between two words of a stretch are in it.
			continue;
		}
		side = false;
	}
	close(chunk, true);
	chunks
}

/// `range` of `line` without the punctuation, brackets and quotes at its ends
/// that belong to the sentence around it.
fn own_text(line: &str, range: Range<usize>) -> Range<usize> {
	const PAIRS: [(char, char); 8] = [
		('(', ')'),
		('[', ']'),
		('{', '}'),
		('«', '»'),
		('“', '”'),
		('‘', '’'),
		('"', '"'),
		('\'', '\''),
	];
	let mut text = &line[range.clone()];
	let mut start = range.start;
	loop {
		let before = text.len();
		let ended = text.trim_end_matches(['.', ',', ':', ';', '!', '?', '…', '،', '؛', '؟']);
		// Marks standing alone are a word of the stretch: `git add .`
		if !ended.ends_with(char::is_whitespace) {
			text = ended;
		}
		for (open, close) in PAIRS {
			let opened = text.strip_prefix(open);
			let closed = text.strip_suffix(close);
			let inner = opened.and_then(|t| t.strip_suffix(close));
			if let Some(inner) = inner.filter(|t| !t.contains([open, close])) {
				start += open.len_utf8();
				text = inner;
			} else if let Some(rest) = opened.filter(|t| !t.contains(close)) {
				start += open.len_utf8();
				text = rest;
			} else if let Some(rest) = closed.filter(|t| !t.contains(open)) {
				text = rest;
			}
		}
		if text.len() == before {
			return start..start + text.len();
		}
	}
}

/// The direction of `c` when it is a strong character: a letter, not a digit,
/// a mark or punctuation.
pub fn strong(c: char) -> Option<Direction> {
	match bidi_class(c) {
		BidiClass::L => Some(Direction::Ltr),
		BidiClass::R | BidiClass::AL => Some(Direction::Rtl),
		_ => None,
	}
}

/// The embedding level of each cluster of `text` in a paragraph of level
/// `base` (rules P to I) and whether it is white space for rule L1. The
/// clusters lie between consecutive `starts`; an empty one takes `base`.
pub fn resolve(text: &str, starts: &[u32], base: Level) -> impl Iterator<Item = (u8, bool)> {
	let info = BidiInfo::new(text, Some(base));
	starts.array_windows().map(move |&[start, end]| {
		let at = start as usize;
		match info.levels.get(at) {
			Some(level) if end > start => (level.number(), is_white(info.original_classes[at])),
			_ => (base.number(), false),
		}
	})
}

/// How a line that is laid out on cells of its own, not by
/// [`layout`](crate::layout), reads: a terminal's row.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CellOrder {
	/// The embedding level of each cell: right to left when odd.
	pub levels: Vec<u8>,
	/// The cells from left to right.
	pub visual: Vec<u32>,
}

/// Orders the cells of line `text`, which lie between consecutive `starts`
/// (byte offsets, the last one its end), as a paragraph read `rtl` or not.
pub fn order_cells(text: &str, starts: &[u32], rtl: bool) -> CellOrder {
	let base = if rtl { Level::rtl() } else { Level::ltr() };
	let (mut levels, white): (Vec<u8>, Vec<bool>) = resolve(text, starts, base).unzip();
	let class = |at: usize| if white[at] { Reset::White } else { Reset::Keep };
	reset(&mut levels, class, base.number());
	let mut visual = Vec::new();
	visual_order(&levels, &mut visual);
	CellOrder { levels, visual }
}

/// Rule L1 over one line's `levels` (logical order): separators, and the
/// white space before them or at the line's end, go back to paragraph level
/// `para`. `class(i)` classifies the line's `i`-th cluster.
pub fn reset(levels: &mut [u8], class: impl Fn(usize) -> Reset, para: u8) {
	let mut trailing = true;
	for (index, level) in levels.iter_mut().enumerate().rev() {
		match class(index) {
			Reset::Separator => {
				*level = para;
				trailing = true;
			},
			Reset::White if trailing => *level = para,
			Reset::White => {},
			Reset::Keep => trailing = false,
		}
	}
}

/// Rule L2: the visual order (left to right) of clusters at `levels`
/// (logical order) into `order`, as indices into `levels`.
pub fn visual_order(levels: &[u8], order: &mut Vec<u32>) {
	order.clear();
	order.extend(0..levels.len() as u32);
	let Some(lowest_odd) = levels.iter().copied().filter(|level| level % 2 == 1).min() else {
		// Even levels only: every reversal is undone by the next one down.
		return;
	};
	let highest = levels.iter().copied().max().unwrap_or(0);
	for level in (lowest_odd..=highest).rev() {
		let mut index = 0;
		while index < order.len() {
			if levels[order[index] as usize] < level {
				index += 1;
				continue;
			}
			let start = index;
			while index < order.len() && levels[order[index] as usize] >= level {
				index += 1;
			}
			order[start..index].reverse();
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn order(levels: &[u8]) -> Vec<u32> {
		let mut out = Vec::new();
		visual_order(levels, &mut out);
		out
	}

	#[test]
	fn reorders_right_to_left_runs_and_nested_left_to_right_ones() {
		// "ab CDE f" with CDE right to left in a left-to-right paragraph.
		assert_eq!(order(&[0, 0, 1, 1, 1, 0]), [0, 1, 4, 3, 2, 5]);
		// A right-to-left paragraph "ab CD e" holding a left-to-right "CD":
		// the paragraph reads right to left, "CD" stays in reading order.
		assert_eq!(order(&[1, 1, 2, 2, 1]), [4, 2, 3, 1, 0]);
		// Even levels only (a left-to-right embedding) change nothing.
		assert_eq!(order(&[0, 2, 2, 0]), [0, 1, 2, 3]);
		assert_eq!(order(&[]), [] as [u32; 0]);
	}

	#[test]
	fn line_end_white_space_and_separators_take_the_paragraph_level() {
		use Reset::{Keep, Separator, White};
		let classes = [Keep, White, Separator, Keep, White, White];
		let mut levels = [2, 2, 2, 2, 2, 2];
		reset(&mut levels, |i| classes[i], 1);
		// The space before the tab, the tab and the trailing spaces reset; the
		// letters and nothing else keep their level.
		assert_eq!(levels, [2, 1, 1, 2, 1, 1]);
		let mut inner = [1, 1, 1];
		reset(&mut inner, |i| [Keep, White, Keep][i], 0);
		assert_eq!(inner, [1, 1, 1], "white space between letters keeps its level");
	}

	#[test]
	fn plain_left_to_right_text_skips_bidi() {
		assert_eq!(base_level("Canvas 日本語 🙂", Direction::Ltr), None);
		assert_eq!(base_level("Canvas", Direction::Auto), None);
		assert_eq!(base_level("Canvas", Direction::Rtl), Some(Level::rtl()));
		assert_eq!(base_level("abc שלום", Direction::Ltr), Some(Level::ltr()));
		assert_eq!(base_level("مرحبا abc", Direction::Ltr), Some(Level::ltr()));
		assert_eq!(base_level("abc \u{202b}x", Direction::Ltr), Some(Level::ltr()));
		assert_eq!(base_level("abc שלום", Direction::LtrOverride), None);
	}

	#[test]
	fn cells_order_as_a_line_of_text_does() {
		// "ab CD " with CD right to left: the space at the end stays there.
		let starts = [0, 1, 2, 3, 5, 7, 8];
		let ltr = order_cells("ab אב ", &starts, false);
		assert_eq!((ltr.levels, ltr.visual), (vec![0, 0, 0, 1, 1, 0], vec![0, 1, 2, 4, 3, 5]));
		let rtl = order_cells("ab אב ", &starts, true);
		assert_eq!((rtl.levels, rtl.visual), (vec![2, 2, 1, 1, 1, 1], vec![5, 4, 3, 2, 0, 1]));
	}

	#[test]
	fn left_to_right_stretches_of_a_right_to_left_line_are_isolated() {
		let chunks = |line: &str| -> Vec<String> {
			ltr_chunks(line)
				.into_iter()
				.map(|range| line[range].to_owned())
				.collect()
		};
		assert_eq!(chunks("با --help و /tmp ببین."), ["--help", "/tmp"]);
		assert_eq!(chunks("اول cd ../src/ بعد git commit -m"), ["cd ../src/"]);
		assert_eq!(chunks("اجرای npm run dev -- و git add . بعد"), [
			"npm run dev --",
			"git add ."
		]);
		assert_eq!(chunks("نسخهٔ 3.0-beta و C++."), ["3.0-beta", "C++"]);
		assert_eq!(chunks("تابع foo() و (./run.sh)،"), ["foo()", "./run.sh"]);
		assert!(chunks("از Ollama. و (gopls) 1.27.5!").is_empty(), "the sentence's own marks");
		assert_eq!(chunks("به‌روز کنم؟ / Upgrade only gopls?"), ["Upgrade only gopls?"]);
		assert!(chunks("بله، فقط FreeCAD / Yes, FreeCAD only").is_empty());
	}

	#[test]
	fn auto_resolves_each_line() {
		let text = "سلام\nab\n12\nשלום --x\n";
		let starts: Vec<u32> = text
			.char_indices()
			.map(|(at, _)| at as u32)
			.chain([text.len() as u32])
			.collect();
		let (clusters, lines) = resolve_auto(text, &starts);
		assert_eq!(clusters.len(), starts.len() - 1);
		assert_eq!(lines, [(0, 1), (5, 0), (8, 0), (11, 1), (20, 1)]);
		assert_eq!(clusters[16].0, 2, "the dashes go with their letter");
	}

	#[test]
	fn auto_takes_the_direction_of_the_prose() {
		assert_eq!(base_level("12 שלום abc", Direction::Auto), Some(Level::rtl()));
		assert_eq!(base_level("abc שלום", Direction::Auto), Some(Level::ltr()));
		assert_eq!(base_level("مرحبا", Direction::Auto), Some(Level::rtl()));
		assert_eq!(base_level("abc שלום עולם", Direction::Auto), Some(Level::rtl()));
	}
}
