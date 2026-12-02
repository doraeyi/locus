use super::*;

use locus_core::query::types::ObjectSlice;

fn obj(n: &str, kind: ObjectKind) -> SchemaObject {
    SchemaObject {
        name: n.into(),
        kind,
    }
}

/// An Oracle-like cache: current schema APPS, schemas APPS / APPLSYS, the names
/// of APPS starting with `F` already fetched (complete).
fn provider() -> SqlCompletions {
    let mut slices = PrefixSlices::default();
    slices.insert(
        "f",
        ObjectSlice {
            objects: vec![
                obj("FND_USER", ObjectKind::Synonym),
                obj("FND_V", ObjectKind::View),
                obj("FOO", ObjectKind::Table),
            ],
            complete: true,
        },
    );
    let c = ConnCache {
        schemas: Some(vec!["APPLSYS".into(), "APPS".into()]),
        current: Some(Some("APPS".into())),
        slices: HashMap::from([("APPS".to_string(), slices)]),
        ..Default::default()
    };
    SqlCompletions {
        cache: Arc::new(Mutex::new(HashMap::from([("c".to_string(), c)]))),
        target: Arc::default(),
    }
}

fn ask(qualifier: Option<&str>, prefix: &str, stmt: &str) -> Ask {
    Ask {
        qualifier: qualifier.map(str::to_string),
        quoted: false,
        prefix: prefix.into(),
        stmt: stmt.into(),
        before: format!("{stmt}{prefix}"),
        fold: Fold::Upper,
        by_prefix: true,
    }
}

fn labels(items: &[CompletionItem]) -> Vec<&str> {
    items.iter().map(|i| i.label.as_str()).collect()
}

#[::core::prelude::v1::test]
fn lowercase_schema_qualifier_finds_the_upper_case_schema() {
    let p = provider();
    let (items, needs) = p.answer("c", &ask(Some("apps"), "fnd", ""));
    assert_eq!(labels(&items), ["FND_USER", "FND_V"]);
    assert!(needs.is_empty(), "{needs:?}");
    // A synonym is a table-like item that says what it is.
    assert_eq!(items[0].detail.as_deref(), Some("SYNONYM"));
    assert_eq!(items[0].kind, Some(CompletionItemKind::CLASS));
    assert_eq!(items[1].kind, Some(CompletionItemKind::INTERFACE));
}

#[::core::prelude::v1::test]
fn an_uncached_prefix_is_asked_for_by_the_folded_schema() {
    let p = provider();
    let (items, needs) = p.answer("c", &ask(Some("applsys"), "fnd_", ""));
    assert!(items.is_empty());
    assert_eq!(needs, [Need::Prefixed("APPLSYS".into(), "fnd_".into())]);
}

#[::core::prelude::v1::test]
fn schema_list_is_fetched_before_a_qualifier_is_judged() {
    let p = SqlCompletions {
        cache: Arc::default(),
        target: Arc::default(),
    };
    let (_, needs) = p.answer("c", &ask(Some("apps"), "", ""));
    assert_eq!(needs, [Need::Current, Need::Schemas]);
}

#[::core::prelude::v1::test]
fn alias_columns_use_the_folded_table_and_try_the_typed_one() {
    let p = provider();
    let (_, needs) = p.answer("c", &ask(Some("u"), "", "select * from fnd_user u where "));
    assert_eq!(
        needs,
        [Need::Columns(
            "APPS".into(),
            "FND_USER".into(),
            Some("fnd_user".into())
        )]
    );
    let (_, needs) = p.answer(
        "c",
        &ask(Some("u"), "", "select * from applsys.fnd_user u where "),
    );
    assert_eq!(
        needs,
        [Need::Columns(
            "APPLSYS".into(),
            "FND_USER".into(),
            Some("fnd_user".into())
        )]
    );
}

#[::core::prelude::v1::test]
fn a_table_name_that_is_not_a_schema_lists_its_columns() {
    let p = provider();
    let (_, needs) = p.answer("c", &ask(Some("fnd_user"), "", ""));
    assert_eq!(
        needs,
        [Need::Columns(
            "APPS".into(),
            "FND_USER".into(),
            Some("fnd_user".into())
        )]
    );
}

#[::core::prelude::v1::test]
fn cached_columns_answer_without_another_fetch() {
    let p = provider();
    p.cache.lock().get_mut("c").unwrap().columns.insert(
        ("APPS".into(), "FND_USER".into()),
        vec![ColumnInfo {
            name: "USER_NAME".into(),
            type_name: "VARCHAR2(100)".into(),
            nullable: false,
            primary_key: false,
        }],
    );
    let (items, needs) = p.answer(
        "c",
        &ask(Some("u"), "us", "select * from fnd_user u where "),
    );
    assert_eq!(labels(&items), ["USER_NAME"]);
    assert!(needs.is_empty());
}

#[::core::prelude::v1::test]
fn whole_schema_servers_keep_their_list() {
    let p = provider();
    {
        let mut g = p.cache.lock();
        let c = g.get_mut("c").unwrap();
        c.objects.insert(
            "APPS".into(),
            vec![
                obj("Orders", ObjectKind::Table),
                obj("Items", ObjectKind::Table),
            ],
        );
    }
    let mut a = ask(Some("apps"), "or", "");
    a.by_prefix = false;
    let (items, needs) = p.answer("c", &a);
    assert_eq!(labels(&items), ["Orders"]);
    assert!(needs.is_empty());
    let mut a = ask(Some("apps"), "", "");
    a.by_prefix = false;
    a.fold = Fold::Keep;
    assert_eq!(labels(&p.answer("c", &a).0), ["Orders", "Items"]);
}

#[::core::prelude::v1::test]
fn a_typed_prefix_keeps_the_matching_schema_in_a_long_list() {
    let p = provider();
    {
        let mut g = p.cache.lock();
        let c = g.get_mut("c").unwrap();
        c.schemas.as_mut().unwrap().push("MSI".into());
        let mut s = PrefixSlices::default();
        s.insert(
            "ms",
            ObjectSlice {
                objects: (0..300)
                    .map(|n| obj(&format!("MS_T{n:03}"), ObjectKind::Table))
                    .collect(),
                complete: true,
            },
        );
        c.slices.insert("APPS".into(), s);
    }
    let (items, needs) = p.answer("c", &ask(None, "ms", "select * from "));
    assert!(needs.is_empty(), "{needs:?}");
    assert_eq!(items.len(), 200);
    assert_eq!(items[0].label, "MSI");
    assert_eq!(items[0].kind, Some(CompletionItemKind::MODULE));
}
