//! The matching behind the file menu's search box: plain std, so it can be tested on its own.

/// A found command: how good the match is (higher is better) and which characters of the text matched (character indices).
#[derive(Debug, PartialEq, Eq)]
pub struct Match {
    pub score: u32,
    pub chars: Vec<usize>,
}

fn lower(s: &str) -> Vec<char> {
    // one char for one char, so the indices stay those of the text as shown
    s.chars().map(|c| c.to_lowercase().next().unwrap_or(c)).collect()
}

fn find(hay: &[char], needle: &[char], from: usize) -> Option<usize> {
    (from..(hay.len() + 1).saturating_sub(needle.len())).find(|&i| hay[i..i + needle.len()] == *needle)
}

/// Matches `query` against `text`, whose last part (the command's own name, after the submenus that lead to it) starts at
/// character `name_at`. Every word of the query found as it is ranks first; else its letters in order.
pub fn matches(query: &str, text: &str, name_at: usize) -> Option<Match> {
    let hay = lower(text);
    let words: Vec<Vec<char>> = query.split_whitespace().map(lower).collect();
    if words.is_empty() {
        return None;
    }
    let word_start = |i: usize| i == 0 || !hay[i - 1].is_alphanumeric();
    let mut chars = Vec::new();
    let mut score = 0;
    let mut whole = true;
    for w in &words {
        // in the command's own name before the path to it, and at the start of a word before the middle of one
        let at = |from: usize| {
            let mut all = Vec::new();
            let mut i = from;
            while let Some(p) = find(&hay, w, i) {
                all.push(p);
                i = p + 1;
            }
            all
        };
        let all = at(0);
        let best = all.iter().copied().max_by_key(|&p| (p >= name_at, word_start(p), p == name_at, std::cmp::Reverse(p)));
        let Some(p) = best else {
            whole = false;
            break;
        };
        score += 1000 + if p >= name_at { 400 } else { 0 } + if word_start(p) { 200 } else { 0 } + if p == name_at { 100 } else { 0 };
        chars.extend(p..p + w.len());
    }
    if !whole {
        chars.clear();
        let mut i = 0;
        for c in words.iter().flatten() {
            let p = i + hay.get(i..)?.iter().position(|h| h == c)?;
            chars.push(p);
            i = p + 1;
        }
        // letters close together first
        let spread = (chars[chars.len() - 1] - chars[0] + 1).saturating_sub(chars.len()) as u32;
        score = 500u32.saturating_sub(spread.min(499));
    } else {
        score = score / words.len() as u32;
    }
    chars.sort_unstable();
    chars.dedup();
    Some(Match { score, chars })
}

/// Character indices as byte ranges of `text`, neighbours joined (what a styled text takes).
pub fn byte_ranges(text: &str, chars: &[usize]) -> Vec<std::ops::Range<usize>> {
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    for (n, (b, c)) in text.char_indices().enumerate() {
        if chars.binary_search(&n).is_ok() {
            match out.last_mut() {
                Some(r) if r.end == b => r.end = b + c.len_utf8(),
                _ => out.push(b..b + c.len_utf8()),
            }
        }
    }
    out
}

/// The query without its last word (Ctrl+Backspace).
pub fn without_last_word(q: &str) -> &str {
    let t = q.trim_end();
    t.rfind(char::is_whitespace).map_or("", |i| &q[..=i])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn score(q: &str, t: &str, at: usize) -> u32 {
        matches(q, t, at).map_or(0, |m| m.score)
    }

    #[test]
    fn nothing_typed_matches_nothing() {
        assert_eq!(matches("  ", "Delete", 0), None);
        assert_eq!(matches("zz", "Delete", 0), None);
        assert_eq!(matches("delete now", "Delete", 0), None);
    }

    #[test]
    fn a_name_that_begins_with_the_query_comes_first() {
        let del = score("de", "Delete", 0);
        assert!(del > score("de", "Open with Code", 0));
        assert!(del > score("de", "Send to Q (TwinDesk)", 8));
        assert!(score("de", "Send to Desktop", 8) > score("de", "Send to Folder", 8));
    }

    #[test]
    fn letters_in_order_match_below_whole_words() {
        let m = matches("cpy", "Copy", 0).unwrap();
        assert_eq!(m.chars, vec![0, 2, 3]);
        assert!(m.score < score("cop", "Copy", 0));
    }

    #[test]
    fn words_may_name_the_submenu_and_the_command() {
        let m = matches("rar add", "WinRAR Add to archive", 7).unwrap();
        assert_eq!(m.chars, vec![3, 4, 5, 7, 8, 9]);
    }

    #[test]
    fn ranges_are_bytes_not_characters() {
        assert_eq!(byte_ranges("Öffnen", &[0, 1]), vec![0..3]);
        assert_eq!(byte_ranges("abcd", &[0, 2, 3]), vec![0..1, 2..4]);
        assert_eq!(matches("öf", "Öffnen", 0).unwrap().chars, vec![0, 1]);
    }

    #[test]
    fn ctrl_backspace_takes_a_word() {
        assert_eq!(without_last_word("send to  desk"), "send to  ");
        assert_eq!(without_last_word("send "), "");
        assert_eq!(without_last_word(""), "");
    }
}
