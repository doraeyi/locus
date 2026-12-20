//! Add column (#157): a dialog on the Structure tab that builds the engine's
//! `ALTER TABLE .. ADD COLUMN` (`locus_core::query::add_column`), shows it live,
//! and sends it through the Production gate. The tab reloads when it succeeds.
use super::StructureRef;
use crate::shell::scale::*;
use crate::shell::seg::{SegItem, seg_fill};
use crate::shell::*;
use locus_core::connection::db::{
    DbError, Driver as _, ErrorKind, Outcome, QueryEvent, QueryOptions,
};
use locus_core::query::add_column::{self as ac, NewColumn, Position};
use locus_core::util::copyfmt::Dialect;
use std::cell::Cell;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pos {
    End,
    First,
    After,
}

async fn run_all(
    driver: &locus_core::connection::driver::DriverHandle,
    stmts: Vec<String>,
) -> Result<(), DbError> {
    for sql in stmts {
        let mut h = driver.query(sql, QueryOptions::default());
        while let Some(ev) = h.next().await {
            match ev {
                QueryEvent::Finished(Outcome::Failed(e)) => return Err(e),
                QueryEvent::Finished(Outcome::Cancelled) => {
                    return Err(DbError::new(ErrorKind::Internal, "cancelled"));
                }
                QueryEvent::Finished(_) => break,
                _ => {}
            }
        }
    }
    Ok(())
}

impl Locus {
    /// Opens the Add column dialog for the active Structure tab.
    pub(crate) fn open_add_column(
        &mut self,
        tab: Entity<QueryTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((r, cols)) = tab.read(cx).structure.as_ref().map(|s| {
            let cols = match &s.data {
                super::Load::Ready(d) => d.columns.iter().map(|c| c.name.clone()).collect(),
                _ => Vec::new(),
            };
            (s.r.clone(), cols)
        }) else {
            return;
        };
        let Some(driver) = self.pool.open_driver(&r.conn_id) else {
            crate::shell::toast::show(t!("error.no_connection").to_string(), cx);
            return;
        };
        let dialect = crate::results::ui::dialect_of(Some(&driver));
        let quote: Rc<dyn Fn(&str) -> String> = {
            let d = driver.clone();
            Rc::new(move |n| d.quote_identifier(n))
        };
        let name_in = cx.new(|cx| InputState::new(window, cx).placeholder("new_column"));
        let type_in = cx.new(|cx| {
            InputState::new(window, cx).default_value(match dialect {
                Dialect::Mysql => "varchar(255)",
                Dialect::Oracle => "VARCHAR2(255)",
                Dialect::Sqlite => "TEXT",
                _ => "varchar(255)",
            })
        });
        let default_in = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("add_column.default_ph").to_string())
        });
        let comment_in = cx.new(|cx| InputState::new(window, cx));
        let last = cols.last().cloned().unwrap_or_default();
        let after_in = cx.new(|cx| InputState::new(window, cx).default_value(last));
        let nullable = Rc::new(Cell::new(true));
        let pos = Rc::new(Cell::new(Pos::End));
        let first = Cell::new(true);
        let me = cx.entity().downgrade();
        window.open_pop_dialog(cx, move |dialog, window, cx| {
            let t = crate::shell::theme::tokens(cx);
            if first.replace(false) {
                name_in.read(cx).focus_handle(cx).focus(window, cx);
            }
            let v = |s: &Entity<InputState>| s.read(cx).value().to_string();
            let spec = NewColumn {
                name: v(&name_in),
                type_sql: v(&type_in),
                nullable: nullable.get(),
                default_sql: v(&default_in),
                comment: v(&comment_in),
                position: match pos.get() {
                    Pos::End => Position::End,
                    Pos::First => Position::First,
                    Pos::After => match v(&after_in).trim() {
                        "" => Position::End,
                        x => Position::After(x.to_string()),
                    },
                },
            };
            let built = ac::statements(dialect, &r.schema, &r.table, &spec, &*quote);
            let preview = match &built {
                Ok(s) => s
                    .iter()
                    .map(|s| format!("{s};"))
                    .collect::<Vec<_>>()
                    .join("\n"),
                Err(ac::Invalid::NoName) => t!("add_column.need_name").into_owned(),
                Err(ac::Invalid::NoType) => t!("add_column.need_type").into_owned(),
            };
            let label = |s: String| div().text_size(px(TX_SM)).text_color(t.tx2).child(s);
            let field = |l: String, id: &'static str, st: &Entity<InputState>| {
                v_flex()
                    .gap(px(S3))
                    .child(label(l))
                    .child(Input::new(st).id(id).px(px(S5)))
            };
            let mut body = v_flex()
                .gap(px(S5))
                .child(
                    h_flex()
                        .id("ac-row-name")
                        .test_support()
                        .gap(px(S5))
                        .child(
                            field(t!("add_column.name").into_owned(), "ac-name", &name_in).flex_1(),
                        )
                        .child(
                            field(t!("add_column.type").into_owned(), "ac-type", &type_in).flex_1(),
                        ),
                )
                .child(field(
                    t!("add_column.default").into_owned(),
                    "ac-default",
                    &default_in,
                ))
                .child({
                    let n = nullable.clone();
                    // In a row so the checkbox (and its focus ring) hugs its label.
                    h_flex().child(
                        gpui_kit::component::checkbox::Checkbox::new("ac-nullable")
                            .label(t!("add_column.nullable").to_string())
                            .checked(nullable.get())
                            .on_click(move |c: &bool, _, cx| {
                                n.set(*c);
                                cx.refresh_windows();
                            }),
                    )
                });
            if ac::supports_comment(dialect) {
                body = body.child(field(
                    t!("add_column.comment").into_owned(),
                    "ac-comment",
                    &comment_in,
                ));
            }
            if ac::supports_position(dialect) {
                let mut segs = Vec::new();
                for (i, (p, l)) in [
                    (Pos::End, t!("add_column.pos_end")),
                    (Pos::First, t!("add_column.pos_first")),
                    (Pos::After, t!("add_column.pos_after")),
                ]
                .into_iter()
                .enumerate()
                {
                    let cell = pos.clone();
                    segs.push(SegItem::new(
                        SharedString::from(format!("ac-pos-{i}")),
                        l.into_owned(),
                        pos.get() == p,
                        Rc::new(move |_, _, cx| {
                            cell.set(p);
                            cx.refresh_windows();
                        }),
                    ));
                }
                let mut row = v_flex()
                    .gap(px(S3))
                    .child(label(t!("add_column.position").into_owned()))
                    .child(seg_fill(segs, cx));
                if pos.get() == Pos::After {
                    row = row.child(Input::new(&after_in).id("ac-after").px(px(S5)));
                }
                body = body.child(row);
            }
            body = body.child(
                v_flex().gap(px(S3)).child(label("SQL".into())).child(
                    div()
                        .id("ac-preview")
                        .test_support()
                        .px(px(S5))
                        .py(px(S4))
                        .rounded(px(R_MD))
                        .border_1()
                        .border_color(t.ln)
                        .bg(t.hv)
                        .text_size(px(12.))
                        .font_family(cx.theme().mono_font_family.clone())
                        .text_color(if built.is_ok() { t.tx1 } else { t.tx4 })
                        .whitespace_normal()
                        .child(preview),
                ),
            );
            let go = built.ok();
            let (me, r, tab) = (me.clone(), r.clone(), tab.clone());
            dialog
                .title(t!("add_column.title", table = r.table.clone()).to_string())
                .w(px(W_DLG_M))
                .child(
                    body.child(
                        h_flex()
                            .gap(px(S4))
                            .items_center()
                            .child(div().flex_1())
                            .child(
                                btn::secondary("ac-cancel")
                                    .label(t!("common.cancel").to_string())
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                btn::primary("ac-ok")
                                    .label(t!("add_column.apply").to_string())
                                    .disabled(go.is_none())
                                    .on_click(move |_, window, cx| {
                                        let Some(stmts) = go.clone() else { return };
                                        window.close_dialog(cx);
                                        let (r, tab) = (r.clone(), tab.clone());
                                        let _ = me.update(cx, |this, cx| {
                                            this.gate_add_column(r, tab, stmts, window, cx)
                                        });
                                    }),
                            ),
                    ),
                )
        });
    }

    fn gate_add_column(
        &mut self,
        r: StructureRef,
        tab: Entity<QueryTab>,
        stmts: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(conn) = self.conns.iter().find(|c| c.id == r.conn_id).cloned() else {
            return;
        };
        let preview = stmts.join(";\n");
        let classified = Self::classify_run(&preview);
        let go: crate::prod::Cont = Rc::new(move |wb, window, cx| {
            wb.run_add_column(r.clone(), tab.clone(), stmts.clone(), window, cx)
        });
        self.gate(
            crate::prod::Gated {
                tab: None,
                conn,
                classified,
                preview,
                go,
            },
            window,
            cx,
        );
    }

    fn run_add_column(
        &mut self,
        r: StructureRef,
        tab: Entity<QueryTab>,
        stmts: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(driver) = self.pool.open_driver(&r.conn_id) else {
            crate::shell::toast::show(t!("error.no_connection").to_string(), cx);
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let res = run_all(&driver, stmts).await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.after_run(&r.conn_id, cx);
                match res {
                    Ok(()) => {
                        crate::shell::toast::show(t!("add_column.done").to_string(), cx);
                        this.load_structure(tab, true, window, cx);
                    }
                    Err(e) => crate::shell::toast::show(
                        t!("add_column.failed", msg = e.message).to_string(),
                        cx,
                    ),
                }
            });
        })
        .detach();
    }
}
