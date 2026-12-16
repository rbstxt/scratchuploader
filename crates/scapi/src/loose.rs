//! A forgiving reader for `project.json`.
//!
//! Projects made with edited JSON, and some Scratch saved itself, aren't always valid JSON: lone
//! surrogates, stray `\b` escapes, `Infinity`, comments, nesting thousands deep. Scratch opens
//! most of them, so a download has to get past them too. This reader only finds where values
//! start and end, which is enough to pick out asset names and to swap single values while every
//! other byte stays as it was.

use std::ops::Range;

/// Where a value sits in the document, quotes and brackets included.
pub(crate) type Span = Range<usize>;

/// A document to look values up in. Lookups return `None` when the text breaks off or makes no
/// sense, and nothing at all for values of another type.
#[derive(Clone, Copy)]
pub(crate) struct Loose<'a>(pub &'a [u8]);

impl Loose<'_> {
    /// The document's outermost value.
    pub fn root(self) -> Option<Span> {
        let bom = if self.0.starts_with(b"\xef\xbb\xbf") {
            3
        } else {
            0
        };
        let start = self.skip_space(bom);
        Some(start..self.value_end(start)?)
    }

    /// The members of an object, in order; empty for any other value.
    pub fn members(self, object: &Span) -> Option<Vec<(String, Span)>> {
        let mut out = Vec::new();
        if self.0.get(object.start) != Some(&b'{') {
            return Some(out);
        }
        let mut i = object.start + 1;
        loop {
            i = self.skip_space(i);
            match *self.0.get(i)? {
                b'}' => return Some(out),
                b',' => i += 1,
                b'"' => {
                    let key = i..self.string_end(i)?;
                    i = self.skip_space(key.end);
                    if *self.0.get(i)? != b':' {
                        return None;
                    }
                    let start = self.skip_space(i + 1);
                    let end = self.value_end(start)?;
                    out.push((self.text(&key)?, start..end));
                    i = end;
                }
                _ => return None,
            }
        }
    }

    /// The elements of an array, in order; empty for any other value.
    pub fn elements(self, array: &Span) -> Option<Vec<Span>> {
        let mut out = Vec::new();
        if self.0.get(array.start) != Some(&b'[') {
            return Some(out);
        }
        let mut i = array.start + 1;
        loop {
            i = self.skip_space(i);
            match *self.0.get(i)? {
                b']' => return Some(out),
                b',' => i += 1,
                _ => {
                    let end = self.value_end(i)?;
                    out.push(i..end);
                    i = end;
                }
            }
        }
    }

    /// The text of a string value, without the backspaces Scratch drops when it reads one.
    pub fn text(self, value: &Span) -> Option<String> {
        if self.0.get(value.start) != Some(&b'"') {
            return None;
        }
        let raw = self.0.get(value.start + 1..value.end - 1)?;
        let mut out = Vec::with_capacity(raw.len());
        let mut i = 0;
        while let Some(&b) = raw.get(i) {
            i += 1;
            if b != b'\\' {
                if b != 8 {
                    out.push(b);
                }
                continue;
            }
            let escape = raw.get(i).copied()?;
            i += 1;
            match escape {
                b'b' => {}
                b'n' => out.push(b'\n'),
                b'r' => out.push(b'\r'),
                b't' => out.push(b'\t'),
                b'f' => out.push(12),
                b'u' => {
                    let code = raw
                        .get(i..i + 4)
                        .and_then(|hex| std::str::from_utf8(hex).ok())
                        .and_then(|hex| u32::from_str_radix(hex, 16).ok());
                    if code.is_some() {
                        i += 4;
                    }
                    let c = code.and_then(char::from_u32).unwrap_or('\u{fffd}');
                    if c != '\u{8}' {
                        out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
                    }
                }
                other => out.push(other),
            }
        }
        Some(String::from_utf8_lossy(&out).into_owned())
    }

    /// Skips white space and the comments Scratch 2.0 sometimes left in its files.
    fn skip_space(self, mut i: usize) -> usize {
        loop {
            match (self.0.get(i), self.0.get(i + 1)) {
                (Some(b), _) if b.is_ascii_whitespace() => i += 1,
                (Some(b'/'), Some(b'/')) => i = self.find(i + 2, b"\n"),
                (Some(b'/'), Some(b'*')) => i = self.find(i + 2, b"*/"),
                _ => return i,
            }
        }
    }

    /// The position after the next `mark`, or the end of the document.
    fn find(self, from: usize, mark: &[u8]) -> usize {
        self.0[from..]
            .windows(mark.len())
            .position(|w| w == mark)
            .map_or(self.0.len(), |at| from + at + mark.len())
    }

    /// The position after the string that opens at `start`.
    fn string_end(self, start: usize) -> Option<usize> {
        let mut i = start + 1;
        loop {
            match *self.0.get(i)? {
                b'\\' => i += 2,
                b'"' => return Some(i + 1),
                _ => i += 1,
            }
        }
    }

    /// The position after the value at `start`. Counts brackets instead of recursing, so deep
    /// nesting can't overflow the stack.
    fn value_end(self, start: usize) -> Option<usize> {
        match *self.0.get(start)? {
            b'"' => self.string_end(start),
            b'{' | b'[' => {
                let mut depth = 0usize;
                let mut i = start;
                loop {
                    i = self.skip_space(i);
                    match *self.0.get(i)? {
                        b'"' => {
                            i = self.string_end(i)?;
                            continue;
                        }
                        b'{' | b'[' => depth += 1,
                        b'}' | b']' => depth -= 1,
                        _ => {}
                    }
                    i += 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
            }
            _ => {
                let rest = &self.0[start..];
                let len = rest
                    .iter()
                    .position(|b| b.is_ascii_whitespace() || b",:]}\"/".contains(b))
                    .unwrap_or(rest.len());
                (len > 0).then_some(start + len)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn get(json: &str, key: &str) -> Option<String> {
        let doc = Loose(json.as_bytes());
        let members = doc.members(&doc.root()?)?;
        let (_, span) = members.into_iter().rev().find(|(k, _)| k == key)?;
        Some(json[span].to_string())
    }

    #[test]
    fn finds_values_next_to_things_strict_json_rejects() {
        let json = "\u{feff} { // note\n \"a\": [Infinity, -NaN, 1e999, \"\\ud800\"], /* } */ \"b\":\"\\u\\b0008\\\"}\" , \"c\" :1,}";
        assert_eq!(
            get(json, "a").unwrap(),
            r#"[Infinity, -NaN, 1e999, "\ud800"]"#
        );
        assert_eq!(get(json, "b").unwrap(), r#""\u\b0008\"}""#);
        assert_eq!(get(json, "c").unwrap(), "1");
        assert_eq!(get(json, "d"), None);
    }

    #[test]
    fn text_is_read_the_way_scratch_reads_it() {
        let text = |json: &str| Loose(json.as_bytes()).text(&(0..json.len())).unwrap();
        assert_eq!(text(r#""a\u002epng""#), "a.png");
        assert_eq!(text(r#""a\b\u0008.png""#), "a.png");
        assert_eq!(text(r#""\ud800""#), "\u{fffd}");
        assert_eq!(Loose(b"12").text(&(0..2)), None);
    }

    #[test]
    fn deep_nesting_and_broken_text_are_handled() {
        let deep = format!("{{\"a\":{}{}}}", "[".repeat(200_000), "]".repeat(200_000));
        assert_eq!(get(&deep, "a").unwrap().len(), 400_000);
        for broken in [
            "",
            "{",
            "{\"a\"",
            "{\"a\":",
            "{\"a\":[1,",
            "{\"a\":\"x",
            "\"\\",
        ] {
            assert_eq!(Loose(broken.as_bytes()).root(), None, "{broken}");
        }
    }
}
