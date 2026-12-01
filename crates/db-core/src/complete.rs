//! Pure helpers for autocomplete that depend on the SQL dialect, not on a
//! connection: how unquoted names fold, how a typed prefix becomes a `LIKE`
//! pattern, and how prefix-limited name lists are reused while the user keeps
//! typing.

use crate::SchemaObject;

/// How a server folds an unquoted identifier before it looks the name up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Fold {
    /// Oracle: `apps` is `APPS`.
    Upper,
    /// PostgreSQL: `Apps` is `apps`.
    Lower,
    /// MySQL / SQL Server / SQLite: names are matched as written (the
    /// comparison itself is case-insensitive or depends on the server).
    #[default]
    Keep,
}

impl Fold {
    /// The rule of a driver, by the name the sidecar / driver reports.
    pub fn of_driver(driver: &str) -> Fold {
        match driver {
            "oracle" => Fold::Upper,
            "postgres" | "postgresql" => Fold::Lower,
            _ => Fold::Keep,
        }
    }
}

/// `name` the way the server reads it when it is not quoted.
pub fn fold_ident(fold: Fold, name: &str) -> String {
    match fold {
        Fold::Upper => name.to_uppercase(),
        Fold::Lower => name.to_lowercase(),
        Fold::Keep => name.to_string(),
    }
}

/// The name to look up for an identifier the user typed.
///
/// A quoted identifier is exact. An unquoted one is folded by the dialect;
/// when the folded form is not among the `known` names but one of them
/// matches ignoring case, that one wins (so `apps.` finds `APPS` on a server
/// that keeps names as written, and a lowercase `"fnd"` schema is still found).
pub fn resolve_ident(fold: Fold, typed: &str, quoted: bool, known: &[String]) -> String {
    if quoted {
        return typed.to_string();
    }
    let folded = fold_ident(fold, typed);
    if known.contains(&folded) {
        return folded;
    }
    let lower = typed.to_lowercase();
    known
        .iter()
        .find(|k| k.to_lowercase() == lower)
        .cloned()
        .unwrap_or(folded)
}

/// `LIKE` pattern for names starting with `prefix` (`ESCAPE '\'`): the
/// characters `%`, `_` and `\` in the prefix are literal.
pub fn like_prefix(prefix: &str) -> String {
    let mut p = String::with_capacity(prefix.len() + 1);
    for c in prefix.chars() {
        if matches!(c, '%' | '_' | '\\') {
            p.push('\\');
        }
        p.push(c);
    }
    p.push('%');
    p
}

/// One answer of `Catalog::objects_by_prefix`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ObjectSlice {
    /// Objects whose name starts with the prefix asked for, sorted by name.
    pub objects: Vec<SchemaObject>,
    /// All such objects are here (the server's row limit was not hit), so a
    /// longer prefix can be answered by filtering `objects`.
    pub complete: bool,
}

impl ObjectSlice {
    /// The slice for `prefix` out of a whole schema listing, at most `cap` rows.
    pub fn from_all(mut all: Vec<SchemaObject>, prefix: &str, cap: usize) -> ObjectSlice {
        let p = prefix.to_lowercase();
        all.retain(|o| starts_with_ci(&o.name, &p));
        let complete = all.len() <= cap;
        all.truncate(cap);
        ObjectSlice {
            objects: all,
            complete,
        }
    }
}

/// Slices already fetched for one schema, keyed by the prefix they answer.
#[derive(Clone, Debug, Default)]
pub struct PrefixSlices {
    slices: Vec<(String, ObjectSlice)>,
}

fn starts_with_ci(name: &str, lowercase_prefix: &str) -> bool {
    lowercase_prefix.is_empty() || name.to_lowercase().starts_with(lowercase_prefix)
}

impl PrefixSlices {
    /// The objects for `prefix` if an earlier fetch answers it: the same
    /// prefix, or a shorter one whose result was complete (filtered here).
    /// `None` means the server has to be asked.
    pub fn lookup(&self, prefix: &str) -> Option<Vec<SchemaObject>> {
        let p = prefix.to_lowercase();
        self.slices.iter().find_map(|(k, s)| {
            if !p.starts_with(k.as_str()) || !(s.complete || *k == p) {
                return None;
            }
            Some(
                s.objects
                    .iter()
                    .filter(|o| starts_with_ci(&o.name, &p))
                    .cloned()
                    .collect(),
            )
        })
    }

    /// Remembers the answer for `prefix`. An answer the stored slices already
    /// give is dropped; a complete one replaces the longer prefixes it covers.
    pub fn insert(&mut self, prefix: &str, slice: ObjectSlice) {
        let p = prefix.to_lowercase();
        if self.lookup(&p).is_some() {
            return;
        }
        if slice.complete {
            self.slices.retain(|(k, _)| !k.starts_with(&p));
        }
        self.slices.push((p, slice));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ObjectKind;

    fn obj(n: &str) -> SchemaObject {
        SchemaObject {
            name: n.into(),
            kind: ObjectKind::Table,
        }
    }
    fn names(v: &[SchemaObject]) -> Vec<&str> {
        v.iter().map(|o| o.name.as_str()).collect()
    }

    #[test]
    fn fold_by_dialect() {
        assert_eq!(Fold::of_driver("oracle"), Fold::Upper);
        assert_eq!(Fold::of_driver("postgres"), Fold::Lower);
        assert_eq!(Fold::of_driver("mysql"), Fold::Keep);
        assert_eq!(Fold::of_driver("mssql"), Fold::Keep);
        assert_eq!(Fold::of_driver("sqlite"), Fold::Keep);
        assert_eq!(fold_ident(Fold::Upper, "fnd_User"), "FND_USER");
        assert_eq!(fold_ident(Fold::Lower, "Public"), "public");
        assert_eq!(fold_ident(Fold::Keep, "Orders"), "Orders");
    }

    #[test]
    fn typed_names_resolve_to_the_known_one() {
        let known = vec!["APPS".to_string(), "Mixed".to_string(), "mixed".to_string()];
        assert_eq!(resolve_ident(Fold::Upper, "apps", false, &known), "APPS");
        assert_eq!(
            resolve_ident(Fold::Upper, "applsys", false, &known),
            "APPLSYS"
        );
        // Quoted: exact, never folded.
        assert_eq!(resolve_ident(Fold::Upper, "apps", true, &known), "apps");
        // Folded form is unknown but a case-insensitive match exists.
        let pg = vec!["Sales".to_string()];
        assert_eq!(resolve_ident(Fold::Lower, "sales", false, &pg), "Sales");
        // Both spellings exist: the folded one wins.
        assert_eq!(resolve_ident(Fold::Lower, "MIXED", false, &known), "mixed");
        // MySQL-like: matched as written, then ignoring case.
        let my = vec!["Shop".to_string()];
        assert_eq!(resolve_ident(Fold::Keep, "shop", false, &my), "Shop");
        assert_eq!(resolve_ident(Fold::Keep, "other", false, &my), "other");
    }

    #[test]
    fn like_prefix_escapes_wildcards() {
        assert_eq!(like_prefix("FND_"), "FND\\_%");
        assert_eq!(like_prefix("A%B"), "A\\%B%");
        assert_eq!(like_prefix("a\\b"), "a\\\\b%");
        assert_eq!(like_prefix(""), "%");
    }

    #[test]
    fn longer_prefix_filters_a_complete_slice_locally() {
        let mut s = PrefixSlices::default();
        assert!(s.lookup("f").is_none());
        s.insert(
            "f",
            ObjectSlice {
                objects: vec![obj("FND_USER"), obj("FND_USER_RESP"), obj("FOO")],
                complete: true,
            },
        );
        assert_eq!(
            names(&s.lookup("f").unwrap()),
            ["FND_USER", "FND_USER_RESP", "FOO"]
        );
        assert_eq!(
            names(&s.lookup("FND_u").unwrap()),
            ["FND_USER", "FND_USER_RESP"]
        );
        assert_eq!(s.lookup("fx").unwrap().len(), 0);
        // A shorter prefix is not answered by a longer one.
        assert!(s.lookup("").is_none());
    }

    #[test]
    fn truncated_slice_answers_only_its_own_prefix() {
        let mut s = PrefixSlices::default();
        s.insert(
            "f",
            ObjectSlice {
                objects: vec![obj("FA"), obj("FB")],
                complete: false,
            },
        );
        assert_eq!(names(&s.lookup("F").unwrap()), ["FA", "FB"]);
        assert!(s.lookup("fa").is_none(), "the cut-off rows may hide FAx");
        // The longer prefix is fetched and kept next to it.
        s.insert(
            "fa",
            ObjectSlice {
                objects: vec![obj("FAX")],
                complete: true,
            },
        );
        assert_eq!(names(&s.lookup("fa").unwrap()), ["FAX"]);
        assert_eq!(names(&s.lookup("fax").unwrap()), ["FAX"]);
        assert_eq!(names(&s.lookup("f").unwrap()), ["FA", "FB"]);
    }

    #[test]
    fn complete_slice_replaces_the_ones_it_covers() {
        let mut s = PrefixSlices::default();
        s.insert(
            "fa",
            ObjectSlice {
                objects: vec![obj("FAX")],
                complete: false,
            },
        );
        s.insert(
            "f",
            ObjectSlice {
                objects: vec![obj("FAX"), obj("FB")],
                complete: true,
            },
        );
        assert_eq!(s.slices.len(), 1);
        // A slice already covered is not stored again.
        s.insert(
            "fb",
            ObjectSlice {
                objects: vec![obj("FB")],
                complete: true,
            },
        );
        assert_eq!(s.slices.len(), 1);
    }
}
