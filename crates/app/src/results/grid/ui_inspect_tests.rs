//! The result grid in the real window, headless (`cargo test -p app ui_inspect`): row selection,
//! the right edge of the table, editing and the popup of multi-line values.
use super::valuepop::EditInput;
use super::{EditTarget, ResultGrid};
use crate::shell::Locus;
use crate::shell::ui_inspect::{bounds, dump_to_file};
use crate::shell::ui_tests::{frame, in_window, locus, sqlite};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::table::TableState;
use gpui_kit::test::{ClickOptions, TestWindowExt as _};
use gpui_kit::{AnyWindowHandle, Bounds, Entity, Modifiers, Pixels, TestAppContext, point, px};
use locus_core::connection::db::{BatchBuilder, ColumnMeta};
use locus_core::connection::store::Env;

type Table = Entity<TableState<ResultGrid>>;

fn columns(n: usize) -> Vec<ColumnMeta> {
    (0..n)
        .map(|i| ColumnMeta {
            name: format!("column_{i}"),
            type_name: "TEXT".into(),
            nullable: None,
            origin: None,
        })
        .collect()
}

/// A query tab whose result has `cols` columns and the rows `cell(row, col)` returns
/// (`None` = NULL), in a window `w` px wide.
fn open_with(
    cx: &mut TestAppContext,
    w: f32,
    cols: usize,
    rows: usize,
    cell: impl Fn(usize, usize) -> Option<String>,
) -> (AnyWindowHandle, Entity<Locus>, Table) {
    let (h, view) = locus(
        cx,
        w,
        vec![sqlite("d1", "demo", Env::Dev)],
        &["d1"],
        Some("d1"),
    );
    let table = in_window(cx, h, |window, cx| {
        let tab = view.read(cx).active_tab(cx);
        tab.update(cx, |t, cx| t.test_push_columns(columns(cols), window, cx));
        let table = tab.read(cx).current_table().unwrap().clone();
        table.update(cx, |t, cx| {
            let mut b = BatchBuilder::new(cols);
            for r in 0..rows {
                for c in 0..cols {
                    b.push(cell(r, c).as_deref().map(str::as_bytes));
                }
                b.end_row();
            }
            t.delegate_mut().push(b.finish());
            t.refresh(cx);
        });
        table
    });
    frame(cx, h);
    frame(cx, h);
    (h, view, table)
}

fn open_grid(
    cx: &mut TestAppContext,
    w: f32,
    cols: usize,
    rows: usize,
) -> (AnyWindowHandle, Entity<Locus>, Table) {
    open_with(cx, w, cols, rows, |r, c| Some(format!("value {r}-{c}")))
}

/// Scrolls the grid fully to the right and renders.
fn scroll_to_the_right_end(cx: &mut TestAppContext, h: AnyWindowHandle, table: &Table) {
    in_window(cx, h, |_, cx| {
        let hs = &table.read(cx).horizontal_scroll_handle;
        let max = hs.max_offset();
        hs.set_offset(point(-max.x, px(0.)));
    });
    frame(cx, h);
    frame(cx, h);
}

fn cell_bounds(w: &gpui_kit::Window, r: usize, c: usize) -> Option<Bounds<Pixels>> {
    w.try_find(format!("table-cell-{r}:{c}"))
        .map(|e| e.bounds())
}

/// Scrolled fully right, the last column ends inside the grid and clear of the vertical
/// scrollbar, which floats over the grid's right edge.
fn assert_right_edge_visible(cx: &mut TestAppContext, h: AnyWindowHandle, cols: usize, what: &str) {
    in_window(cx, h, |w, _| {
        let grid = bounds(w, "table");
        let last =
            cell_bounds(w, 0, cols - 1).unwrap_or_else(|| panic!("{what}: last column not drawn"));
        let track = Scrollbar::width();
        assert!(
            last.right() <= grid.right() - track + px(0.5),
            "{what}: last column ends at {:?}, the scrollbar track starts at {:?}",
            last.right(),
            grid.right() - track
        );
        assert!(
            last.left() >= grid.left(),
            "{what}: last column starts left of the grid ({:?} < {:?})",
            last.left(),
            grid.left()
        );
        assert!(
            last.right() >= grid.right() - track - px(super::GUTTER_W + 2.),
            "{what}: scrolled fully right, the last column stops {:?} short of the track",
            grid.right() - track - last.right()
        );
    });
}

/// Many columns, scrolled fully right: the last column's right edge is inside the visible grid and
/// not under the vertical scrollbar. Before, the gap after the last column was 12 px and the
/// scrollbar track 16 px, so the track covered the last column's right border and its last pixels.
#[gpui_kit::test]
fn ui_inspect_grid_last_column_is_not_under_the_scrollbar(cx: &mut TestAppContext) {
    let (h, _view, table) = open_grid(cx, 1300., 30, 40);
    scroll_to_the_right_end(cx, h, &table);
    in_window(cx, h, |w, _| {
        dump_to_file(w, "grid-scrolled-right");
    });
    assert_right_edge_visible(cx, h, 30, "1300 px window");
    // Resize the window (the sidebar opening or closing changes the grid's width the same way).
    for wpx in [1700., 900., 1100.] {
        cx.simulate_window_resize(h, gpui_kit::size(px(wpx), px(800.)));
        frame(cx, h);
        frame(cx, h);
        scroll_to_the_right_end(cx, h, &table);
        assert_right_edge_visible(cx, h, 30, &format!("{wpx} px window"));
    }
}

/// With the sidebar hidden (the pop-out viewer windows have none) the grid is wider; same rule.
#[gpui_kit::test]
fn ui_inspect_grid_right_edge_without_sidebar(cx: &mut TestAppContext) {
    let (h, view, table) = open_grid(cx, 1300., 30, 40);
    in_window(cx, h, |_, cx| {
        view.update(cx, |l, cx| {
            l.set_sidebar_mode(crate::shell::SidebarMode::Hidden, cx)
        });
    });
    for _ in 0..4 {
        frame(cx, h);
    }
    scroll_to_the_right_end(cx, h, &table);
    assert_right_edge_visible(cx, h, 30, "sidebar hidden");
}

/// Scrolls the grid fully right by dragging the horizontal scrollbar's thumb to the end of its
/// track, as a user does (the wheel is `scroll_to_the_right_end`).
fn drag_to_the_right_end(cx: &mut TestAppContext, h: AnyWindowHandle, table: &Table) {
    in_window(cx, h, |_, cx| {
        table
            .read(cx)
            .horizontal_scroll_handle
            .set_offset(point(px(0.), px(0.)));
    });
    frame(cx, h);
    frame(cx, h);
    let (from, to) = in_window(cx, h, |w, _| {
        let g = bounds(w, "table");
        let y = g.bottom() - Scrollbar::width() / 2.;
        (point(g.left() + px(20.), y), point(g.right() - px(1.), y))
    });
    in_window(cx, h, |w, cx| w.drag(from, to, cx));
    frame(cx, h);
    frame(cx, h);
}

/// The grid and its last column stay left of the right panel (of the rail when none is open):
/// nothing of the table is drawn under it. With `exact` (scrolled by dragging the scrollbar) the
/// last column also reaches the scrollbar track: dragging used to stop the row-number gutter's
/// width short, leaving the end of the last column under the panel.
fn assert_left_of_the_right_panel(
    cx: &mut TestAppContext,
    h: AnyWindowHandle,
    cols: usize,
    panel_open: bool,
    exact: bool,
    what: &str,
) {
    in_window(cx, h, |w, _| {
        let grid = bounds(w, "table");
        let last =
            cell_bounds(w, 0, cols - 1).unwrap_or_else(|| panic!("{what}: last column not drawn"));
        let edge = if panel_open {
            bounds(w, "right-panel").left()
        } else {
            bounds(w, "rail").left()
        };
        assert!(
            grid.right() <= edge + px(0.5),
            "{what}: the grid ends at {:?}, under the panel that starts at {edge:?}",
            grid.right()
        );
        assert!(
            last.right() <= edge - Scrollbar::width() + px(0.5),
            "{what}: the last column ends at {:?}, the panel (and the scrollbar before it) at {edge:?}",
            last.right()
        );
        assert!(
            !exact || last.right() >= edge - Scrollbar::width() - px(2.),
            "{what}: scrolled fully right, the last column stops {:?} short of the scrollbar track",
            edge - Scrollbar::width() - last.right()
        );
    });
}

/// Scrolls right with the wheel and by dragging, then checks both against the panel.
fn assert_both_ways_left_of_the_right_panel(
    cx: &mut TestAppContext,
    h: AnyWindowHandle,
    table: &Table,
    cols: usize,
    panel_open: bool,
    what: &str,
) {
    scroll_to_the_right_end(cx, h, table);
    assert_left_of_the_right_panel(cx, h, cols, panel_open, false, &format!("{what}, wheel"));
    drag_to_the_right_end(cx, h, table);
    assert_left_of_the_right_panel(cx, h, cols, panel_open, true, &format!("{what}, drag"));
}

/// The right panel opening, resizing and closing never lets it cover the grid's right edge,
/// however the grid is scrolled to it.
#[gpui_kit::test]
fn ui_inspect_grid_right_edge_stays_left_of_the_right_panel(cx: &mut TestAppContext) {
    use locus_core::workspace::spaces::RightPanel;
    // Column widths like a real result (300 px), so the grid has a lot to scroll.
    let (h, view, table) = open_with(cx, 1300., 30, 40, |r, c| {
        Some(format!("cell value number {c} in row {r}"))
    });
    let set_panel = |cx: &mut TestAppContext, p: Option<RightPanel>, width: f32| {
        in_window(cx, h, |_, cx| {
            view.update(cx, |l, cx| {
                l.right_width = width;
                l.set_right_panel(p, cx)
            })
        });
        for _ in 0..3 {
            frame(cx, h);
        }
    };
    set_panel(cx, None, 300.);
    assert_both_ways_left_of_the_right_panel(cx, h, &table, 30, false, "rail only");
    for p in [RightPanel::Schema, RightPanel::Git] {
        for width in [320., 200., 640.] {
            set_panel(cx, Some(p), width);
            in_window(cx, h, |w, _| {
                dump_to_file(w, "grid-right-panel");
            });
            let what = format!("{p:?} panel, {width} px");
            assert_both_ways_left_of_the_right_panel(cx, h, &table, 30, true, &what);
        }
        set_panel(cx, None, 300.);
        let what = format!("{p:?} closed again");
        assert_both_ways_left_of_the_right_panel(cx, h, &table, 30, false, &what);
    }
    // A narrow window with the panel open.
    set_panel(cx, Some(RightPanel::Schema), 320.);
    cx.simulate_window_resize(h, gpui_kit::size(px(900.), px(800.)));
    frame(cx, h);
    frame(cx, h);
    assert_both_ways_left_of_the_right_panel(cx, h, &table, 30, true, "900 px window");
}

/// Few columns: the grid ends at the panel, and a result
/// that fits gets no sideways scrolling with or without the panel.
#[gpui_kit::test]
fn ui_inspect_grid_fills_only_the_space_left_of_the_right_panel(cx: &mut TestAppContext) {
    use locus_core::workspace::spaces::RightPanel;
    for cols in [3usize, 8, 14] {
        let (h, view, table) = open_grid(cx, 1300., cols, 10);
        for (p, width) in [
            (Some(RightPanel::Schema), 300.),
            (Some(RightPanel::Git), 500.),
            (None, 300.),
        ] {
            in_window(cx, h, |_, cx| {
                view.update(cx, |l, cx| {
                    l.right_width = width;
                    l.set_right_panel(p, cx)
                })
            });
            for _ in 0..3 {
                frame(cx, h);
            }
            let what = format!("{cols} columns, {p:?}");
            scroll_to_the_right_end(cx, h, &table);
            assert_left_of_the_right_panel(cx, h, cols, p.is_some(), false, &what);
            if cols == 3 && width <= 300. {
                let max = in_window(cx, h, |_, cx| {
                    table.read(cx).horizontal_scroll_handle.max_offset().x
                });
                assert_eq!(max, px(0.), "{what}: fits, yet the grid scrolls sideways");
            }
        }
    }
}

fn picked(cx: &mut TestAppContext, table: &Table, rows: usize) -> Vec<usize> {
    cx.update(|cx| {
        let g = table.read(cx).delegate();
        (0..rows).filter(|r| g.row_selected(*r)).collect()
    })
}

fn cell_frame(cx: &mut TestAppContext, table: &Table) -> Option<(usize, usize)> {
    cx.update(|cx| table.read(cx).selected_cell())
}

/// A picked row and the cell frame are never shown together, in either direction, for one row or many.
#[gpui_kit::test]
fn ui_inspect_picking_a_row_drops_the_cell_frame(cx: &mut TestAppContext) {
    let (h, _view, table) = open_grid(cx, 1300., 6, 20);
    in_window(cx, h, |w, cx| w.click("table-cell-2:1".to_string(), cx));
    frame(cx, h);
    assert_eq!(cell_frame(cx, &table), Some((2, 1)), "cell is active");
    assert_eq!(picked(cx, &table, 20), Vec::<usize>::new());

    // Row number: the old frame goes, only the row shows.
    in_window(cx, h, |w, cx| w.click(("gutter", 4usize), cx));
    frame(cx, h);
    assert_eq!(cell_frame(cx, &table), None, "cell frame dropped");
    assert_eq!(picked(cx, &table, 20), vec![4]);

    // Several rows (Shift+click on a later row number).
    in_window(cx, h, |w, cx| {
        w.click_with_options(
            ("gutter", 6usize),
            ClickOptions::new().with_modifiers(Modifiers::shift()),
            cx,
        )
    });
    frame(cx, h);
    assert_eq!(picked(cx, &table, 20), vec![4, 5, 6]);
    assert_eq!(cell_frame(cx, &table), None);

    // A cell again: the press drops the rows. The bar above the grid ("3 rows selected") goes with
    // them, the rows move up, and the release lands on another cell, so the cell is chosen by the
    // next click.
    in_window(cx, h, |w, cx| w.click("table-cell-1:3".to_string(), cx));
    frame(cx, h);
    assert_eq!(picked(cx, &table, 20), Vec::<usize>::new());
    assert_eq!(cell_frame(cx, &table), None);
    in_window(cx, h, |w, cx| w.click("table-cell-1:3".to_string(), cx));
    frame(cx, h);
    assert_eq!(cell_frame(cx, &table), Some((1, 3)));
    assert_eq!(picked(cx, &table, 20), Vec::<usize>::new());

    // Rows, then a cell chosen with the keys: the same.
    in_window(cx, h, |w, cx| w.click(("gutter", 8usize), cx));
    frame(cx, h);
    assert_eq!(picked(cx, &table, 20), vec![8]);
    in_window(cx, h, |_, cx| {
        table.update(cx, |t, cx| t.set_selected_cell(9, 0, cx))
    });
    frame(cx, h);
    assert_eq!(cell_frame(cx, &table), Some((9, 0)));
    assert_eq!(picked(cx, &table, 20), Vec::<usize>::new());

    // Ctrl+click adds a row: still no cell frame.
    in_window(cx, h, |w, cx| w.click(("gutter", 2usize), cx));
    in_window(cx, h, |w, cx| {
        w.click_with_options(
            ("gutter", 5usize),
            ClickOptions::new().with_modifiers(Modifiers::control()),
            cx,
        )
    });
    frame(cx, h);
    assert_eq!(picked(cx, &table, 20), vec![2, 5]);
    assert_eq!(cell_frame(cx, &table), None);
}

// ---- editing a value with a line break -------------------------------------------------------

fn make_editable(cx: &mut TestAppContext, table: &Table, cols: usize) {
    cx.update(|cx| {
        table.update(cx, |t, _| {
            let g = t.delegate_mut();
            g.targets = vec![EditTarget {
                schema: "main".into(),
                table: "t".into(),
                cols: (0..cols).collect(),
                key: vec![0],
                key_names: vec!["column_0".into()],
                quoted_table: "\"t\"".into(),
                insert_defaults: String::new(),
                quoted_columns: (0..cols).map(|c| format!("\"column_{c}\"")).collect(),
            }];
            g.writable = true;
        })
    });
}

/// The rows of `edit_grid`: LF, CRLF, one line, empty, NULL.
fn edit_cell(r: usize, c: usize) -> Option<String> {
    if c == 0 {
        return Some(format!("{r}"));
    }
    match r {
        0 => Some("first\nsecond\nthird".into()),
        1 => Some("first\r\nsecond\r\n".into()),
        2 => Some("one line".into()),
        3 => Some(String::new()),
        4 => None,
        _ => Some(format!("v{r}")),
    }
}

fn edit_grid(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Locus>, Table) {
    let (h, view, table) = open_with(cx, 1300., 3, 6, edit_cell);
    make_editable(cx, &table, 3);
    (h, view, table)
}

fn start_edit(cx: &mut TestAppContext, h: AnyWindowHandle, table: &Table, r: usize, c: usize) {
    in_window(cx, h, |window, cx| {
        table.update(cx, |t, cx| t.delegate_mut().start_edit(r, c, window, cx))
    });
    frame(cx, h);
}

fn staged(cx: &mut TestAppContext, table: &Table) -> usize {
    cx.update(|cx| table.read(cx).delegate().staged.count())
}

fn value(cx: &mut TestAppContext, table: &Table, r: usize, c: usize) -> Option<String> {
    cx.update(|cx| table.read(cx).delegate().value(r, c))
}

/// Opening a value in the editor and leaving it, or cancelling, changes nothing: the cell is not
/// marked modified, nothing is staged, and the value is untouched. Rows: LF, CRLF, one line, empty, NULL.
#[gpui_kit::test]
fn ui_inspect_leaving_an_edit_unchanged_stages_nothing(cx: &mut TestAppContext) {
    let (h, _view, table) = edit_grid(cx);
    for leave in ["commit", "cancel"] {
        for r in 0..5 {
            let before = value(cx, &table, r, 1);
            assert_eq!(before, edit_cell(r, 1), "row {r} as fetched");
            start_edit(cx, h, &table, r, 1);
            assert!(cx.update(|cx| table.read(cx).delegate().is_editing()));
            // The one-line editor would drop the line breaks (the cause of the false "modified").
            let multi = cx.update(|cx| {
                matches!(
                    table.read(cx).delegate().editing.as_ref().map(|e| &e.input),
                    Some(EditInput::Text(_))
                )
            });
            assert_eq!(
                multi,
                r < 2,
                "row {r}: multi-line editor only for line breaks"
            );
            in_window(cx, h, |_, cx| {
                table.update(cx, |t, cx| match leave {
                    "commit" => t.delegate_mut().commit_edit(cx),
                    _ => {
                        t.delegate_mut().cancel_edit(cx);
                    }
                })
            });
            frame(cx, h);
            assert_eq!(staged(cx, &table), 0, "{leave} of row {r} staged an edit");
            assert_eq!(value(cx, &table, r, 1), before, "{leave} changed row {r}");
            assert!(!cx.update(|cx| table.read(cx).delegate().is_editing()));
        }
    }
}

fn type_into_popup(cx: &mut TestAppContext, h: AnyWindowHandle, table: &Table, text: &str) {
    in_window(cx, h, |window, cx| {
        let state = match &table.read(cx).delegate().editing.as_ref().unwrap().input {
            EditInput::Text(s) => s.clone(),
            _ => panic!("the multi-line editor is not open"),
        };
        state.update(cx, |s, cx| s.set_value(text.to_string(), window, cx));
    });
    frame(cx, h);
}

/// Changing the text does stage it, with the line endings the value had.
#[gpui_kit::test]
fn ui_inspect_a_real_change_to_a_multiline_value_is_staged(cx: &mut TestAppContext) {
    let (h, _view, table) = edit_grid(cx);
    start_edit(cx, h, &table, 0, 1);
    type_into_popup(cx, h, &table, "first\nSECOND\nthird");
    in_window(cx, h, |_, cx| {
        table.update(cx, |t, cx| t.delegate_mut().commit_edit(cx))
    });
    assert_eq!(staged(cx, &table), 1);
    assert_eq!(
        value(cx, &table, 0, 1).as_deref(),
        Some("first\nSECOND\nthird")
    );
    // Changed back to the original: no edit is left.
    start_edit(cx, h, &table, 0, 1);
    type_into_popup(cx, h, &table, "first\nsecond\nthird");
    in_window(cx, h, |_, cx| {
        table.update(cx, |t, cx| t.delegate_mut().commit_edit(cx))
    });
    assert_eq!(staged(cx, &table), 0, "back to the original value");

    // CRLF text stays CRLF.
    start_edit(cx, h, &table, 1, 1);
    type_into_popup(cx, h, &table, "first\nsecond\nand more\n");
    in_window(cx, h, |_, cx| {
        table.update(cx, |t, cx| t.delegate_mut().commit_edit(cx))
    });
    assert_eq!(
        value(cx, &table, 1, 1).as_deref(),
        Some("first\r\nsecond\r\nand more\r\n")
    );
}

// ---- the popup --------------------------------------------------------------------------------

fn icon_id(r: usize, c: usize) -> (&'static str, usize) {
    ("vp-icon", r * 4096 + c)
}

fn popup_grid(cx: &mut TestAppContext, editable: bool) -> (AnyWindowHandle, Entity<Locus>, Table) {
    let (h, view, table) = open_with(cx, 1300., 3, 6, edit_cell);
    if editable {
        make_editable(cx, &table, 3);
    }
    (h, view, table)
}

fn popup_open(cx: &mut TestAppContext, table: &Table, r: usize, c: usize) -> bool {
    cx.update(|cx| table.read(cx).delegate().popup_open(r, c))
}

/// Only values with a line break get the icon: 14 px, inside the cell's right edge, vertically
/// centred, and the text of the cell does not move for it.
#[gpui_kit::test]
fn ui_inspect_multiline_cells_have_an_icon_and_single_line_cells_do_not(cx: &mut TestAppContext) {
    let (h, _view, _table) = popup_grid(cx, false);
    in_window(cx, h, |w, _| {
        dump_to_file(w, "grid-multiline-cell");
        for r in [0, 1] {
            let cell = cell_bounds(w, r, 1).unwrap();
            let icon = w.find(icon_id(r, 1)).bounds();
            assert_eq!(icon.size.width, px(14.), "row {r} icon width");
            assert_eq!(icon.size.height, px(14.), "row {r} icon height");
            assert!(
                icon.right() <= cell.right() && icon.right() >= cell.right() - px(16.),
                "row {r}: icon at the right edge of the cell: {icon:?} in {cell:?}"
            );
            let (cy, iy) = (cell.center().y, icon.center().y);
            assert!(
                (cy - iy).abs() <= px(1.),
                "row {r}: icon centred {iy:?} vs {cy:?}"
            );
        }
        for r in [2, 3, 4, 5] {
            assert!(
                w.try_find(icon_id(r, 1)).is_none(),
                "row {r} has no line break and no icon"
            );
        }
        // The text keeps the place of a single-line value's text: from the cell's padding to its
        // right edge, the icon floats over it.
        let pad = gpui_kit::component::Size::default().table_cell_padding();
        for r in [0, 1] {
            let cell = cell_bounds(w, r, 1).unwrap();
            let text = w.find(("vp-text", r * 4096 + 1)).bounds();
            assert!(
                (text.left() - (cell.left() + pad.left)).abs() <= px(0.5),
                "row {r}: text starts at {:?}, a single-line value at {:?}",
                text.left(),
                cell.left() + pad.left
            );
            assert!(
                (text.center().y - cell.center().y).abs() <= px(1.),
                "row {r}: text box {text:?} centred in {cell:?}"
            );
        }
    });
}

/// The icon opens a popover under the cell: 360-560 px wide, at most 320 px high, a header with the
/// column name and a Copy button (and Edit when editable); Esc closes it; so does a click outside.
#[gpui_kit::test]
fn ui_inspect_value_popup_opens_from_the_icon_and_closes(cx: &mut TestAppContext) {
    for editable in [false, true] {
        let (h, _view, table) = popup_grid(cx, editable);
        cx.update(|cx| cx.bind_keys(crate::shell::keymap::defaults(cx)));
        in_window(cx, h, |w, cx| {
            assert!(w.try_find("value-popup").is_none());
            w.click(icon_id(0, 1), cx);
        });
        frame(cx, h);
        in_window(cx, h, |w, _| {
            let name = if editable {
                "value-popup-editable"
            } else {
                "value-popup"
            };
            dump_to_file(w, name);
            let pop = w.find("value-popup").bounds();
            let cell = cell_bounds(w, 0, 1).unwrap();
            assert!(
                pop.size.width >= px(360.) && pop.size.width <= px(560.),
                "width {:?}",
                pop.size.width
            );
            assert!(pop.size.height <= px(320.), "height {:?}", pop.size.height);
            assert!(
                (pop.left() - cell.left()).abs() <= px(1.),
                "popup hangs from the cell's left edge: {pop:?} / {cell:?}"
            );
            assert!(
                pop.top() >= cell.bottom() - px(1.) && pop.top() <= cell.bottom() + px(4.),
                "popup right under the cell: {pop:?} / {cell:?}"
            );
            let copy = w.find("vp-copy").bounds();
            assert_eq!(copy.size.height, px(24.), "compact Copy button");
            assert_eq!(
                w.try_find("vp-edit").is_some(),
                editable,
                "Edit only when editable"
            );
            let header = w.find("vp-header").bounds();
            assert!(
                (copy.center().y - header.center().y).abs() <= px(0.5),
                "Copy centred in the header"
            );
            assert!(copy.right() <= header.right() && copy.left() >= header.left());
        });
        assert!(popup_open(cx, &table, 0, 1));
        // Esc, as the keyboard sends it.
        in_window(cx, h, |w, cx| w.press("escape", cx));
        frame(cx, h);
        assert!(!popup_open(cx, &table, 0, 1), "Esc closes");
        in_window(cx, h, |w, _| assert!(w.try_find("value-popup").is_none()));

        // Open again; a click outside closes it.
        in_window(cx, h, |w, cx| w.click(icon_id(1, 1), cx));
        frame(cx, h);
        in_window(cx, h, |w, _| assert!(w.try_find("value-popup").is_some()));
        in_window(cx, h, |w, cx| w.click("table-cell-3:0".to_string(), cx));
        frame(cx, h);
        in_window(cx, h, |w, _| {
            assert!(w.try_find("value-popup").is_none(), "outside click closes")
        });
        // The icon toggles.
        in_window(cx, h, |w, cx| w.click(icon_id(0, 1), cx));
        frame(cx, h);
        in_window(cx, h, |w, cx| w.click(icon_id(0, 1), cx));
        frame(cx, h);
        in_window(cx, h, |w, _| {
            assert!(w.try_find("value-popup").is_none(), "icon toggles")
        });
    }
}

/// Shift+Enter on the active cell opens the popup; on a single-line cell it does nothing.
#[gpui_kit::test]
fn ui_inspect_shift_enter_opens_the_popup(cx: &mut TestAppContext) {
    let (h, _view, table) = popup_grid(cx, false);
    cx.update(|cx| cx.bind_keys(crate::shell::keymap::defaults(cx)));
    in_window(cx, h, |w, cx| w.click("table-cell-0:2".to_string(), cx));
    frame(cx, h);
    in_window(cx, h, |w, cx| w.press("shift-enter", cx));
    frame(cx, h);
    assert!(popup_open(cx, &table, 0, 2), "Shift+Enter");
    in_window(cx, h, |w, cx| w.press("escape", cx));
    frame(cx, h);
    in_window(cx, h, |w, cx| w.click("table-cell-2:2".to_string(), cx));
    in_window(cx, h, |w, cx| w.press("shift-enter", cx));
    frame(cx, h);
    assert!(
        !popup_open(cx, &table, 2, 2),
        "a one-line value has no popup"
    );
}

/// The popup's Edit button starts the multi-line editor in the popup; cancelling it stages nothing,
/// saving a change stages it.
#[gpui_kit::test]
fn ui_inspect_popup_edit_button_starts_the_multiline_editor(cx: &mut TestAppContext) {
    let (h, _view, table) = popup_grid(cx, true);
    in_window(cx, h, |w, cx| w.click(icon_id(0, 1), cx));
    frame(cx, h);
    in_window(cx, h, |w, cx| w.click("vp-edit", cx));
    frame(cx, h);
    in_window(cx, h, |w, _| {
        assert!(w.try_find("vp-save").is_some() && w.try_find("vp-cancel").is_some());
        assert!(w.try_find("vp-copy").is_none(), "editing: Save and Cancel");
        let pop = w.find("value-popup").bounds();
        assert!(pop.size.height <= px(320.));
    });
    // Cancel after typing stages nothing.
    type_into_popup(cx, h, &table, "changed\ntext");
    in_window(cx, h, |w, cx| w.click("vp-cancel", cx));
    frame(cx, h);
    assert_eq!(staged(cx, &table), 0, "Cancel");
    assert_eq!(value(cx, &table, 0, 1), edit_cell(0, 1));
    // Save does.
    in_window(cx, h, |w, cx| w.click(icon_id(0, 1), cx));
    in_window(cx, h, |w, cx| w.click("vp-edit", cx));
    frame(cx, h);
    type_into_popup(cx, h, &table, "changed\ntext");
    in_window(cx, h, |w, cx| w.click("vp-save", cx));
    frame(cx, h);
    assert_eq!(staged(cx, &table), 1, "Save");
    assert_eq!(value(cx, &table, 0, 1).as_deref(), Some("changed\ntext"));
}

/// Copy puts the whole value, line breaks and all, on the clipboard.
#[gpui_kit::test]
fn ui_inspect_popup_copy_copies_the_whole_value(cx: &mut TestAppContext) {
    let (h, _view, _table) = popup_grid(cx, false);
    in_window(cx, h, |w, cx| w.click(icon_id(1, 1), cx));
    frame(cx, h);
    in_window(cx, h, |w, cx| w.click("vp-copy", cx));
    frame(cx, h);
    let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|c| c.text()));
    assert_eq!(copied.as_deref(), edit_cell(1, 1).as_deref());
}

/// A joined result: column 1 belongs to a table with its key in the result (editable), column 2
/// does not (read-only). The popup offers Edit, and the multi-line editor opens, only on column 1.
#[gpui_kit::test]
fn ui_inspect_joined_result_edits_only_the_columns_with_a_key(cx: &mut TestAppContext) {
    let (h, _view, table) = popup_grid(cx, false);
    cx.update(|cx| {
        table.update(cx, |t, _| {
            let g = t.delegate_mut();
            g.targets = vec![EditTarget {
                schema: "main".into(),
                table: "t".into(),
                cols: vec![0, 1],
                key: vec![0],
                key_names: vec!["column_0".into()],
                quoted_table: "\"t\"".into(),
                insert_defaults: String::new(),
                quoted_columns: vec!["\"column_0\"".into(), "\"column_1\"".into(), String::new()],
            }];
            g.writable = true;
            g.joined = true;
            g.col_reasons = vec![None, None, Some("a column is an expression.".into())];
        })
    });
    frame(cx, h);
    // Editable column: the popup has Edit, and it starts the multi-line editor.
    in_window(cx, h, |w, cx| w.click(icon_id(0, 1), cx));
    frame(cx, h);
    in_window(cx, h, |w, cx| {
        assert!(
            w.try_find("vp-edit").is_some(),
            "Edit on an editable column"
        );
        w.click("vp-edit", cx)
    });
    frame(cx, h);
    type_into_popup(cx, h, &table, "changed\ntext");
    in_window(cx, h, |w, cx| w.click("vp-save", cx));
    frame(cx, h);
    assert_eq!(staged(cx, &table), 1);
    // Read-only column: the popup only views and copies; starting an edit does nothing.
    in_window(cx, h, |w, cx| w.click(icon_id(0, 2), cx));
    frame(cx, h);
    in_window(cx, h, |w, _| {
        assert!(w.try_find("value-popup").is_some());
        assert!(w.try_find("vp-copy").is_some());
        assert!(
            w.try_find("vp-edit").is_none(),
            "no Edit on a read-only column"
        );
    });
    start_edit(cx, h, &table, 0, 2);
    assert!(
        !cx.update(|cx| table.read(cx).delegate().is_editing()
            && !table.read(cx).delegate().popup_open(0, 2))
    );
    assert_eq!(staged(cx, &table), 1);
    assert_eq!(value(cx, &table, 0, 2), edit_cell(0, 2));
}
