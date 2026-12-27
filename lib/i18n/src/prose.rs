//! Which way a piece of prose reads.

use unicode_bidi::{BidiClass, bidi_class};

/// Whether `text` reads right to left; `None` without a letter.
///
/// Its first letter tells, except that a left-to-right name before prose that
/// is mostly right to left, by words, does not turn it. Isolated text does not
/// count.
pub fn reads_rtl(text: &str) -> Option<bool> {
	let (mut ltr, mut rtl, mut depth) = (0_usize, 0_usize, 0_usize);
	// Whether the word at hand has had its first letter.
	let mut counted = false;
	for c in text.chars() {
		match bidi_class(c) {
			BidiClass::LRI | BidiClass::RLI | BidiClass::FSI => depth += 1,
			BidiClass::PDI => depth = depth.saturating_sub(1),
			_ if depth > 0 => {},
			BidiClass::L if !counted => {
				ltr += 1;
				counted = true;
			},
			BidiClass::R | BidiClass::AL if !counted => {
				if ltr == 0 {
					return Some(true);
				}
				rtl += 1;
				counted = true;
			},
			_ if c.is_whitespace() => counted = false,
			_ => {},
		}
	}
	(ltr > 0).then_some(rtl > ltr)
}

#[cfg(test)]
mod tests {
	use super::reads_rtl;

	#[test]
	fn prose_reads_as_it_starts_or_as_most_of_its_words_do() {
		assert_eq!(reads_rtl("12 — 🙂"), None);
		assert_eq!(reads_rtl("Canvas"), Some(false));
		assert_eq!(reads_rtl("12 שלום abc def"), Some(true));
		assert_eq!(reads_rtl("Ollama را متوقف می‌کنم."), Some(true));
		assert_eq!(reads_rtl("The word سلام means hello"), Some(false));
		assert_eq!(reads_rtl("abc שלום"), Some(false), "a tie goes to the first letter");
		assert_eq!(reads_rtl("\u{2066}a b c\u{2069} שלום"), Some(true), "isolates do not count");
	}
}
