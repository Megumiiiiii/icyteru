//! Goes on with a Markdown list when a line is broken in the composer.

#[derive(Debug, PartialEq)]
pub enum Next {
    /// The marker the new line starts with.
    Item(String),
    /// The item is empty, so the list ends here: its marker starts at this byte.
    End(usize),
}

/// Length of the marker at the start of a line and the one that follows it.
fn marker(line: &str) -> Option<(usize, String)> {
    let body = line.trim_start_matches([' ', '\t']);
    let indent = &line[..line.len() - body.len()];
    let digits = body.len() - body.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let (length, mut next) = match body.as_bytes().get(digits)? {
        b'-' | b'*' | b'+' | b'>' if digits == 0 => (1, body[..1].to_string()),
        sign @ (b'.' | b')') if (1..=9).contains(&digits) => {
            (digits + 1, format!("{}{}", body[..digits].parse::<u64>().ok()? + 1, *sign as char))
        }
        _ => return None,
    };
    let mut rest = body[length..].strip_prefix(' ')?;
    next.push(' ');
    if let Some(task) = ["[ ] ", "[x] ", "[X] "].iter().find_map(|mark| rest.strip_prefix(mark)) {
        rest = task;
        next.push_str("[ ] ");
    }
    Some((line.len() - rest.len(), format!("{indent}{next}")))
}

/// What breaking the line at `caret`, a byte offset, should lead to besides the break.
pub fn next(text: &str, caret: usize) -> Option<Next> {
    let (before, after) = text.split_at_checked(caret)?;
    let start = before.rfind('\n').map_or(0, |at| at + 1);
    // Code is left alone.
    if before[..start].lines().filter(|line| line.trim_start().starts_with("```")).count() % 2 == 1 {
        return None;
    }
    let line = &before[start..];
    let (length, following) = marker(line)?;
    if !line[length..].trim().is_empty() {
        return Some(Next::Item(following));
    }
    let empty = after.lines().next().unwrap_or("").trim().is_empty();
    empty.then_some(Next::End(start))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_go_on_until_an_item_is_empty() {
        let at_end = |text: &str| next(text, text.len());
        let item = |marker: &str| Some(Next::Item(marker.into()));
        assert_eq!(at_end("- a"), item("- "));
        assert_eq!(at_end("halo\n  * a"), item("  * "));
        assert_eq!(at_end("1. a"), item("2. "));
        assert_eq!(at_end("1. a\n9) b"), item("10) "));
        assert_eq!(at_end("- [x] a"), item("- [ ] "));
        assert_eq!(at_end("> a"), item("> "));
        assert_eq!(at_end("- a\n- "), Some(Next::End(4)));
        assert_eq!(at_end("1. é\n2. "), Some(Next::End(6)));
        assert_eq!(at_end("- [ ] "), Some(Next::End(0)));
        // In the middle the rest becomes the next item; right after the marker nothing does.
        assert_eq!(next("- satu dua", 6), item("- "));
        assert_eq!(next("- satu", 2), None);
        assert_eq!(next("- satu", 1), None);
        for plain in ["", "a", "-a", "**a", "2026", "1.5 a", "1234567890. a", "/help", "- a\n", "```\n- a"] {
            assert_eq!(at_end(plain), None, "{plain}");
        }
        assert_eq!(at_end("```\nx\n```\n- a"), item("- "));
        assert_eq!(next("é", 1), None);
    }
}
