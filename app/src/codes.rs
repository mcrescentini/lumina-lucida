//! Code replacement: short codes between delimiters expand to full text while captioning.
//! File format: UTF-8, one entry per line, `code<TAB>text[<TAB>variant 2<TAB>variant 3…]`;
//! `\code\` gives the text, `\code2\` the second variant. Lines starting with `#` are comments.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

#[derive(Default, Clone, Debug)]
pub struct Codes {
    map: HashMap<String, Vec<String>>,
    pub path: Option<PathBuf>,
    pub delimiter: char,
}

impl Codes {
    pub fn parse(text: &str, delimiter: char) -> Self {
        let mut map = HashMap::new();
        for line in text.lines() {
            if line.trim_start().starts_with('#') {
                continue;
            }
            let mut cols = line.split('\t');
            let Some(code) = cols.next().map(str::trim).filter(|c| !c.is_empty()) else { continue };
            let vals: Vec<String> = cols.map(|s| s.trim().to_string()).collect();
            if !vals.is_empty() {
                map.insert(code.to_lowercase(), vals);
            }
        }
        Codes { map, path: None, delimiter }
    }

    pub fn load(path: &Path) -> Self {
        let mut c = std::fs::read_to_string(path).map(|t| Self::parse(&t, '\\')).unwrap_or(Codes { delimiter: '\\', ..Default::default() });
        c.path = Some(path.to_path_buf());
        c
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    fn lookup(&self, code: &str) -> Option<&str> {
        let lc = code.to_lowercase();
        if let Some(v) = self.map.get(&lc) {
            return v.first().map(String::as_str);
        }
        // Trailing digit selects a variant: "\anna2\".
        let digits = lc.trim_end_matches(|c: char| c.is_ascii_digit());
        let n: usize = lc[digits.len()..].parse().ok()?;
        self.map.get(digits)?.get(n.checked_sub(1)?).map(String::as_str)
    }

    /// Replaces every `\code\` that is known; unknown codes stay as typed.
    pub fn expand(&self, text: &str) -> String {
        if self.map.is_empty() {
            return text.to_string();
        }
        let d = self.delimiter;
        let mut out = String::with_capacity(text.len());
        let mut rest = text;
        while let Some(a) = rest.find(d) {
            out.push_str(&rest[..a]);
            let after = &rest[a + d.len_utf8()..];
            match after.find(d) {
                Some(b) if b > 0 && !after[..b].contains(char::is_whitespace) => match self.lookup(&after[..b]) {
                    Some(v) => {
                        out.push_str(v);
                        rest = &after[b + d.len_utf8()..];
                    }
                    None => {
                        out.push(d);
                        rest = after;
                    }
                },
                _ => {
                    out.push(d);
                    rest = after;
                }
            }
        }
        out.push_str(rest);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expands_codes_and_variants() {
        let c = Codes::parse("# comment\nar\tAnna Rossi\tA. Rossi\nsm\tSan Marino\n", '\\');
        assert_eq!(c.len(), 2);
        assert_eq!(c.expand("Foto di \\ar\\ a \\SM\\."), "Foto di Anna Rossi a San Marino.");
        assert_eq!(c.expand("\\ar2\\"), "A. Rossi");
        assert_eq!(c.expand("C:\\path\\x \\zz\\"), "C:\\path\\x \\zz\\");
    }
}
