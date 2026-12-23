//! T-SQL scripts: the `GO` batches, and which statement of a batch gave a result.
//!
//! The server answers a batch with result sets and row counts only: `SET`, `PRINT` or DDL
//! give nothing, and nothing says which statement an answer is of. [`BatchLabels`] works it
//! out from the text, and names the whole batch where the text alone does not tell.

use crate::sql::go_line;
use std::ops::Range;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Word,
    /// `@name`.
    Var,
    Punct(u8),
    /// String, quoted name, number.
    Other,
}

struct Token {
    start: usize,
    end: usize,
    kind: Kind,
}

/// The tokens of `sql` without blanks and comments. T-SQL rules: no backslash escapes,
/// block comments nest.
fn lex(sql: &str) -> Vec<Token> {
    let b = sql.as_bytes();
    let n = b.len();
    let word =
        |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'$' | b'#' | b'@') || c >= 0x80;
    let mut out = Vec::new();
    let mut i = 0;
    while i < n {
        let start = i;
        let c = b[i];
        let kind = match c {
            _ if c.is_ascii_whitespace() => {
                i += 1;
                continue;
            }
            b'-' if b.get(i + 1) == Some(&b'-') => {
                i = sql[i..].find('\n').map_or(n, |p| i + p);
                continue;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let mut depth = 0;
                while i < n {
                    match (b[i], b.get(i + 1)) {
                        (b'/', Some(b'*')) => (depth, i) = (depth + 1, i + 2),
                        (b'*', Some(b'/')) => (depth, i) = (depth - 1, i + 2),
                        _ => i += 1,
                    }
                    if depth == 0 {
                        break;
                    }
                }
                continue;
            }
            b'\'' | b'"' | b'[' => {
                let close = if c == b'[' { b']' } else { c };
                i += 1;
                while i < n {
                    if b[i] != close {
                        i += 1;
                    } else if b.get(i + 1) == Some(&close) {
                        i += 2;
                    } else {
                        break;
                    }
                }
                i = (i + 1).min(n);
                Kind::Other
            }
            _ if word(c) => {
                while i < n && word(b[i]) {
                    i += 1;
                }
                match c {
                    b'@' => Kind::Var,
                    _ if c.is_ascii_digit() => Kind::Other,
                    _ => Kind::Word,
                }
            }
            _ => {
                i += 1;
                Kind::Punct(c)
            }
        };
        out.push(Token {
            start,
            end: i,
            kind,
        });
    }
    out
}

/// The batches of a script, as `GO` lines separate them, each with the number of times it
/// runs (`GO 5`). Blank ones are left out. The sidecar's `SplitBatches` does the same.
pub fn batches(sql: &str) -> Vec<(Range<usize>, usize)> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut push = |r: Range<usize>, times| {
        if !sql[r.clone()].trim().is_empty() {
            out.push((r, times));
        }
    };
    for t in lex(sql) {
        if t.start < start || t.kind != Kind::Word {
            continue;
        }
        if let Some((times, len)) = go_line(sql, t.start) {
            push(start..t.start, times);
            start = (t.start + len + 1).min(sql.len());
        }
    }
    push(start..sql.len(), 1);
    out
}

/// What an answer of the server is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gave {
    Rows,
    Count,
}

/// What a statement answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Answer {
    One(Gave),
    Nothing,
    /// The text does not tell (`EXEC`, `IF`, `WHILE`, ...).
    Unknown,
}

/// Names the statement behind each answer of one batch, in the order they come.
#[derive(Debug)]
pub struct BatchLabels {
    text: String,
    stmts: Vec<(Range<usize>, Answer)>,
    /// First statement that has not answered.
    at: usize,
    /// An answer did not fit: from here on only the whole batch is named.
    lost: bool,
}

impl BatchLabels {
    pub fn new(text: &str) -> Self {
        Self {
            text: text.to_string(),
            stmts: statements(text),
            at: 0,
            lost: false,
        }
    }

    /// The text of the whole batch.
    pub fn whole(&self) -> String {
        self.text.trim().trim_end_matches(';').to_string()
    }

    /// The statement that gave the next answer, or the whole batch.
    pub fn next(&mut self, gave: Gave) -> String {
        if !self.lost {
            for i in self.at..self.stmts.len() {
                let (r, answer) = &self.stmts[i];
                match answer {
                    Answer::Nothing => {}
                    Answer::One(g) if *g == gave => {
                        self.at = i + 1;
                        return self.text[r.clone()].to_string();
                    }
                    _ => break,
                }
            }
        }
        self.lost = true;
        match self.stmts.as_slice() {
            [(r, _)] => self.text[r.clone()].to_string(),
            _ => self.whole(),
        }
    }

    /// The statement an error names with the `(line N)` at the end of its message, or the
    /// whole batch. No line means the first one; `(proc, line N)` counts within `proc`.
    pub fn failed(&self, message: &str) -> String {
        let place = message
            .strip_suffix(')')
            .and_then(|m| m.rsplit_once('('))
            .map(|(_, p)| p);
        let line = match place {
            Some(p) => match p.strip_prefix("line ") {
                Some(n) => n.parse().ok(),
                None if p.contains(", line ") => None,
                None => Some(1),
            },
            None => Some(1),
        };
        let found = line.and_then(|line: usize| {
            let line_of = |i: usize| 1 + self.text[..i].matches('\n').count();
            let last = self
                .stmts
                .iter()
                .rposition(|(r, _)| line_of(r.start) <= line)?;
            // Two statements on that line: either may be meant.
            let from = line_of(self.stmts[last].0.start);
            let alone = last == 0 || line_of(self.stmts[last - 1].0.end) < from;
            alone.then(|| self.text[self.stmts[last].0.clone()].to_string())
        });
        found.unwrap_or_else(|| self.whole())
    }
}

/// Words that start a statement wherever they stand outside parentheses, unless the
/// statement they are in takes them itself (see [`statements`]).
const STARTS: [&str; 27] = [
    "SELECT",
    "INSERT",
    "UPDATE",
    "DELETE",
    "MERGE",
    "WITH",
    "SET",
    "DECLARE",
    "PRINT",
    "RAISERROR",
    "EXEC",
    "EXECUTE",
    "CREATE",
    "ALTER",
    "DROP",
    "TRUNCATE",
    "USE",
    "GRANT",
    "REVOKE",
    "DENY",
    "BEGIN",
    "COMMIT",
    "ROLLBACK",
    "IF",
    "WHILE",
    "RETURN",
    "WAITFOR",
];

/// The statements of a batch and what each answers. T-SQL needs no `;` between them.
fn statements(text: &str) -> Vec<(Range<usize>, Answer)> {
    let toks = lex(text);
    let up = |i: usize| -> String {
        match toks.get(i) {
            Some(t) if t.kind == Kind::Word => text[t.start..t.end].to_ascii_uppercase(),
            _ => String::new(),
        }
    };
    let mut out: Vec<(Range<usize>, Answer)> = Vec::new();
    // `SET NOCOUNT ON`: from there on nothing is counted.
    let mut quiet = false;
    let mut i = 0;
    while i < toks.len() {
        if toks[i].kind == Kind::Punct(b';') {
            i += 1;
            continue;
        }
        let first = i;
        let head = up(i);
        let mut verb = head.clone();
        let mut depth = 0usize;
        let mut answer = None;
        // INSERT: its VALUES came, so a SELECT is the next statement. UPDATE: its SET came.
        let mut filled = false;
        let mut output = false;
        i += 1;
        // Stored code takes all that is left of the batch.
        if holds_code(&head, &up(i), &up(i + 1), &up(i + 2)) {
            answer = Some(Answer::Nothing);
            i = toks.len();
        }
        while i < toks.len() {
            match toks[i].kind {
                Kind::Punct(b'(') => depth += 1,
                Kind::Punct(b')') => depth = depth.saturating_sub(1),
                Kind::Punct(b';') if depth == 0 => break,
                Kind::Word if depth == 0 => {
                    let w = up(i);
                    match (verb.as_str(), w.as_str()) {
                        // The statement a CTE is for.
                        ("WITH", "SELECT" | "INSERT" | "UPDATE" | "DELETE" | "MERGE") => verb = w,
                        ("SELECT", "INTO") => answer = Some(Answer::One(Gave::Count)),
                        ("SELECT", "SELECT")
                            if matches!(
                                up(i - 1).as_str(),
                                "UNION" | "ALL" | "EXCEPT" | "INTERSECT"
                            ) => {}
                        ("INSERT", "VALUES") => filled = true,
                        ("INSERT", "SELECT" | "WITH") if !filled => {
                            filled = true;
                            // What follows is a query of its own (UNION, ...).
                            verb = "INSERT SELECT".into();
                        }
                        ("INSERT SELECT", "SELECT")
                            if matches!(
                                up(i - 1).as_str(),
                                "UNION" | "ALL" | "EXCEPT" | "INTERSECT"
                            ) => {}
                        ("INSERT", "EXEC" | "EXECUTE") if !filled => {
                            answer = Some(Answer::Unknown);
                            filled = true;
                        }
                        ("UPDATE", "SET") if !filled => filled = true,
                        ("INSERT" | "UPDATE" | "DELETE", "OUTPUT") => output = true,
                        // `FROM t WITH (NOLOCK)`.
                        (_, "WITH")
                            if toks.get(i + 1).is_some_and(|t| t.kind == Kind::Punct(b'(')) => {}
                        // `INNER MERGE JOIN`.
                        (_, "MERGE") if up(i + 1) == "JOIN" => {}
                        // `ALTER TABLE .. DROP COLUMN`, `ON DELETE SET NULL`, `WITH CHECK ADD`.
                        ("ALTER" | "CREATE", "DROP" | "ALTER")
                            if matches!(up(i + 1).as_str(), "COLUMN" | "CONSTRAINT") => {}
                        ("ALTER" | "CREATE", "UPDATE" | "DELETE") if up(i - 1) == "ON" => {}
                        ("ALTER" | "CREATE", "SET")
                            if matches!(up(i + 1).as_str(), "NULL" | "DEFAULT") => {}
                        ("ALTER", "WITH") if matches!(up(i + 1).as_str(), "CHECK" | "NOCHECK") => {}
                        ("DECLARE", "CURSOR") => answer = Some(Answer::Unknown),
                        ("DECLARE", _) if answer.is_some() => {}
                        (
                            "SELECT" | "INSERT" | "INSERT SELECT" | "UPDATE" | "DELETE" | "SET"
                            | "DECLARE" | "PRINT" | "RAISERROR" | "USE" | "CREATE" | "ALTER"
                            | "DROP" | "TRUNCATE" | "BEGIN" | "SAVE" | "COMMIT" | "ROLLBACK"
                            | "WAITFOR",
                            _,
                        ) if transaction_or_plain(&verb, &up(first + 1))
                            && STARTS.contains(&w.as_str()) =>
                        {
                            break;
                        }
                        // Any other statement: what it takes and what comes after it look alike.
                        _ if STARTS.contains(&w.as_str()) => answer = Some(Answer::Unknown),
                        _ => {}
                    }
                }
                _ => {}
            }
            i += 1;
        }
        let nothing_if = |c: bool| if c { Answer::Nothing } else { Answer::Unknown };
        let given = answer.unwrap_or_else(|| match verb.as_str() {
            _ if output => Answer::Unknown,
            "SELECT" if assigns(&toks[first..i]) => Answer::Nothing,
            "SELECT" => Answer::One(Gave::Rows),
            "UPDATE" if up(first + 1) == "STATISTICS" => Answer::Nothing,
            "INSERT" | "INSERT SELECT" | "UPDATE" | "DELETE" => Answer::One(Gave::Count),
            "SET" | "DECLARE" | "PRINT" | "RAISERROR" | "USE" | "TRUNCATE" | "COMMIT"
            | "ROLLBACK" | "SAVE" | "WAITFOR" => Answer::Nothing,
            "BEGIN" => nothing_if(matches!(up(first + 1).as_str(), "TRAN" | "TRANSACTION")),
            "CREATE" | "ALTER" | "DROP" => nothing_if(matches!(
                up(first + 1).as_str(),
                "TABLE"
                    | "INDEX"
                    | "UNIQUE"
                    | "CLUSTERED"
                    | "NONCLUSTERED"
                    | "SCHEMA"
                    | "SEQUENCE"
                    | "VIEW"
                    | "PROCEDURE"
                    | "PROC"
                    | "FUNCTION"
                    | "TRIGGER"
                    | "TYPE"
                    | "SYNONYM"
            )),
            _ => Answer::Unknown,
        });
        if head == "SET" && up(first + 1) == "NOCOUNT" {
            quiet = up(first + 2) == "ON";
        }
        let given = match given {
            Answer::One(Gave::Count) if quiet => Answer::Nothing,
            a => a,
        };
        out.push((toks[first].start..toks[i - 1].end, given));
    }
    out
}

/// `BEGIN TRAN` is a statement like the others, `BEGIN .. END` holds some.
fn transaction_or_plain(verb: &str, next: &str) -> bool {
    verb != "BEGIN" || matches!(next, "TRAN" | "TRANSACTION")
}

/// The words after `CREATE [OR ALTER]` or `ALTER` name stored code.
fn holds_code(head: &str, a: &str, b: &str, c: &str) -> bool {
    let what = if a == "OR" && b == "ALTER" { c } else { a };
    matches!(head, "CREATE" | "ALTER")
        && matches!(what, "VIEW" | "PROC" | "PROCEDURE" | "FUNCTION" | "TRIGGER")
}

/// `SELECT @a = ..`: sets variables and returns no rows.
fn assigns(select: &[Token]) -> bool {
    select
        .windows(2)
        .skip(1)
        .take(5) // `TOP (1)` may come first
        .any(|w| w[0].kind == Kind::Var && w[1].kind == Kind::Punct(b'='))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn split(sql: &str) -> Vec<(&str, usize)> {
        batches(sql)
            .into_iter()
            .map(|(r, n)| (&sql[r], n))
            .collect()
    }

    fn stmts(sql: &str) -> Vec<&str> {
        statements(sql).into_iter().map(|(r, _)| &sql[r]).collect()
    }

    #[test]
    fn go_lines_separate_batches() {
        assert_eq!(
            split("SELECT 1\nGO\n\nGO\nSELECT '\nGO\n'\n  go 3 ;\n/* /* */\nGO\n*/ SELECT 2"),
            [
                ("SELECT 1\n", 1),
                ("SELECT '\nGO\n'\n  ", 3),
                ("/* /* */\nGO\n*/ SELECT 2", 1)
            ]
        );
        assert_eq!(split("GO\nSELECT 1\nGO"), [("SELECT 1\n", 1)]);
        assert_eq!(split("SELECT go FROM t"), [("SELECT go FROM t", 1)]);
        assert_eq!(split("\nGO\n"), []);
        assert_eq!(split("SELECT 'C:\\'\nGO\nSELECT 2").len(), 2);
    }

    #[test]
    fn statements_need_no_semicolon() {
        assert_eq!(
            stmts(
                "DECLARE @x int = 1\nSET @x = 2 SELECT @x, (SELECT 1)\nUNION ALL SELECT 3;;\nINSERT INTO t (a) VALUES (1)\nSELECT * FROM t WITH (NOLOCK)\n-- c\nUPDATE t SET a = 1 DELETE t"
            ),
            [
                "DECLARE @x int = 1",
                "SET @x = 2",
                "SELECT @x, (SELECT 1)\nUNION ALL SELECT 3",
                "INSERT INTO t (a) VALUES (1)",
                "SELECT * FROM t WITH (NOLOCK)",
                "UPDATE t SET a = 1",
                "DELETE t"
            ]
        );
        assert_eq!(
            stmts("INSERT t SELECT 1 UNION SELECT 2 SELECT 3"),
            ["INSERT t SELECT 1 UNION SELECT 2", "SELECT 3"]
        );
        let cte = "WITH c AS (SELECT 1 a) SELECT * FROM c";
        assert_eq!(stmts(&format!("{cte}; {cte}")), [cte, cte]);
    }

    #[test]
    fn definitions_end_where_the_next_statement_starts() {
        let all = [
            "CREATE TABLE t (a int DEFAULT 1, FOREIGN KEY (a) REFERENCES u ON DELETE CASCADE)",
            "CREATE INDEX i ON t (a)",
            "ALTER TABLE t WITH CHECK ADD CONSTRAINT k FOREIGN KEY (a) REFERENCES u ON DELETE SET NULL ON UPDATE CASCADE",
            "ALTER TABLE t DROP COLUMN b",
            "ALTER TABLE t ALTER COLUMN a bigint",
            "UPDATE t SET a = 1",
            "DROP TABLE t",
            "BEGIN TRAN",
            "DELETE t",
            "ROLLBACK",
            "CREATE OR ALTER PROC p AS SELECT 1; DELETE t",
        ];
        assert_eq!(stmts(&all.join("\n")), all);
    }

    #[test]
    fn silent_statements_are_skipped() {
        let mut l = BatchLabels::new(
            "SET DATEFIRST 1;\nCREATE TABLE #t (a int);\nINSERT #t VALUES (1);\nPRINT 'x';\nSELECT * FROM #t;\nDROP TABLE #t",
        );
        assert_eq!(l.next(Gave::Count), "INSERT #t VALUES (1)");
        assert_eq!(l.next(Gave::Rows), "SELECT * FROM #t");
        let mut l = BatchLabels::new("SET NOCOUNT ON; DELETE t; SELECT 1");
        assert_eq!(l.next(Gave::Rows), "SELECT 1");
        let mut l = BatchLabels::new("SELECT @a = 1; SELECT 2 INTO #x; SELECT 3");
        assert_eq!(l.next(Gave::Count), "SELECT 2 INTO #x");
        assert_eq!(l.next(Gave::Rows), "SELECT 3");
    }

    #[test]
    fn the_whole_batch_is_named_when_the_text_does_not_tell() {
        let sql = "SELECT 1;\nEXEC p;\nSELECT 2;";
        let mut l = BatchLabels::new(sql);
        assert_eq!(l.next(Gave::Rows), "SELECT 1");
        for _ in 0..3 {
            assert_eq!(l.next(Gave::Rows), "SELECT 1;\nEXEC p;\nSELECT 2");
        }
        // Nothing in the batch answers.
        let mut l = BatchLabels::new("SET DATEFIRST 1\nPRINT 'x'");
        assert_eq!(l.next(Gave::Count), "SET DATEFIRST 1\nPRINT 'x'");
        // One statement: its own text, whatever it gives.
        let mut l = BatchLabels::new("\nEXEC p;\n");
        assert_eq!(l.next(Gave::Rows), "EXEC p");
        assert_eq!(l.next(Gave::Count), "EXEC p");
        for sql in [
            "IF 1 = 1 SELECT 1 ELSE SELECT 2",
            "MERGE t USING s ON 1 = 1 WHEN MATCHED THEN UPDATE SET a = 1 WHEN NOT MATCHED THEN INSERT VALUES (1);",
            "DECLARE c CURSOR FOR SELECT 1",
            "GRANT SELECT ON t TO u",
        ] {
            let s = statements(sql);
            assert_eq!((s.len(), s[0].1), (1, Answer::Unknown), "{sql}");
        }
    }

    #[test]
    fn an_error_names_the_statement_at_its_line() {
        let l = BatchLabels::new("SELECT 1;\nSELECT\n a\nFROM t;\nSELECT 2; SELECT 3");
        assert_eq!(l.failed("bad (line 3)"), "SELECT\n a\nFROM t");
        assert_eq!(l.failed("bad"), "SELECT 1");
        let all = l.whole();
        assert_eq!(l.failed("bad (line 5)"), all);
        assert_eq!(l.failed("bad (dbo.p, line 1)"), all);
        assert_eq!(l.failed("bad f(x)"), "SELECT 1");
    }
}
