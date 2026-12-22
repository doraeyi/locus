//! A joined result in a real (headless) window: the lock on read-only columns and the link
//! button that opens the row's source table.
use super::{EditTarget, ResultGrid};
use crate::shell::ui_inspect::{assert_clean, dump_to_file};
use crate::shell::ui_tests::{frame, in_window, open};
use gpui_kit::component::table::{DataTable, TableState};
use gpui_kit::test::TestQueryExt as _;
use gpui_kit::{
    AppContext as _, Bounds, Context, Entity, IntoElement, Modifiers, MouseMoveEvent,
    ParentElement as _, Pixels, PlatformInput, Render, Styled as _, TestAppContext, Window, div,
    px,
};
use locus_core::connection::db::{BatchBuilder, ColumnMeta};
use std::rc::Rc;

struct GridView {
    table: Entity<TableState<ResultGrid>>,
}

impl Render for GridView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .child(DataTable::new(&self.table).bordered(false))
    }
}

fn target(table: &str, cols: &[usize], key: usize, names: &[&str]) -> EditTarget {
    let mut quoted_columns = vec![String::new(); 5];
    for (&c, n) in cols.iter().zip(names) {
        quoted_columns[c] = format!("`{n}`");
    }
    EditTarget {
        schema: "shop".into(),
        table: table.into(),
        cols: cols.to_vec(),
        key: vec![key],
        key_names: vec!["id".into()],
        quoted_table: format!("`shop`.`{table}`"),
        quoted_columns,
        insert_defaults: String::new(),
    }
}

/// `SELECT o.id, o.total, c.id, c.name, o.total * 2 FROM orders o JOIN customers c ...`
fn joined_grid() -> ResultGrid {
    let mut g = ResultGrid::new();
    g.reset(
        ["order_id", "total", "customer_id", "name", "double_total"]
            .map(|n| ColumnMeta {
                name: n.into(),
                type_name: "INT".into(),
                nullable: None,
                origin: None,
            })
            .to_vec(),
    );
    let mut b = BatchBuilder::new(5);
    for row in [
        ["1", "10", "7", "Ann", "20"],
        ["2", "20", "7", "Ann", "40"],
        ["3", "30", "8", "Bob", "60"],
    ] {
        for v in row {
            b.push(Some(v.as_bytes()));
        }
        b.end_row();
    }
    g.push(b.finish());
    g.targets = vec![
        target("orders", &[0, 1], 0, &["id", "total"]),
        target("customers", &[2, 3], 2, &["id", "name"]),
    ];
    g.writable = true;
    g.joined = true;
    g.src_ctx = Some((
        Rc::new(|n: &str| format!("`{n}`")),
        locus_core::util::copyfmt::Dialect::Mysql,
    ));
    g.col_reasons = vec![
        None,
        None,
        None,
        None,
        Some("a column is an expression, not a table column.".into()),
    ];
    g.read_only_reason = g.col_reasons[4].clone();
    g
}

/// Bounds and visibility of the element whose own id is `id`.
fn find(w: &Window, id: &str) -> (Bounds<Pixels>, bool) {
    w.elements()
        .into_iter()
        .find(|e| e.path().last().is_some_and(|p| p.to_string() == id))
        .map(|e| (e.bounds(), e.visible()))
        .unwrap_or_else(|| panic!("no element {id}"))
}

fn has(w: &Window, id: &str) -> bool {
    w.elements()
        .iter()
        .any(|e| e.path().last().is_some_and(|p| p.to_string() == id))
}

#[gpui_kit::test]
fn a_joined_grid_locks_read_only_columns_and_links_each_table(cx: &mut TestAppContext) {
    let (h, view) = open(cx, 900., 260., |window, cx| {
        let table = cx.new(|cx| {
            TableState::new(joined_grid(), window, cx)
                .cell_selectable(true)
                .row_header(false)
                .row_selectable(false)
        });
        cx.new(|_| GridView { table })
    });
    for _ in 0..3 {
        frame(cx, h);
    }
    in_window(cx, h, |w, _| {
        dump_to_file(w, "join-grid");
        // Only the expression column carries a lock; the editable ones do not.
        assert!(has(w, "th-lock-4"), "lock on the expression column");
        for c in 0..4 {
            assert!(!has(w, &format!("th-lock-{c}")), "no lock on column {c}");
        }
        assert_clean(w, "join grid");
    });
    // The link button shows under the pointer: a click on it opens the row's table.
    let (r, c) = (1, 3);
    cx.update(|cx| {
        let g = view.read(cx).table.read(cx).delegate();
        let l = g.link_cell(r, c).expect("link on a customers column");
        assert_eq!(l.sql, "SELECT * FROM `shop`.`customers` WHERE `id` = 7");
        let l = g.link_cell(0, 0).expect("link on an orders column");
        assert_eq!(l.sql, "SELECT * FROM `shop`.`orders` WHERE `id` = 1");
        // An expression column has no table: no link.
        assert!(g.link_cell(0, 4).is_none());
    });
    // Every column of both tables has a link button (hidden until hover); the expression column has none.
    in_window(cx, h, |w, _| {
        for c in 0..4 {
            assert!(has(w, &format!("fk-link-{c}")), "link on column {c}");
        }
        assert!(!has(w, "fk-link-4"), "no link on the expression column");
    });
    let cell_box = in_window(cx, h, |w, _| find(w, "table-cell-1:3").0);
    in_window(cx, h, |window, cx| {
        window.dispatch_event(
            PlatformInput::MouseMove(MouseMoveEvent {
                position: cell_box.center(),
                pressed_button: None,
                modifiers: Modifiers::default(),
            }),
            cx,
        );
    });
    for _ in 0..2 {
        frame(cx, h);
    }
    in_window(cx, h, |w, _| {
        let (link, shown) = find(w, &format!("fk-link-{}", 4096 + 3));
        assert!(shown, "link shows while the pointer is on the cell");
        // Inside the cell, at its right edge.
        let cell = find(w, "table-cell-1:3").0;
        assert!(link.right() <= cell.right() && link.left() >= cell.left());
        assert!(
            (link.right() - cell.right()).abs() <= px(12.),
            "{link:?} {cell:?}"
        );
        dump_to_file(w, "join-grid-hover");
    });
}
