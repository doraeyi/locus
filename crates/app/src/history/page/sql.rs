use super::*;

// ---- SQL colouring ----------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Span {
    Keyword,
    Str,
    Number,
    Comment,
    Func,
}

const KEYWORDS: &[&str] = &[
    "SELECT",
    "FROM",
    "WHERE",
    "AND",
    "OR",
    "NOT",
    "NULL",
    "IS",
    "IN",
    "LIKE",
    "BETWEEN",
    "EXISTS",
    "JOIN",
    "LEFT",
    "RIGHT",
    "INNER",
    "OUTER",
    "CROSS",
    "ON",
    "USING",
    "GROUP",
    "BY",
    "ORDER",
    "HAVING",
    "LIMIT",
    "OFFSET",
    "AS",
    "DISTINCT",
    "UNION",
    "ALL",
    "INSERT",
    "INTO",
    "VALUES",
    "UPDATE",
    "SET",
    "DELETE",
    "CREATE",
    "ALTER",
    "DROP",
    "TABLE",
    "INDEX",
    "VIEW",
    "CASE",
    "WHEN",
    "THEN",
    "ELSE",
    "END",
    "ASC",
    "DESC",
    "WITH",
    "SHOW",
    "DESCRIBE",
    "EXPLAIN",
    "BEGIN",
    "COMMIT",
    "ROLLBACK",
    "START",
    "TRANSACTION",
    "TRUNCATE",
    "REPLACE",
    "USE",
    "DATABASE",
    "SCHEMA",
    "PRIMARY",
    "KEY",
    "FOREIGN",
    "REFERENCES",
    "DEFAULT",
    "CALL",
    "GRANT",
    "REVOKE",
    "TRUE",
    "FALSE",
];

/// Byte ranges to colour. Only ASCII delimiters start a span, so every range
/// falls on a character boundary.
pub(crate) fn sql_spans(s: &str) -> Vec<(Range<usize>, Span)> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    let is_id = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$' || c >= 0x80;
    while i < b.len() {
        let c = b[i];
        if c == b'-' && b.get(i + 1) == Some(&b'-') || c == b'#' {
            let end = s[i..].find('\n').map(|n| i + n).unwrap_or(b.len());
            out.push((i..end, Span::Comment));
            i = end;
        } else if c == b'/' && b.get(i + 1) == Some(&b'*') {
            let end = s[i + 2..]
                .find("*/")
                .map(|n| i + 2 + n + 2)
                .unwrap_or(b.len());
            out.push((i..end, Span::Comment));
            i = end;
        } else if c == b'\'' || c == b'"' || c == b'`' {
            let mut j = i + 1;
            while j < b.len() {
                if b[j] == b'\\' && c != b'`' {
                    j += 2;
                    continue;
                }
                if b[j] == c {
                    if b.get(j + 1) == Some(&c) {
                        j += 2;
                        continue;
                    }
                    j += 1;
                    break;
                }
                j += 1;
            }
            let j = j.min(b.len());
            if c != b'`' {
                out.push((i..j, Span::Str));
            }
            i = j;
        } else if c.is_ascii_digit() {
            let mut j = i;
            while j < b.len() && (b[j].is_ascii_digit() || b[j] == b'.') {
                j += 1;
            }
            out.push((i..j, Span::Number));
            i = j;
        } else if is_id(c) {
            let mut j = i;
            while j < b.len() && is_id(b[j]) {
                j += 1;
            }
            let w = &s[i..j];
            if KEYWORDS.iter().any(|k| k.eq_ignore_ascii_case(w)) {
                out.push((i..j, Span::Keyword));
            } else if b.get(j) == Some(&b'(') {
                out.push((i..j, Span::Func));
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

fn span_color(s: Span, dark: bool) -> Hsla {
    let hex = |v: u32| Hsla::from(rgb(v));
    let c = match s {
        Span::Keyword => hex(0xe39a62),
        Span::Str => hex(0xa5bd8e),
        Span::Number => hex(0xd9b46a),
        Span::Comment => hex(0x6f675d),
        Span::Func => hex(0x8fb2cc),
    };
    if dark {
        c
    } else {
        hsla(c.h, c.s, (c.l * 0.62).max(0.2), 1.0)
    }
}

/// `text` as styled text with SQL colours.
pub(crate) fn highlighted(text: SharedString, dark: bool) -> StyledText {
    let spans = sql_spans(&text);
    let runs: Vec<(Range<usize>, HighlightStyle)> = spans
        .into_iter()
        .map(|(r, s)| {
            let mut st = HighlightStyle {
                color: Some(span_color(s, dark)),
                ..Default::default()
            };
            if s == Span::Comment {
                st.font_style = Some(FontStyle::Italic);
            }
            (r, st)
        })
        .collect();
    StyledText::new(text).with_highlights(runs)
}

/// First `max` characters of the statement on one line.
pub(super) fn one_line(sql: &str, max: usize) -> String {
    let mut out = String::new();
    let mut n = 0;
    for w in sql.split_whitespace() {
        if n > 0 {
            out.push(' ');
        }
        out.push_str(w);
        n += w.chars().count() + 1;
        if n >= max {
            break;
        }
    }
    out.chars().take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn spans_cover_the_obvious_tokens() {
        let s = "SELECT name, count(*) FROM t WHERE a = 'x''y' AND n > 12 -- tail";
        let spans = sql_spans(s);
        let text = |sp: Span| {
            spans
                .iter()
                .filter(|(_, k)| *k == sp)
                .map(|(r, _)| &s[r.clone()])
                .collect::<Vec<_>>()
        };
        assert_eq!(text(Span::Keyword), ["SELECT", "FROM", "WHERE", "AND"]);
        assert_eq!(text(Span::Func), ["count"]);
        assert_eq!(text(Span::Str), ["'x''y'"]);
        assert_eq!(text(Span::Number), ["12"]);
        assert_eq!(text(Span::Comment), ["-- tail"]);
        // Non-ASCII text never splits a character.
        let s = "SELECT '資料' FROM 表";
        for (r, _) in sql_spans(s) {
            assert!(s.is_char_boundary(r.start) && s.is_char_boundary(r.end));
        }
    }

    #[::core::prelude::v1::test]
    fn one_line_collapses_whitespace() {
        assert_eq!(one_line("SELECT  *\n  FROM\tt", 100), "SELECT * FROM t");
        assert_eq!(one_line("abcdef", 3), "abc");
    }
}
