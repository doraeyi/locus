//! Right-click menus of the tree's folders, tables, views and other objects.
use super::*;
use crate::ui::menu::{item, row};
use locus_core::query::types::routine;

/// A menu row's click handler that asks the shell for `ev`.
fn emit(
    me: &WeakEntity<ObjectTree>,
    ev: impl Fn() -> ObjectsEvent + 'static,
) -> impl Fn(&mut Window, &mut App) + 'static {
    let me = me.clone();
    move |_, cx| {
        let _ = me.update(cx, |_, cx| cx.emit(ev()));
    }
}

/// The object's own name: PostgreSQL lists routines with their arguments and triggers as
/// `trigger ON table`, both names quoted when they have to be.
pub(super) fn bare_name(pg: bool, kind: DbObjectKind, name: &str) -> String {
    let end = match kind {
        DbObjectKind::Function | DbObjectKind::Procedure if name.ends_with(')') => "(",
        DbObjectKind::Trigger if name.contains(" ON ") => " ON ",
        _ => return name.to_string(),
    };
    if !pg {
        return name.to_string();
    }
    match name.strip_prefix('"') {
        Some(rest) => {
            // `"a""b"(x integer)`: the closing quote is the first one not doubled.
            let mut out = String::new();
            let mut it = rest.chars().peekable();
            while let Some(c) = it.next() {
                if c == '"' && it.next_if_eq(&'"').is_none() {
                    break;
                }
                out.push(c);
            }
            out
        }
        None => name.split(end).next().unwrap_or(name).to_string(),
    }
}

/// Label of "New …" for a kind (`None` when no engine offers it).
fn new_label(kind: DbObjectKind) -> Option<String> {
    let k = match kind {
        DbObjectKind::Procedure => t!("objects.new.procedure"),
        DbObjectKind::Function => t!("objects.new.function"),
        DbObjectKind::Package => t!("objects.new.package"),
        DbObjectKind::Trigger => t!("objects.new.trigger"),
        DbObjectKind::Type => t!("objects.new.type"),
        DbObjectKind::Event => t!("objects.new.event"),
        _ => return None,
    };
    Some(k.into_owned())
}

type Menu = Box<dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;

impl ObjectTree {
    /// The engine's stored-code rules, when it has any.
    fn routine_dialect(&self, conn: &str) -> Option<locus_core::query::types::Dialect> {
        crate::routines::dialect_of(self.driver(conn)?.engine_kind())
    }

    /// Whether `kind` opens in a Source tab on this connection.
    pub(super) fn has_source(&self, conn: &str, kind: DbObjectKind) -> bool {
        self.routine_dialect(conn)
            .is_some_and(|d| routine::editable(d, kind))
    }

    /// Menu of a category folder: refresh, and "New …" for stored code.
    pub(super) fn folder_menu(
        &self,
        conn: &str,
        schema: &str,
        kind: DbObjectKind,
        me: WeakEntity<Self>,
    ) -> Menu {
        let (c, s) = (conn.to_string(), schema.to_string());
        let new = new_label(kind).zip(
            self.routine_dialect(conn)
                .and_then(|d| templates::create_template(d, kind, schema)),
        );
        Box::new(move |menu, _, _| {
            let menu = match new.clone() {
                Some((label, sql)) => {
                    let c = c.clone();
                    menu.item(item(
                        label,
                        Some("plus"),
                        emit(&me, move || ObjectsEvent::NewObject {
                            conn_id: c.clone(),
                            sql: sql.clone(),
                        }),
                    ))
                    .separator()
                }
                None => menu,
            };
            let (me, c, s) = (me.clone(), c.clone(), s.clone());
            menu.item(item(
                t!("objects.refresh_folder").to_string(),
                Some("refresh"),
                move |_, cx| {
                    let _ = me.update(cx, |t, cx| t.refresh_folder(&c, &s, kind, cx));
                },
            ))
        })
    }

    /// Menu of "Users and roles" / "Server info".
    pub(super) fn conn_folder_menu(conn: &str, info: bool, me: WeakEntity<Self>) -> Menu {
        let node = if info {
            Node::Info(conn.to_string())
        } else {
            Node::Principals(conn.to_string())
        };
        Box::new(move |menu, _, _| {
            let (me, node) = (me.clone(), node.clone());
            menu.item(item(
                t!("objects.refresh_folder").to_string(),
                Some("refresh"),
                move |_, cx| {
                    let _ = me.update(cx, |t, cx| {
                        t.load(node.clone(), cx);
                        t.rebuild();
                        cx.notify();
                    });
                },
            ))
        })
    }

    /// Menu of a routine, package, trigger, index, …
    pub(super) fn entry_menu(&self, sel: &Sel, me: WeakEntity<Self>) -> Menu {
        let source = self.has_source(&sel.conn, sel.kind);
        let pg =
            self.routine_dialect(&sel.conn) == Some(locus_core::query::types::Dialect::Postgres);
        let sel = sel.clone();
        Box::new(move |menu, _, _| {
            let (a, b) = (sel.clone(), sel.clone());
            let name = bare_name(pg, sel.kind, &sel.name);
            menu.when(source, |m| {
                m.item(item(
                    t!("routines.edit_source").to_string(),
                    Some("script"),
                    emit(&me, move || a.source_event()),
                ))
            })
            .when(sel.kind != DbObjectKind::Index, |m| {
                m.item(item(
                    t!("objects.view_ddl").to_string(),
                    Some("table-properties"),
                    emit(&me, move || b.ddl_event()),
                ))
                .separator()
            })
            .item(item(
                t!("objects.copy_name").to_string(),
                Some("copy"),
                move |_, cx| cx.write_to_clipboard(ClipboardItem::new_string(name.clone())),
            ))
        })
    }

    /// Menu of a table or view. A view has no foreign keys and takes no import.
    pub(super) fn table_menu(sel: &Sel, can_rename: bool, me: WeakEntity<Self>) -> Menu {
        let sel = sel.clone();
        let table = sel.kind != DbObjectKind::View;
        Box::new(move |menu, _, _| {
            // One event per row, each with its own copy of the names.
            let ev = |f: fn(String, String, String) -> ObjectsEvent| {
                let s = sel.clone();
                emit(&me, move || {
                    f(s.conn.clone(), s.schema.clone(), s.name.clone())
                })
            };
            let ddl = sel.clone();
            menu.item(item(
                t!("shell.pop_out").to_string(),
                Some("external-link"),
                ev(|conn_id, schema, table| ObjectsEvent::OpenTableWindow {
                    conn_id,
                    schema,
                    table,
                }),
            ))
            .item(item(
                t!("structure.open").to_string(),
                Some("table"),
                ev(|conn_id, schema, table| ObjectsEvent::ShowStructure {
                    conn_id,
                    schema,
                    table,
                }),
            ))
            .when(table, |m| {
                m.item(item(
                    t!("diagram.relations").to_string(),
                    Some("schema"),
                    ev(|conn_id, schema, table| ObjectsEvent::ShowRelations {
                        conn_id,
                        schema,
                        table,
                    }),
                ))
                .item(item(
                    t!("diagram.relations_window").to_string(),
                    Some("external-link"),
                    ev(|conn_id, schema, table| ObjectsEvent::ShowRelationsWindow {
                        conn_id,
                        schema,
                        table,
                    }),
                ))
            })
            .item(item(
                t!("objects.view_ddl").to_string(),
                Some("script"),
                emit(&me, move || ddl.ddl_event()),
            ))
            .when(table, |m| {
                m.item(item(
                    t!("imp.menu_into").to_string(),
                    Some("table"),
                    ev(|conn_id, schema, table| ObjectsEvent::ImportInto {
                        conn_id,
                        schema,
                        table: Some(table),
                    }),
                ))
            })
            .item(item(
                t!("exp2.export_table").to_string(),
                Some("download"),
                ev(|conn_id, schema, table| ObjectsEvent::ExportTable {
                    conn_id,
                    schema,
                    table,
                }),
            ))
            .when(can_rename, |m| {
                let (me, sel) = (me.clone(), sel.clone());
                m.separator().item(row(
                    t!("rename.menu").to_string(),
                    Some("pencil"),
                    Some("F2"),
                    false,
                    move |window, cx| {
                        let _ = me.update(cx, |t, cx| {
                            t.selected = Some(sel.clone());
                            t.begin_rename(window, cx);
                        });
                    },
                ))
            })
        })
    }
}
