//! Which way Markdown reads: as [`reads_rtl`] finds its first paragraph with
//! prose, taken from the source tree rather than from what a view draws around
//! it. The reader and the editor both ask here, so a list hangs its markers on
//! the same side in either.

use stencil_i18n::reads_rtl;

#[cfg(feature = "editor")]
use crate::edit::model::{MarkAttrs, MarkType, Node};
use crate::{Block, Cell, Inline, location};

/// Appends the prose of `s` to `out`. A host using `skip_bare_locations` draws
/// the same locations out of plain text: a `bare` one becomes a space.
fn text(s: &str, bare: bool, out: &mut String) {
	let mut at = 0;
	while let Some(c) = s[at..].chars().next() {
		if bare && let Some((_, end)) = location::bare(s, at) {
			out.push(' ');
			at = end;
			continue;
		}
		out.push(c);
		at += c.len_utf8();
	}
}

/// Whether `block`'s prose reads right to left; `None` when it has none.
pub fn block(block: &Block<'_>) -> Option<bool> {
	let own = match block {
		Block::Heading { content, .. } | Block::Paragraph(content) => inlines(content),
		Block::Callout { title, .. } => inlines(title),
		Block::Details { summary, .. } => inlines(summary),
		Block::Table { head, rows, .. } => head
			.iter()
			.map(Vec::as_slice)
			.chain(rows.iter().flatten().filter_map(|cell| match cell {
				Cell::Inline(content) => Some(content.as_slice()),
				Cell::Severity { .. } => None,
			}))
			.find_map(inlines),
		_ => None,
	};
	own.or_else(|| {
		let mut found = None;
		block.for_each_nested(&mut |blocks| {
			found = found.or_else(|| blocks.iter().find_map(self::block));
		});
		found
	})
}

/// Whether the prose of `content` reads right to left.
fn inlines(content: &[Inline<'_>]) -> Option<bool> {
	let mut text = String::new();
	prose(content, &mut text);
	reads_rtl(&text)
}

/// Appends the prose of `content` to `out`, a space for what is none.
fn prose(content: &[Inline<'_>], out: &mut String) {
	for inline in content {
		match inline {
			Inline::Text(t) => text(t, true, out),
			// A bare file location draws as code does.
			Inline::Link { content, internal: true, .. } if matches!(content.as_slice(), [Inline::Text(t)] if location(t).is_some()) =>
			{
				out.push(' ');
			},
			Inline::Link { content, .. } => match content.as_slice() {
				[Inline::Text(t)] => text(t, false, out),
				_ => prose(content, out),
			},
			Inline::Note { content, .. }
			| Inline::Strong(content)
			| Inline::Em(content)
			| Inline::Del(content) => prose(content, out),
			_ => out.push(' '),
		}
	}
}

/// The editor keeps a bare location as text with a link mark, not a code mark.
#[cfg(feature = "editor")]
pub fn linked_location(node: &Node) -> bool {
	let Some(mark) = node.marks().get(MarkType::Link) else {
		return false;
	};
	let MarkAttrs::Link { href, .. } = &mark.attrs else {
		return false;
	};
	href.split_once("#L").is_some_and(|(path, _)| {
		location(node.text_str()).is_some_and(|loc| &node.text_str()[loc.path] == path)
	})
}

/// Whether the prose of the editor's `node` reads right to left; `None` when
/// it has none.
#[cfg(feature = "editor")]
pub fn node(node: &Node) -> Option<bool> {
	if node.kind().is_code() {
		return None;
	}
	if !node.is_textblock() {
		return node.content().iter().find_map(self::node);
	}
	let mut text = String::new();
	for inline in node.content().iter() {
		if inline.is_text()
			&& !inline
				.marks()
				.iter()
				.any(|mark| mark.kind == MarkType::Code)
			&& !linked_location(inline)
		{
			text.push_str(inline.text_str());
		} else {
			text.push(' ');
		}
	}
	reads_rtl(&text)
}
