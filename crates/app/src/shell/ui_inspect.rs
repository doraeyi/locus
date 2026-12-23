//! UI inspection for agents and tests: dump the last frame's geometry to JSON and
//! assert alignment with a tolerance, instead of guessing from code or pixels.
//!
//! Elements show up when they carry an id registered with `.test_support()` (or
//! are Kit controls that register themselves); every painted text shows up with
//! its `ElementId` path. See `docs/ui-inspect.md`.
#![allow(
    dead_code,
    reason = "a toolkit: not every helper is used by a test yet"
)]
use gpui_kit::base::test_support::texts;
use gpui_kit::test::{TestQueryExt as _, TestWindowExt as _};
use gpui_kit::{Bounds, ElementId, Pixels, Window};
use serde_json::{Value, json};
use std::path::PathBuf;

fn path_str(path: &[ElementId]) -> String {
    path.iter()
        .map(|id| id.to_string())
        .collect::<Vec<_>>()
        .join("/")
}

fn rect(b: Bounds<Pixels>) -> Value {
    let (x, y) = (f32::from(b.origin.x), f32::from(b.origin.y));
    let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
    json!({ "x": x, "y": y, "w": w, "h": h, "right": x + w, "bottom": y + h,
            "cx": x + w / 2., "cy": y + h / 2. })
}

/// Every observed element and painted text of the last frame, in window pixels.
pub(crate) fn dump(window: &Window) -> Value {
    let elements: Vec<Value> = window
        .elements()
        .iter()
        .map(|e| {
            json!({
                "path": path_str(e.path()),
                "role": e.role().map(|r| format!("{r:?}")),
                "label": e.label(),
                "visible": e.visible(),
                "bounds": rect(e.bounds()),
            })
        })
        .collect();
    let texts: Vec<Value> = texts(window)
        .iter()
        .map(|t| {
            json!({
                "text": t.text(),
                "path": path_str(t.path()),
                "visible": t.visible(),
                "bounds": rect(t.bounds()),
            })
        })
        .collect();
    json!({ "elements": elements, "texts": texts })
}

/// Writes [`dump`] to `target/ui-inspect/<name>.json` and returns the path.
pub(crate) fn dump_to_file(window: &Window, name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/ui-inspect");
    std::fs::create_dir_all(&dir).expect("create target/ui-inspect");
    let file = dir.join(format!("{name}.json"));
    let body = serde_json::to_string_pretty(&dump(window)).expect("serialize dump");
    std::fs::write(&file, body).expect("write dump");
    file
}

/// Bounds of the unique observed element `id` (panics with the registered paths).
pub(crate) fn bounds(window: &Window, id: &'static str) -> Bounds<Pixels> {
    window.find(id).bounds()
}

/// Bounds of the unique visible painted text equal to `text`.
pub(crate) fn text_bounds(window: &Window, text: &str) -> Bounds<Pixels> {
    let found: Vec<_> = texts(window)
        .into_iter()
        .filter(|t| t.text() == text && t.visible())
        .collect();
    assert_eq!(
        found.len(),
        1,
        "painted text {text:?}: {} matches",
        found.len()
    );
    found[0].bounds()
}

fn spread(
    what: &str,
    items: &[(&str, Bounds<Pixels>)],
    key: impl Fn(Bounds<Pixels>) -> f32,
    tol: f32,
) {
    let vals: Vec<(&str, f32)> = items.iter().map(|(n, b)| (*n, key(*b))).collect();
    let min = vals.iter().map(|v| v.1).fold(f32::INFINITY, f32::min);
    let max = vals.iter().map(|v| v.1).fold(f32::NEG_INFINITY, f32::max);
    assert!(
        max - min <= tol,
        "{what} differ by {} px (tolerance {tol}): {vals:?}",
        max - min
    );
}

/// The left edges agree within `tol` px.
pub(crate) fn assert_left_aligned(items: &[(&str, Bounds<Pixels>)], tol: f32) {
    spread("left edges", items, |b| f32::from(b.left()), tol);
}

/// The right edges agree within `tol` px.
pub(crate) fn assert_right_aligned(items: &[(&str, Bounds<Pixels>)], tol: f32) {
    spread("right edges", items, |b| f32::from(b.right()), tol);
}

/// The vertical centers agree within `tol` px.
pub(crate) fn assert_v_centers_aligned(items: &[(&str, Bounds<Pixels>)], tol: f32) {
    spread("vertical centers", items, |b| f32::from(b.center().y), tol);
}

/// `inner` lies inside `outer` with at least `min` px on every side.
pub(crate) fn assert_inset(outer: Bounds<Pixels>, inner: Bounds<Pixels>, min: f32, what: &str) {
    let sides = [
        ("left", f32::from(inner.left() - outer.left())),
        ("top", f32::from(inner.top() - outer.top())),
        ("right", f32::from(outer.right() - inner.right())),
        ("bottom", f32::from(outer.bottom() - inner.bottom())),
    ];
    for (side, gap) in sides {
        assert!(
            gap + 0.01 >= min,
            "{what}: {side} padding {gap} px < {min} px"
        );
    }
}

/// One measured box of the frame: an observed element or a painted text.
struct Node {
    name: String,
    raw_text: String,
    path: Vec<String>,
    b: Bounds<Pixels>,
    text: bool,
}

fn nodes(window: &Window) -> Vec<Node> {
    let ids = |p: &[ElementId]| p.iter().map(|i| i.to_string()).collect::<Vec<_>>();
    let mut out: Vec<Node> = window
        .elements()
        .iter()
        .filter(|e| e.visible())
        .map(|e| Node {
            name: path_str(e.path()),
            raw_text: String::new(),
            path: ids(e.path()),
            b: e.bounds(),
            text: false,
        })
        .collect();
    out.extend(texts(window).iter().filter(|t| t.visible()).map(|t| Node {
        name: format!("{:?} @ {}", t.text(), path_str(t.path())),
        raw_text: t.text().to_string(),
        path: ids(t.path()),
        b: t.bounds(),
        text: true,
    }));
    out
}

/// Index of the nearest observed element whose path is a prefix of `n`'s (a text
/// carries the id path of the element it is painted in, so an equal path counts).
/// Elements inside a floating `Popup` portal are checked against ancestors within
/// that popup rather than the trigger that spawned it.
fn parent_of(all: &[Node], n: &Node) -> Option<usize> {
    let min_prefix = n
        .path
        .iter()
        .rposition(|s| s == "gpui_base::popup::Popup")
        .map_or(0, |i| i + 1);
    all.iter()
        .enumerate()
        .filter(|(_, p)| {
            !p.text
                && p.path.len() > min_prefix
                && (p.path.len() < n.path.len() || (n.text && p.path.len() == n.path.len()))
                && n.path.starts_with(&p.path)
        })
        .max_by_key(|(_, p)| p.path.len())
        .map(|(i, _)| i)
}

/// Automatic layout sweep over everything measurable in the last frame, no
/// per-element assertions needed. Returns one line per problem:
/// - a text in a row-sized box (`<= max_row_h` px tall) that is not vertically centred;
/// - an element or text sticking out of its nearest observed parent;
/// - two sibling elements (same parent) that overlap.
///
/// `tol` is in px; use 1.0 (text boxes snap to whole pixels).
pub(crate) fn sweep(window: &Window, max_row_h: f32, tol: f32) -> Vec<String> {
    let all = nodes(window);
    let parents: Vec<Option<usize>> = all.iter().map(|n| parent_of(&all, n)).collect();
    let f = |p: Pixels| f32::from(p);
    let mut issues = Vec::new();
    for (n, parent) in all.iter().zip(&parents) {
        let Some(p) = parent.map(|i| &all[i]) else {
            continue;
        };
        let (nb, pb) = (n.b, p.b);
        if n.text && f(pb.size.height) <= max_row_h && nb.size.height < pb.size.height {
            let nudge = crate::shell::bartext::recorded_nudge(&n.path, &n.raw_text, nb);
            let off = f(nb.center().y) - nudge - f(pb.center().y);
            if off.abs() > tol {
                issues.push(format!(
                    "off-centre by {off:+.1} px: {} in {} (h {})",
                    n.name,
                    p.name,
                    f(pb.size.height)
                ));
            }
        }
        // What a scroll area holds may be taller than the area.
        let scrolls = p.path.last().is_some_and(|seg| seg == "conn-page")
            || n.path[p.path.len()..]
                .iter()
                .any(|seg| seg == "virtual-list");
        let out = [
            ("left", f(pb.left() - nb.left())),
            ("top", if scrolls { 0.0 } else { f(pb.top() - nb.top()) }),
            ("right", f(nb.right() - pb.right())),
            (
                "bottom",
                if scrolls {
                    0.0
                } else {
                    f(nb.bottom() - pb.bottom())
                },
            ),
        ];
        for (side, by) in out {
            if by > tol {
                issues.push(format!(
                    "sticks out {side} by {by:.1} px: {} of {}",
                    n.name, p.name
                ));
            }
        }
    }
    for i in 0..all.len() {
        for j in i + 1..all.len() {
            let (a, b) = (&all[i], &all[j]);
            if a.text || b.text || parents[i].is_none() || parents[i] != parents[j] {
                continue;
            }
            let w = f(a.b.right().min(b.b.right()) - a.b.left().max(b.b.left()));
            let h = f(a.b.bottom().min(b.b.bottom()) - a.b.top().max(b.b.top()));
            if w > tol && h > tol {
                issues.push(format!(
                    "overlap {w:.1}x{h:.1} px: {} and {}",
                    a.name, b.name
                ));
            }
        }
    }
    issues
}

/// Checks every visible button in the last frame against the unified button design system:
/// - built through `locus_ui::btn::Btn` (radius == `R_SM` = 6 px, height ∈ {24, 28})
/// - icon-only buttons are square (`24×24` or `28×28`) with their icon centred in X and Y
/// - any non-kit `Role::Button` outside `locus_ui::btn::Btn` is reported, and so is a
///   `Btn` that left no paint record (its radius and size would go unchecked).
pub(crate) fn assert_buttons_clean(window: &Window, what: &str) {
    use crate::shell::btn;
    use crate::shell::scale::{H_COMPACT, H_CONTROL, R_SM};
    use gpui_kit::Role;

    let painted = btn::inspect::snapshot();
    let elems = window.elements();
    let f = |p: Pixels| f32::from(p);
    let mut issues = Vec::new();

    for e in elems
        .iter()
        .filter(|e| e.visible() && e.role() == Some(Role::Button))
    {
        let p = path_str(e.path());
        // Skip gpui-kit's own internal sub-controls (Input mask/clear, table sort, Dialog X).
        if p.contains("gpui_component::input::")
            || p.contains("gpui_component::table::")
            || p.contains("gpui_base::dialog::DialogClose")
        {
            continue;
        }
        let b = e.bounds();
        let w = f(b.size.width);
        let h = f(b.size.height);
        if !p.contains("locus_ui::btn::Btn") {
            issues.push(format!("button bypasses btn::Btn: {p} ({w:.1}x{h:.1})"));
            continue;
        }
        let valid_h = (h - H_COMPACT).abs() <= 0.5 || (h - H_CONTROL).abs() <= 0.5;
        if !valid_h {
            issues.push(format!(
                "button height {h:.1} px not in {{24, 28}}: {p} ({w:.1}x{h:.1})"
            ));
        }
        let Some(id) = e.path().last().map(|id| id.to_string()) else {
            continue;
        };
        let Some(meta) = painted.iter().find(|m| m.id == id) else {
            issues.push(format!("button {id} has no paint record: {p}"));
            continue;
        };
        {
            if (meta.radius - R_SM).abs() > 0.01 {
                issues.push(format!(
                    "button radius {} px != {R_SM} px: {id}",
                    meta.radius
                ));
            }
            if (meta.height - h).abs() > 0.5 {
                issues.push(format!(
                    "button {id} laid out at {h:.1} px vs configured {} px",
                    meta.height
                ));
            }
            if meta.icon_only {
                if (w - h).abs() > 0.5 {
                    issues.push(format!("icon button {id} is not square: {w:.1}x{h:.1}"));
                }
                // Check inner icon slot centering inside the square button.
                if let Some(ic) = elems.iter().find(|child| {
                    child.visible()
                        && child
                            .path()
                            .last()
                            .is_some_and(|i| i.to_string() == "btn-icon")
                        && child.path().len() > e.path().len()
                        && child.path().starts_with(e.path())
                }) {
                    let ib = ic.bounds();
                    let dx = (f(ib.center().x) - f(b.center().x)).abs();
                    let dy = (f(ib.center().y) - f(b.center().y)).abs();
                    if dx > 0.5 || dy > 0.5 {
                        issues.push(format!(
                            "icon button {id} icon off-center by ({dx:.1}, {dy:.1}) px"
                        ));
                    }
                }
            }
        }
    }

    assert!(
        issues.is_empty(),
        "{what}: {} button system violation(s)\n  {}",
        issues.len(),
        issues.join("\n  ")
    );
}

/// [`sweep`] with row height 40 and 1 px tolerance, plus button design-system checks.
pub(crate) fn assert_clean(window: &Window, what: &str) {
    let issues = sweep(window, 40., 1.);
    assert!(
        issues.is_empty(),
        "{what}: {} layout problem(s)\n  {}",
        issues.len(),
        issues.join("\n  ")
    );
    assert_buttons_clean(window, what);
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::ui_tests::{in_window, locus, sqlite};
    use gpui_kit::{TestAppContext, px};
    use locus_core::connection::store::Env;

    /// A table opened from the object tree: no editor, the filter bar on top and
    /// the results filling the rest of the tab.
    #[gpui_kit::test]
    fn table_view_grid_fills_the_tab(cx: &mut TestAppContext) {
        let (h, view) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            None,
        );
        in_window(cx, h, |window, cx| {
            view.update(cx, |l, cx| {
                l.add_table_view("d1".into(), "main".into(), "users".into(), window, cx)
            });
        });
        crate::shell::ui_tests::frame(cx, h);
        in_window(cx, h, |w, _| {
            dump_to_file(w, "table-view");
            let pane = bounds(w, "table-pane");
            let bar = bounds(w, "table-bar");
            let results = bounds(w, "table-results");
            let tol = px(0.5);
            assert!(
                (bar.top() - pane.top()).abs() < tol,
                "bar at the top: {bar:?} in {pane:?}"
            );
            assert!(
                (results.top() - bar.bottom()).abs() < tol,
                "results right under the bar: {results:?} after {bar:?}"
            );
            assert!(
                (results.bottom() - pane.bottom()).abs() < tol,
                "results reach the bottom: {results:?} in {pane:?}"
            );
            assert!(bar.size.height < px(48.), "compact bar: {bar:?}");
            assert!(
                results.size.height > pane.size.height * 0.85,
                "results fill the tab: {results:?} of {pane:?}"
            );
            assert!((results.size.width - pane.size.width).abs() < tol);
        });
        // The editor holds the view's SQL, quoted for the engine.
        let sql = cx.update(|cx| view.read(cx).active_tab(cx).read(cx).table_sql().unwrap());
        assert_eq!(sql, r#"SELECT * FROM "main"."users""#);
    }

    /// Table view: a header sort is the view's ORDER BY (run on the server), not a
    /// reorder of the loaded rows; the next result shows the arrow on that column.
    #[gpui_kit::test]
    fn table_view_header_sort_is_order_by(cx: &mut TestAppContext) {
        use gpui_kit::component::table::{ColumnSort, TableDelegate as _};
        use locus_core::connection::db::ColumnMeta;
        use std::{cell::RefCell, rc::Rc};
        let (h, view) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            None,
        );
        let cols = || {
            ["id", "name"]
                .iter()
                .map(|n| ColumnMeta {
                    name: (*n).into(),
                    type_name: if *n == "id" { "INTEGER" } else { "TEXT" }.into(),
                    nullable: None,
                    origin: None,
                })
                .collect::<Vec<_>>()
        };
        let sent: Rc<RefCell<Vec<Option<(String, bool)>>>> = Rc::default();
        in_window(cx, h, |window, cx| {
            view.update(cx, |l, cx| {
                l.add_table_view("d1".into(), "main".into(), "users".into(), window, cx);
            });
            let tab = view.read(cx).active_tab(cx);
            tab.update(cx, |t, cx| t.test_push_columns(cols(), window, cx));
            let table = tab.read(cx).current_table().unwrap().clone();
            table.update(cx, |t, cx| {
                // Capture the order instead of running it: a real run would start a query.
                let s = sent.clone();
                t.delegate_mut().on_sort = Some(Rc::new(move |o, _, _| s.borrow_mut().push(o)));
                t.delegate_mut()
                    .perform_sort(1, ColumnSort::Ascending, window, cx);
                assert_eq!(
                    t.delegate().sort_state(),
                    (Some((1, ColumnSort::Ascending)), false),
                    "arrow on `name`, rows left in server order"
                );
                t.delegate_mut()
                    .perform_sort(1, ColumnSort::Descending, window, cx);
                t.delegate_mut()
                    .perform_sort(1, ColumnSort::Default, window, cx);
                assert_eq!(t.delegate().sort_state(), (None, false));
            });
        });
        assert_eq!(
            *sent.borrow(),
            vec![
                Some(("name".into(), false)),
                Some(("name".into(), true)),
                None
            ]
        );
        // What the tab does with it: the view's ORDER BY, and the re-run's grid shows it.
        in_window(cx, h, |window, cx| {
            let tab = view.read(cx).active_tab(cx);
            tab.update(cx, |t, cx| {
                t.table_mode.as_mut().unwrap().view.order = Some(("name".into(), true));
                assert_eq!(
                    t.table_sql().unwrap(),
                    r#"SELECT * FROM "main"."users" ORDER BY "name" DESC"#
                );
                t.test_push_columns(cols(), window, cx);
                let sort = t.current_table().unwrap().read(cx).delegate().sort_state();
                assert_eq!(sort, (Some((1, ColumnSort::Descending)), false));
            });
        });
    }

    /// Table view, restored with `ORDER BY name ASC`: clicking the header's sort icon goes
    /// asc -> desc -> none -> asc (the table's own cycle would go asc -> none).
    #[gpui_kit::test]
    fn table_view_header_click_cycles_from_the_view_order(cx: &mut TestAppContext) {
        use gpui_kit::component::table::ColumnSort;
        use locus_core::connection::db::ColumnMeta;
        use std::{cell::RefCell, rc::Rc};
        let (h, view) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            None,
        );
        let cols: Vec<ColumnMeta> = ["id", "name"]
            .iter()
            .map(|n| ColumnMeta {
                name: (*n).into(),
                type_name: "TEXT".into(),
                nullable: None,
                origin: None,
            })
            .collect();
        let sent: Rc<RefCell<Vec<Option<(String, bool)>>>> = Rc::default();
        in_window(cx, h, |window, cx| {
            view.update(cx, |l, cx| {
                l.add_table_view("d1".into(), "main".into(), "users".into(), window, cx);
            });
            let tab = view.read(cx).active_tab(cx);
            tab.update(cx, |t, cx| {
                t.table_mode.as_mut().unwrap().view.order = Some(("name".into(), false));
                t.test_push_columns(cols, window, cx);
            });
            let table = tab.read(cx).current_table().unwrap().clone();
            table.update(cx, |t, cx| {
                // Capture the order instead of running it: a real run would start a query.
                let s = sent.clone();
                t.delegate_mut().on_sort = Some(Rc::new(move |o, _, _| s.borrow_mut().push(o)));
                t.refresh(cx);
            });
        });
        let table = cx.update(|cx| {
            let tab = view.read(cx).active_tab(cx);
            tab.read(cx).current_table().unwrap().clone()
        });
        let sort = |cx: &mut TestAppContext| cx.update(|cx| table.read(cx).delegate().sort_state());
        crate::shell::ui_tests::frame(cx, h);
        assert_eq!(sort(cx), (Some((1, ColumnSort::Ascending)), false));
        let expect = [
            (
                Some(("name".to_string(), true)),
                Some((1, ColumnSort::Descending)),
            ),
            (None, None),
            (
                Some(("name".to_string(), false)),
                Some((1, ColumnSort::Ascending)),
            ),
        ];
        for (i, (order, shown)) in expect.into_iter().enumerate() {
            in_window(cx, h, |w, cx| w.click(("icon-sort", 1usize), cx));
            crate::shell::ui_tests::frame(cx, h);
            assert_eq!(
                sent.borrow().last().cloned(),
                Some(order),
                "click {}",
                i + 1
            );
            assert_eq!(sort(cx), (shown, false), "click {}", i + 1);
        }
        assert_eq!(sent.borrow().len(), 3);
    }

    /// Right-clicking a column header opens the header menu ("Copy column name"),
    /// not the row menu of the table.
    #[gpui_kit::test]
    fn table_view_header_right_click_offers_copy_column_name(cx: &mut TestAppContext) {
        use locus_core::connection::db::ColumnMeta;
        let (h, view) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            None,
        );
        let cols: Vec<ColumnMeta> = ["id", "name"]
            .iter()
            .map(|n| ColumnMeta {
                name: (*n).into(),
                type_name: "TEXT".into(),
                nullable: None,
                origin: None,
            })
            .collect();
        in_window(cx, h, |window, cx| {
            view.update(cx, |l, cx| {
                l.add_table_view("d1".into(), "main".into(), "users".into(), window, cx);
            });
            let tab = view.read(cx).active_tab(cx);
            tab.update(cx, |t, cx| t.test_push_columns(cols, window, cx));
            let table = tab.read(cx).current_table().unwrap().clone();
            table.update(cx, |t, cx| t.refresh(cx));
        });
        crate::shell::ui_tests::frame(cx, h);
        let label = rust_i18n::t!("grid.copy_column_name").to_string();
        let row_only = rust_i18n::t!("grid.copy_row").to_string();
        in_window(cx, h, |w, _| assert!(w.try_find_by_label(&label).is_none()));
        in_window(cx, h, |w, cx| w.right_click(("th", 1usize), cx));
        crate::shell::ui_tests::frame(cx, h);
        let item = in_window(cx, h, |w, _| {
            let item = w.find_by_label(&label);
            assert_eq!(item.role(), Some(gpui_kit::Role::MenuItem));
            assert!(w.try_find_by_label(&row_only).is_none(), "not the row menu");
            item.bounds().center()
        });
        in_window(cx, h, |w, cx| {
            use gpui_kit::test::TestEventExt as _;
            w.pointer_down(item, gpui_kit::MouseButton::Left, cx);
            w.pointer_up(item, gpui_kit::MouseButton::Left, cx);
        });
        crate::shell::ui_tests::frame(cx, h);
        let copied = cx.update(|cx| cx.read_from_clipboard().and_then(|c| c.text()));
        assert_eq!(copied.as_deref(), Some("name"));
    }

    /// A window with `results` result tabs (`(name, rows)`) in the active query tab.
    fn with_results(
        cx: &mut TestAppContext,
        w: f32,
        results: &[(&str, u64)],
    ) -> gpui_kit::AnyWindowHandle {
        let (h, l) = locus(
            cx,
            w,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            Some("d1"),
        );
        in_window(cx, h, |window, cx| {
            let tab = l.read(cx).active_tab(cx);
            tab.update(cx, |t, cx| t.test_push_results(results, window, cx));
        });
        // The strip measures its width on one frame and fits its tabs on the next.
        for _ in 0..3 {
            crate::shell::ui_tests::frame(cx, h);
        }
        h
    }

    /// The result tabs of the strip (`rtab` ids), left to right.
    fn result_tabs(w: &Window) -> Vec<(String, Bounds<Pixels>)> {
        let mut v: Vec<_> = w
            .elements()
            .iter()
            .filter(|e| e.path().iter().any(|id| id.to_string().starts_with("rtab")))
            .map(|e| (path_str(e.path()), e.bounds()))
            .collect();
        v.sort_by(|a, b| a.1.left().partial_cmp(&b.1.left()).unwrap());
        v
    }

    /// A result tab shows its name alone, centered both ways: no row count beside it.
    #[test]
    fn result_tab_shows_only_its_centered_label() {
        crate::shell::ui_tests::with_fallback_text(|cx| {
            let h = with_results(cx, 1300., &[("資料", 17), ("資料表", 3)]);
            in_window(cx, h, |w, _| {
                dump_to_file(w, "result-tab");
                let tab = result_tabs(w).remove(0).1;
                let label = text_bounds(w, "資料");
                assert!(
                    texts(w)
                        .iter()
                        .all(|t| !tab.contains(&t.bounds().center()) || t.text() == "資料")
                );
                let (l, r) = (label.left() - tab.left(), tab.right() - label.right());
                assert!(
                    near(f32::from(l), f32::from(r), 1.5),
                    "left {l:?} right {r:?}"
                );
                assert_v_centers_aligned(&[("tab", tab), ("label", label)], 1.0);
            });
        });
    }

    /// Many result tabs: each keeps its side padding around its text.
    #[test]
    fn many_result_tabs_keep_their_padding() {
        for win_w in [620., 760., 900., 1100., 1300.] {
            crate::shell::ui_tests::with_fallback_text(|cx| {
                let names = [
                    "eng_revise_items",
                    "eng_revise_parts",
                    "eng_revise_orders",
                    "eng_revise_lines",
                    "eng_revise_stock",
                    "eng_revise_users",
                    "eng_revise_notes",
                    "eng_revise_logs",
                ];
                let results: Vec<(&str, u64)> = names.iter().map(|n| (*n, 1)).collect();
                let h = with_results(cx, win_w, &results);
                in_window(cx, h, |w, _| {
                    dump_to_file(w, "result-tabs-many");
                    let tabs = result_tabs(w);
                    assert!(tabs.len() >= 3, "window {win_w}: tabs: {tabs:?}");
                    let pad = crate::shell::scale::S5;
                    let all = texts(w);
                    let mut checked = 0;
                    for (path, tab) in &tabs {
                        let inside: Vec<_> = all
                            .iter()
                            .filter(|t| t.visible() && tab.contains(&t.bounds().center()))
                            .collect();
                        // Only the result tabs (rtab-0..N) are under test, not Plan, Messages, Stats.
                        if inside.is_empty()
                            || !path
                                .rsplit('-')
                                .next()
                                .and_then(|n| n.parse::<usize>().ok())
                                .is_some_and(|n| n < results.len())
                        {
                            continue;
                        }
                        for t in inside {
                            let b = t.bounds();
                            let path = path.rsplit('/').next().unwrap_or(path);
                            let (l, r) = (
                                f32::from(b.left() - tab.left()),
                                f32::from(tab.right() - b.right()),
                            );
                            println!("{path}: {:?} left {l} right {r}", t.text());
                            assert!(
                                l + 0.5 >= pad && r + 0.5 >= pad,
                                "window {win_w}: {path} {:?}: left {l} right {r} px < padding {pad}",
                                t.text()
                            );
                            checked += 1;
                        }
                    }
                    assert!(checked >= 1, "window {win_w}: texts checked: {checked}");
                });
            });
        }
    }

    // ---- menus -------------------------------------------------------------------

    use crate::ui::menu;
    use crate::ui::menu::{self as m, PopupMenu};
    use gpui_kit::{
        AppContext as _, Context, DismissEvent, ElementId, Entity, Focusable as _, IntoElement,
        ParentElement as _, Point, Render, Role, Styled as _, div,
    };
    use std::cell::Cell;
    use std::rc::Rc;

    fn all(w: &Window, id: &'static str) -> Vec<Bounds<Pixels>> {
        gpui_kit::base::test_support::find_all(w, &[], &ElementId::from(id))
            .into_iter()
            .filter(|e| e.visible())
            .map(|e| e.bounds())
            .collect()
    }

    /// The menu rows (kit role `MenuItem`) inside `panel`.
    fn rows_in(w: &Window, panel: Bounds<Pixels>) -> Vec<Bounds<Pixels>> {
        w.find_all_by_role(Role::MenuItem)
            .into_iter()
            .map(|e| e.bounds())
            .filter(|b| panel.contains(&b.center()))
            .collect()
    }

    fn near(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    /// The panel of the top-level menu (the first one drawn).
    fn panel(w: &Window) -> Bounds<Pixels> {
        all(w, "popup-menu")[0]
    }

    /// The design geometry of every menu panel in the window: 4 px panel padding, 28 px rows
    /// edge to edge (no gap), 24 px section titles, 1 px separators inset 8 px from the panel
    /// with 4 px above and below, every label 32 px into its row (on the section titles' x),
    /// icons 16 px, 8 px into the row and centred on it, label text centred, at least 224 px
    /// wide, and nothing outside the panel.
    fn assert_menu_geometry(w: &Window, what: &str) {
        let panels = all(w, "popup-menu");
        assert!(!panels.is_empty(), "{what}: no menu");
        let labels = all(w, "menu-label");
        let icons = all(w, "menu-icon");
        let heads: Vec<_> = gpui_kit::base::test_support::snapshots(w)
            .into_iter()
            .filter(|e| {
                e.path()
                    .last()
                    .is_some_and(|id| id.to_string().contains("menu-head"))
            })
            .map(|e| e.bounds())
            .collect();
        let seps: Vec<_> = gpui_kit::base::test_support::snapshots(w)
            .into_iter()
            .filter(|e| {
                e.path()
                    .last()
                    .is_some_and(|id| id.to_string().contains("menu-sep"))
            })
            .map(|e| e.bounds())
            .collect();
        for panel in panels {
            let rows = rows_in(w, panel);
            assert!(!rows.is_empty(), "{what}: rows found: {rows:?}");
            assert!(
                f32::from(panel.size.width) >= m::MIN_W - 0.5,
                "{what}: menu width {} px < {} px",
                f32::from(panel.size.width),
                m::MIN_W
            );
            // Everything in the panel, stacked from its top: rows, titles, separators.
            let mut boxes: Vec<(&str, Bounds<Pixels>)> = rows.iter().map(|b| ("row", *b)).collect();
            boxes.extend(
                heads
                    .iter()
                    .filter(|b| panel.contains(&b.center()))
                    .map(|b| ("head", *b)),
            );
            boxes.extend(
                seps.iter()
                    .filter(|b| panel.contains(&b.center()))
                    .map(|b| ("sep", *b)),
            );
            boxes.sort_by(|a, b| a.1.top().partial_cmp(&b.1.top()).unwrap());
            let first = boxes[0].1;
            let top_pad = f32::from(first.top() - panel.top());
            assert!(
                near(top_pad, m::PANEL_PAD, 0.5),
                "{what}: panel top padding {top_pad} px, want {}",
                m::PANEL_PAD
            );
            for (i, (kind, b)) in boxes.iter().enumerate() {
                let h = f32::from(b.size.height);
                let (want_h, inset) = match *kind {
                    "row" => (28., m::PANEL_PAD),
                    "head" => (24., m::PANEL_PAD),
                    _ => (1., m::PANEL_PAD + m::SEP_GAP),
                };
                assert!(
                    near(h, want_h, 0.5),
                    "{what}: {kind} height {h} px, want {want_h}: {b:?}"
                );
                let left = f32::from(b.left() - panel.left());
                let right = f32::from(panel.right() - b.right());
                assert!(
                    near(left, inset, 0.5) && near(right, inset, 0.5),
                    "{what}: {kind} inset {left} / {right} px from the panel, want {inset}"
                );
                if i > 0 {
                    let (prev_kind, prev) = boxes[i - 1];
                    let gap = f32::from(b.top() - prev.bottom());
                    let want = if *kind == "sep" || prev_kind == "sep" {
                        m::SEP_GAP
                    } else {
                        0.
                    };
                    assert!(
                        near(gap, want, 0.5),
                        "{what}: {gap} px between {prev_kind} and {kind}, want {want}"
                    );
                }
            }
            for row in &rows {
                // Label box: 32 px into the row, centred on it, inside it.
                let label = labels
                    .iter()
                    .find(|l| row.contains(&l.center()))
                    .unwrap_or_else(|| panic!("{what}: no label in row {row:?}"));
                let lead = f32::from(label.left() - row.left());
                assert!(
                    near(lead, m::LABEL_X, 0.5),
                    "{what}: label starts {lead} px into its row, want {}",
                    m::LABEL_X
                );
                assert_v_centers_aligned(&[("row", *row), ("label", *label)], 0.5);
                assert_inset(*row, *label, 0.0, &format!("{what}: label in its row"));
                // Icon column: 16 px, 8 px into the row, centred on it.
                let icon = icons
                    .iter()
                    .find(|i| row.contains(&i.center()))
                    .unwrap_or_else(|| panic!("{what}: no icon column in row {row:?}"));
                assert!(
                    near(f32::from(icon.size.width), m::ICON, 0.5)
                        && near(f32::from(icon.size.height), m::ICON, 0.5),
                    "{what}: icon box {icon:?}, want {} px",
                    m::ICON
                );
                let icon_x = f32::from(icon.left() - row.left());
                assert!(
                    near(icon_x, 8., 0.5),
                    "{what}: icon {icon_x} px into its row"
                );
                assert_v_centers_aligned(&[("row", *row), ("icon", *icon)], 0.5);
            }
            // Section titles start on the labels' x.
            for head in heads.iter().filter(|b| panel.contains(&b.center())) {
                let label = labels
                    .iter()
                    .find(|l| head.contains(&l.center()))
                    .unwrap_or_else(|| panic!("{what}: no label in section title {head:?}"));
                let lead = f32::from(label.left() - panel.left() - px(m::PANEL_PAD));
                assert!(
                    near(lead, m::LABEL_X, 0.5),
                    "{what}: section title starts {lead} px into its row"
                );
            }
            // Text: centred in its row and inside it.
            for t in gpui_kit::base::test_support::texts(w)
                .iter()
                .filter(|t| t.visible() && panel.contains(&t.bounds().center()))
            {
                let b = t.bounds();
                if let Some(row) = rows.iter().find(|r| r.contains(&b.center())) {
                    assert_v_centers_aligned(&[("row", *row), (t.text(), b)], 1.0);
                    assert!(
                        b.right() <= row.right() + px(0.5),
                        "{what}: text {:?} runs out of its row: {b:?} vs {row:?}",
                        t.text()
                    );
                }
            }
        }
    }

    struct MenuHost {
        menu: Entity<PopupMenu>,
        at: Point<Pixels>,
    }

    impl Render for MenuHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(menu::popup_at(&self.menu, self.at))
        }
    }

    type Build = dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu;

    /// A window showing the menu `build` makes, opened (and focused) at `at`.
    fn menu_host(
        cx: &mut TestAppContext,
        at: (f32, f32),
        build: Box<Build>,
    ) -> (gpui_kit::AnyWindowHandle, Entity<PopupMenu>) {
        let (h, host) = crate::shell::ui_tests::open(cx, 1000., 600., move |window, cx| {
            crate::shell::style::apply_theme(window, cx);
            let m = PopupMenu::build(window, cx, move |m, window, cx| build(m, window, cx));
            m.read(cx).focus_handle(cx).focus(window, cx);
            cx.new(|_| MenuHost {
                menu: m,
                at: Point::new(px(at.0), px(at.1)),
            })
        });
        crate::shell::ui_tests::frame(cx, h);
        let menu = cx.update(|cx| host.read(cx).menu.clone());
        (h, menu)
    }

    /// Every kind of row `ui::menu` makes, a submenu and a label too long for the menu.
    fn sample(m: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>) -> PopupMenu {
        m.item(menu::row(
            "Copy".into(),
            Some("copy"),
            Some("Ctrl+C"),
            false,
            |_, _| {},
        ))
        .item(menu::item("Rename".into(), None, |_, _| {}))
        .item(menu::off("Close to the right".into(), Some("x"), None))
        .item(menu::item(
            "A very long label that does not fit into the widest menu and has to be cut off \
                 with an ellipsis at the end"
                .into(),
            Some("table"),
            |_, _| {},
        ))
        .submenu_with_icon(
            Some(menu::slot(Some("folder"))),
            "Move to Space",
            window,
            cx,
            |s, _, _| {
                s.item(menu::item("Work".into(), None, |_, _| {}))
                    .item(menu::item("Analytics".into(), None, |_, _| {}))
            },
        )
        .separator()
        .item(menu::head("Section".into()))
        .item(menu::meta_row(
            "Result 1".into(),
            Some("12".into()),
            true,
            |_, _| {},
        ))
        .separator()
        .item(menu::danger("Delete".into(), Some("trash"), |_, _| {}))
    }

    /// The labels of the highlighted rows, top-level menu first.
    fn selected(cx: &mut TestAppContext, h: gpui_kit::AnyWindowHandle) -> Vec<String> {
        crate::shell::ui_tests::frame(cx, h);
        let v = in_window(cx, h, |w, _| {
            w.find_all_by_role(Role::MenuItem)
                .into_iter()
                .filter(|e| e.selected() == Some(true))
                .filter_map(|e| e.label().map(str::to_string))
                .collect::<Vec<_>>()
        });
        // Sorted: the submenu's rows come after or before the parent's depending on paint order.
        let mut v = v;
        v.sort();
        v
    }

    fn keys(cx: &mut TestAppContext, h: gpui_kit::AnyWindowHandle, keys: &str) {
        cx.simulate_keystrokes(h, keys);
        crate::shell::ui_tests::frame(cx, h);
    }

    /// The shared menu: design geometry, a 224 px minimum width, long labels cut off inside a
    /// 420 px menu.
    #[gpui_kit::test]
    fn menu_matches_the_design_geometry(cx: &mut TestAppContext) {
        let (h, menu) = menu_host(cx, (40., 40.), Box::new(sample));
        in_window(cx, h, |w, _| {
            dump_to_file(w, "menu");
            assert_menu_geometry(w, "menu");
            let width = f32::from(panel(w).size.width);
            assert!(
                near(width, m::MAX_W, 0.5),
                "a long label widens the menu to {} px, not {width}",
                m::MAX_W
            );
            assert_eq!(m::PANEL_RADIUS, 12.);
        });
        assert!(
            !cx.update(|cx| menu.read(cx).overflows()),
            "a menu that fits shows no scrollbar"
        );
    }

    /// A submenu: its rows have the same geometry and its labels the same text size as the
    /// parent's; its first row is level with the row it opens from, and it overlaps that row
    /// by 4 px.
    #[gpui_kit::test]
    fn submenu_rows_match_the_parent(cx: &mut TestAppContext) {
        let (h, _) = menu_host(cx, (40., 40.), Box::new(sample));
        keys(cx, h, "end up up right");
        in_window(cx, h, |w, _| {
            dump_to_file(w, "submenu");
            let panels = all(w, "popup-menu");
            assert_eq!(panels.len(), 2, "the submenu is open");
            assert_menu_geometry(w, "submenu");
            let parent_row = text_bounds(w, "Move to Space");
            let sub_row = text_bounds(w, "Work");
            let rename = text_bounds(w, "Rename");
            assert_eq!(
                sub_row.size.height, rename.size.height,
                "submenu label text size"
            );
            assert_eq!(
                parent_row.size.height, rename.size.height,
                "submenu row label text size"
            );
            assert_v_centers_aligned(
                &[("parent row", parent_row), ("first submenu row", sub_row)],
                1.0,
            );
            let rows = rows_in(w, panels[0]);
            let opener = rows
                .iter()
                .find(|r| r.contains(&parent_row.center()))
                .unwrap();
            let overlap = f32::from(opener.right() - panels[1].left() - px(m::PANEL_PAD));
            assert!(
                near(overlap, 4., 0.5),
                "submenu rows overlap the opener by {overlap} px"
            );
        });
    }

    /// A menu opened at the bottom-right corner stays inside the window.
    #[gpui_kit::test]
    fn menu_at_the_window_corner_is_clamped_inside(cx: &mut TestAppContext) {
        let (h, _) = menu_host(cx, (990., 590.), Box::new(sample));
        in_window(cx, h, |w, _| {
            let panel = panel(w);
            let win = Bounds::new(Default::default(), w.viewport_size());
            assert_inset(win, panel, m::EDGE - 0.01, "menu in the window");
            assert_menu_geometry(w, "corner menu");
        });
    }

    /// Up / Down move over the clickable rows (disabled rows and titles are skipped) and wrap,
    /// Home / End go to the ends, Right / Enter open a submenu on its first row, Left closes it,
    /// Escape dismisses the menu.
    #[gpui_kit::test]
    fn menu_keyboard_navigation(cx: &mut TestAppContext) {
        let (h, menu) = menu_host(cx, (40., 40.), Box::new(sample));
        let dismissed = Rc::new(Cell::new(false));
        let d = dismissed.clone();
        let _sub = cx.update(|cx| cx.subscribe(&menu, move |_, _: &DismissEvent, _| d.set(true)));
        let long = "A very long label that does not fit into the widest menu and has to be cut \
                    off with an ellipsis at the end";
        assert!(selected(cx, h).is_empty());
        keys(cx, h, "down");
        assert_eq!(selected(cx, h), ["Copy"]);
        keys(cx, h, "down down");
        assert_eq!(selected(cx, h), [long], "the disabled row is skipped");
        keys(cx, h, "down down");
        assert_eq!(
            selected(cx, h),
            ["Result 1"],
            "the section title is skipped"
        );
        keys(cx, h, "down down");
        assert_eq!(selected(cx, h), ["Copy"], "Down wraps");
        keys(cx, h, "up");
        assert_eq!(selected(cx, h), ["Delete"], "Up wraps");
        keys(cx, h, "home");
        assert_eq!(selected(cx, h), ["Copy"]);
        keys(cx, h, "end");
        assert_eq!(selected(cx, h), ["Delete"]);
        keys(cx, h, "up up");
        assert_eq!(selected(cx, h), ["Move to Space"]);
        keys(cx, h, "right");
        assert_eq!(
            selected(cx, h),
            ["Move to Space", "Work"],
            "Right opens the submenu"
        );
        keys(cx, h, "down");
        assert_eq!(selected(cx, h), ["Analytics", "Move to Space"]);
        keys(cx, h, "left");
        assert_eq!(
            selected(cx, h),
            ["Move to Space"],
            "Left closes the submenu"
        );
        in_window(cx, h, |w, _| assert_eq!(all(w, "popup-menu").len(), 1));
        keys(cx, h, "enter");
        assert_eq!(
            selected(cx, h),
            ["Move to Space", "Work"],
            "Enter opens it too"
        );
        assert!(!dismissed.get());
        keys(cx, h, "escape");
        assert!(dismissed.get(), "Escape dismisses the menu");
    }

    /// Enter runs the highlighted row's action and closes the menu.
    #[gpui_kit::test]
    fn menu_enter_runs_the_row(cx: &mut TestAppContext) {
        let ran = Rc::new(Cell::new(0));
        let r = ran.clone();
        let (h, menu) = menu_host(
            cx,
            (40., 40.),
            Box::new(move |m, _, _| {
                let r = r.clone();
                m.item(menu::item("One".into(), None, |_, _| {}))
                    .item(menu::item("Two".into(), None, move |_, _| {
                        r.set(r.get() + 1)
                    }))
            }),
        );
        let dismissed = Rc::new(Cell::new(false));
        let d = dismissed.clone();
        let _sub = cx.update(|cx| cx.subscribe(&menu, move |_, _: &DismissEvent, _| d.set(true)));
        keys(cx, h, "down down enter");
        assert_eq!(ran.get(), 1);
        assert!(dismissed.get());
    }

    /// A short list shows no scrollbar; a list taller than the window scrolls inside it.
    #[gpui_kit::test]
    fn long_menu_scrolls_inside_the_window(cx: &mut TestAppContext) {
        let (h, menu) = menu_host(
            cx,
            (40., 40.),
            Box::new(|mut m, _, _| {
                for i in 0..40 {
                    m = m.item(menu::item(format!("Row {i}"), None, |_, _| {}));
                }
                m
            }),
        );
        crate::shell::ui_tests::frame(cx, h);
        in_window(cx, h, |w, _| {
            let panel = panel(w);
            let win = Bounds::new(Default::default(), w.viewport_size());
            assert_inset(win, panel, m::EDGE - 0.01, "long menu in the window");
        });
        assert!(
            cx.update(|cx| menu.read(cx).overflows()),
            "a menu taller than the window scrolls and shows the scrollbar"
        );
        in_window(cx, h, |_, _| {});
    }

    struct SmallPane(Entity<PopupMenu>);

    impl Render for SmallPane {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .h(px(120.))
                .w(px(300.))
                .child(menu::popup_at(&self.0, Point::new(px(40.), px(40.))))
        }
    }

    /// A menu opened by hand inside a pane smaller than the menu (the grid's cell menu in a
    /// short results pane) keeps its full height and does not scroll.
    #[gpui_kit::test]
    fn menu_in_a_small_pane_keeps_its_height(cx: &mut TestAppContext) {
        let (h, _) = crate::shell::ui_tests::open(cx, 1000., 600., |window, cx| {
            crate::shell::style::apply_theme(window, cx);
            let m = PopupMenu::build(window, cx, sample);
            cx.new(|_| SmallPane(m))
        });
        crate::shell::ui_tests::frame(cx, h);
        in_window(cx, h, |w, _| {
            let panel = panel(w);
            let rows = rows_in(w, panel);
            let last = rows
                .iter()
                .map(|r| r.bottom())
                .fold(px(0.), |a, b| a.max(b));
            let pad = f32::from(panel.bottom() - last);
            assert!(
                near(pad, m::PANEL_PAD, 0.5),
                "last row {pad} px above the panel bottom: the menu shrank to its pane"
            );
            assert_menu_geometry(w, "menu in a small pane");
        });
    }

    /// The real tab right-click menu (the same builder every tab surface uses) has the same
    /// geometry: short labels, so the menu is exactly the minimum width.
    #[gpui_kit::test]
    fn tab_menu_rows_are_28_px(cx: &mut TestAppContext) {
        let (_, view) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            None,
        );
        let build = cx.update(|cx| {
            let l = view.read(cx);
            l.tab_context_menu(&l.space().focused_tab_id(), view.downgrade(), cx)
        });
        let (h, _) = menu_host(cx, (40., 40.), Box::new(build));
        in_window(cx, h, |w, _| {
            dump_to_file(w, "tab-menu");
            assert_menu_geometry(w, "tab menu");
            let width = f32::from(panel(w).size.width);
            assert!(
                near(width, m::MIN_W, 0.5),
                "tab menu width {width} px, want {}",
                m::MIN_W
            );
        });
    }

    /// The search field and the Connections section header start at one left edge.
    #[gpui_kit::test]
    fn sidebar_search_and_section_header_share_a_left_edge(cx: &mut TestAppContext) {
        let (h, _) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            None,
        );
        in_window(cx, h, |w, _| {
            let file = dump_to_file(w, "sidebar");
            let search = bounds(w, "sb-search");
            let header = bounds(w, "conns-toggle");
            assert!(file.exists());
            assert_left_aligned(&[("search", search), ("connections header", header)], 0.5);
            // The `+` button's hover box ends where the search box ends.
            let add = bounds(w, "add-conn");
            assert_right_aligned(&[("search", search), ("add connection", add)], 0.5);
        });
    }

    /// Engine chips keep their 20 x 18 box: SQLite shows its logo centred at two thirds
    /// of the chip height; Oracle (no logo) keeps a chip of the same size for its label.
    #[gpui_kit::test]
    fn engine_chip_centres_its_logo_and_keeps_the_label_fallback(cx: &mut TestAppContext) {
        let mut ora = sqlite("o1", "orders", Env::Dev);
        ora.kind = locus_core::connection::store::DbKind::Oracle;
        let (h, _) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev), ora],
            &["d1", "o1"],
            None,
        );
        in_window(cx, h, |w, _| {
            dump_to_file(w, "engine-chip");
            let chips: Vec<_> = w
                .find_all("engine-chip")
                .iter()
                .map(|e| e.bounds())
                .collect();
            let logos: Vec<_> = w
                .find_all("engine-logo")
                .iter()
                .map(|e| e.bounds())
                .collect();
            assert_eq!(chips.len(), 2, "one chip per sidebar row: {chips:?}");
            assert_eq!(logos.len(), 1, "only SQLite has a logo: {logos:?}");
            for c in &chips {
                assert!(
                    (f32::from(c.size.width) - 20.).abs() < 0.5
                        && (f32::from(c.size.height) - 18.).abs() < 0.5,
                    "chip size unchanged: {c:?}"
                );
            }
            let logo = logos[0];
            let chip = *chips
                .iter()
                .find(|c| c.contains(&logo.center()))
                .expect("the logo sits in a chip");
            let (cx_, cy_) = (logo.center(), chip.center());
            assert!(
                (f32::from(cx_.x - cy_.x)).abs() < 0.5 && (f32::from(cx_.y - cy_.y)).abs() < 0.5,
                "logo centred: {logo:?} in {chip:?}"
            );
            let ratio = f32::from(logo.size.height) / f32::from(chip.size.height);
            assert!(
                (0.6..=0.7).contains(&ratio),
                "logo {ratio:.2} of the chip height"
            );
            assert_inset(chip, logo, 2.0, "logo inside its chip");
        });
    }

    /// Connection dialog, Appearance page: icon cells are 40 x 40 with a 6 px gap, wrap
    /// into rows that share their left edge inside the picker, and the engine logos are
    /// offered next to the component icons.
    /// The tallest page in a low window: the fields scroll, the title and the buttons do not.
    #[gpui_kit::test]
    fn a_low_window_keeps_the_connection_forms_buttons(cx: &mut TestAppContext) {
        for height in [760., 600., 420.] {
            let (h, view) = locus(
                cx,
                1300.,
                vec![sqlite("d1", "demo", Env::Dev)],
                &["d1"],
                None,
            );
            cx.simulate_window_resize(h, gpui_kit::size(px(1300.), px(height)));
            in_window(cx, h, |window, cx| {
                view.update(cx, |l, cx| l.open_form(None, window, cx));
            });
            crate::shell::ui_tests::frame(cx, h);
            in_window(cx, h, |w, cx| w.click(("engine", 2usize), cx));
            for _ in 0..2 {
                crate::shell::ui_tests::frame(cx, h);
            }
            in_window(cx, h, |w, _| {
                let name = format!("conn-form-oracle-{height}");
                dump_to_file(w, &name);
                let (surface, form) = (bounds(w, "surface"), bounds(w, "conn-form"));
                let (header, footer) = (bounds(w, "conn-header"), bounds(w, "conn-footer"));
                assert!(surface.bottom() <= px(height), "{name}: {surface:?}");
                assert!(
                    form.bottom() <= surface.bottom(),
                    "{name}: {form:?} in {surface:?}"
                );
                assert!(
                    footer.bottom() <= surface.bottom(),
                    "{name}: {footer:?} in {surface:?}"
                );
                assert!(
                    header.top() >= surface.top(),
                    "{name}: {header:?} in {surface:?}"
                );
                let page = bounds(w, "conn-page");
                assert!(page.size.height > px(60.), "{name}: {page:?}");
                assert!(
                    page.bottom() <= footer.top(),
                    "{name}: {page:?} over {footer:?}"
                );
                assert_clean(w, &name);
            });
        }
    }

    #[gpui_kit::test]
    fn oracle_connection_form_program_field_aligns_with_the_others(cx: &mut TestAppContext) {
        // Oracle is the only engine with the "Program name" field; it must line
        // up in the same column as the other inputs. SPECS order puts Oracle at 2.
        let (h, _) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            None,
        );
        in_window(cx, h, |w, cx| w.click("add-conn", cx));
        crate::shell::ui_tests::frame(cx, h);
        in_window(cx, h, |w, cx| w.click(("engine", 2usize), cx));
        crate::shell::ui_tests::frame(cx, h);
        in_window(cx, h, |w, _| {
            dump_to_file(w, "conn-form-oracle-general");
            assert_clean(w, "conn-form-oracle-general");
            let host = bounds(w, "conn-host");
            let user = bounds(w, "conn-user");
            let database = bounds(w, "conn-database");
            let program = bounds(w, "conn-program");
            assert_left_aligned(
                &[
                    ("host", host),
                    ("user", user),
                    ("database", database),
                    ("program", program),
                ],
                0.5,
            );
        });
    }

    #[gpui_kit::test]
    fn appearance_icon_picker_cells_are_40_px_in_aligned_rows(cx: &mut TestAppContext) {
        use crate::connections::form::{CONN_DB_ICONS, CONN_ICONS};
        let (h, _) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            None,
        );
        in_window(cx, h, |w, cx| w.click("add-conn", cx));
        crate::shell::ui_tests::frame(cx, h);
        in_window(cx, h, |w, cx| w.click("page-appearance", cx));
        crate::shell::ui_tests::frame(cx, h);
        let cells = |w: &Window| {
            let mut v: Vec<(String, Bounds<Pixels>)> = w
                .elements()
                .iter()
                .filter_map(|e| {
                    let last = e.path().last()?.to_string();
                    let ok = last == "conn-icon-none"
                        || last
                            .strip_prefix("conn-icon-")
                            .is_some_and(|n| n.parse::<usize>().is_ok());
                    ok.then(|| (last, e.bounds()))
                })
                .collect();
            v.sort_by(|a, b| {
                (f32::from(a.1.top()), f32::from(a.1.left()))
                    .partial_cmp(&(f32::from(b.1.top()), f32::from(b.1.left())))
                    .unwrap()
            });
            v
        };
        let check = |w: &Window, what: &str| {
            let grid = bounds(w, "conn-icons");
            let cells = cells(w);
            assert_eq!(
                cells.len(),
                1 + CONN_ICONS.len() + CONN_DB_ICONS.len(),
                "{what}: Aa, the icons and the engine logos"
            );
            let mut rows: Vec<Vec<Bounds<Pixels>>> = Vec::new();
            for (name, b) in &cells {
                assert!(
                    (f32::from(b.size.width) - 40.).abs() < 0.5
                        && (f32::from(b.size.height) - 40.).abs() < 0.5,
                    "{what}: {name} is 40 x 40: {b:?}"
                );
                assert_inset(grid, *b, 0.0, &format!("{what}: {name} inside the picker"));
                match rows.last_mut() {
                    Some(r) if (r[0].top() - b.top()).abs() < px(0.5) => r.push(*b),
                    _ => rows.push(vec![*b]),
                }
            }
            assert!(
                rows.len() >= 2,
                "{what}: the cells wrap: {} rows",
                rows.len()
            );
            let firsts: Vec<(&str, Bounds<Pixels>)> = rows.iter().map(|r| ("row", r[0])).collect();
            assert_left_aligned(&firsts, 0.5);
            for r in &rows {
                for p in r.windows(2) {
                    let gap = f32::from(p[1].left() - p[0].right());
                    assert!((gap - 6.).abs() < 0.5, "{what}: gap {gap} px in a row");
                }
            }
            for p in rows.windows(2) {
                let gap = f32::from(p[1][0].top() - p[0][0].bottom());
                assert!((gap - 6.).abs() < 0.5, "{what}: gap {gap} px between rows");
            }
        };
        in_window(cx, h, |w, _| {
            dump_to_file(w, "appearance-icons");
            check(w, "initials selected");
        });
        // Pick the first engine logo: the selected cell keeps its size and place.
        in_window(cx, h, |w, cx| w.click(("conn-icon", CONN_ICONS.len()), cx));
        crate::shell::ui_tests::frame(cx, h);
        in_window(cx, h, |w, _| check(w, "logo selected"));
    }

    /// The Connections header: label centered in its toggle with the side padding,
    /// and the `+` button on the same row center.
    #[gpui_kit::test]
    fn sidebar_connections_header_is_centered_and_padded(cx: &mut TestAppContext) {
        let (h, _) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            None,
        );
        in_window(cx, h, |w, _| {
            let toggle = bounds(w, "conns-toggle");
            let label = text_bounds(w, &rust_i18n::t!("sidebar.connections"));
            assert_v_centers_aligned(&[("toggle", toggle), ("label", label)], 1.0);
            assert_inset(toggle, label, 0.0, "Connections label in its toggle");
            assert!(label.left() - toggle.left() >= px(crate::shell::scale::S3));
            let add = bounds(w, "add-conn");
            assert_v_centers_aligned(&[("connections toggle", toggle), ("+", add)], 0.5);
        });
    }

    /// The inline tab rename field: 24 px (H_COMPACT) high, centred in the tab row, inside
    /// it with a margin, wide enough for a typical name.
    /// (Radius R_SM and the 13 px font are set in `tab_label`; bounds do not show them.)
    #[gpui_kit::test]
    fn tab_rename_input_is_compact_and_centered_in_the_tab(cx: &mut TestAppContext) {
        use crate::shell::{Rename, scale};
        let (h, view) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            Some("d1"),
        );
        let id = in_window(cx, h, |window, cx| {
            view.update(cx, |l, cx| {
                let id = l.space().focused_tab_id();
                l.start_rename(Rename::Tab(id.clone()), window, cx);
                id
            })
        });
        for _ in 0..3 {
            crate::shell::ui_tests::frame(cx, h);
        }
        in_window(cx, h, |w, _| {
            dump_to_file(w, "tab-rename");
            let field = bounds(w, "tab-rename-input");
            let row = w
                .find(gpui_kit::SharedString::from(format!("tab-{id}")))
                .bounds();
            assert!(
                near(f32::from(field.size.height), scale::H_COMPACT, 0.5),
                "field height {:?}, want {}",
                field.size.height,
                scale::H_COMPACT
            );
            assert_v_centers_aligned(&[("tab row", row), ("rename field", field)], 0.5);
            assert_inset(row, field, scale::S2, "rename field in the tab row");
            assert!(
                f32::from(field.size.width) >= 120.,
                "field is {:?} wide, want at least 120",
                field.size.width
            );
            assert_clean(w, "tab-rename");
        });
    }

    fn sweep_after(
        cx: &mut TestAppContext,
        name: &str,
        act: impl FnOnce(
            &mut crate::shell::Locus,
            &mut Window,
            &mut gpui_kit::Context<crate::shell::Locus>,
        ),
    ) {
        let (h, view) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            Some("d1"),
        );
        in_window(cx, h, |window, cx| {
            view.update(cx, |l, cx| act(l, window, cx))
        });
        for _ in 0..3 {
            crate::shell::ui_tests::frame(cx, h);
        }
        in_window(cx, h, |w, _| {
            dump_to_file(w, name);
            assert_clean(w, name);
        });
    }

    #[gpui_kit::test]
    fn layout_sweep_printed_text(cx: &mut TestAppContext) {
        use crate::query::tab::{Message, MsgKind};
        sweep_after(cx, "messages-printed", |l, _, cx| {
            l.active_tab(cx).update(cx, |t, cx| {
                t.has_run = true;
                for index in 0..2 {
                    t.out.messages.push(Message {
                        index,
                        sql: Some("PRINT 'x'".into()),
                        kind: MsgKind::Affected(0),
                        elapsed: Default::default(),
                    });
                    t.out
                        .push_notice(format!("line 1\n{}", "long ".repeat(80)), false, false);
                }
                t.out.notices_dropped = 3;
                cx.notify();
            });
        });
    }

    #[gpui_kit::test]
    fn the_copy_button_sits_beside_the_hidden_output_count(cx: &mut TestAppContext) {
        let (h, view) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            Some("d1"),
        );
        in_window(cx, h, |_, cx| {
            let tab = view.read(cx).active_tab(cx);
            tab.update(cx, |t, cx| {
                t.has_run = true;
                t.out.messages.push(crate::query::tab::Message {
                    index: 0,
                    sql: Some("PRINT 'x'".into()),
                    kind: crate::query::tab::MsgKind::Affected(0),
                    elapsed: Default::default(),
                });
                for _ in 0..1003 {
                    t.out.push_notice("line".into(), false, false);
                }
                cx.notify();
            })
        });
        for _ in 0..3 {
            crate::shell::ui_tests::frame(cx, h);
        }
        in_window(cx, h, |w, _| {
            // The row is below 1,000 lines: scrolled out, but laid out.
            let row = bounds(w, "notices-more");
            let text = bounds(w, "notices-more-text");
            let button = bounds(w, "notices-copy");
            assert_v_centers_aligned(&[("text", text), ("button", button)], 0.5);
            assert!(button.left() > text.right() && button.right() <= row.right());
        });
        // Copies every line, the hidden ones too.
        let tab = cx.update(|cx| view.read(cx).active_tab(cx));
        let all = tab.read_with(cx, |t, _| t.out.all_notices());
        assert_eq!(all.lines().count(), 1003);
    }

    /// Opens a screen with `act` and checks that each (field, button beside it) pair is a
    /// 28 px field centred on its button.
    fn assert_fields_beside_buttons(
        cx: &mut TestAppContext,
        name: &str,
        pairs: &[(&'static str, &'static str)],
        act: impl FnOnce(
            &mut crate::shell::Locus,
            &mut Window,
            &mut gpui_kit::Context<crate::shell::Locus>,
        ),
    ) {
        let (h, view) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            Some("d1"),
        );
        in_window(cx, h, |window, cx| {
            view.update(cx, |l, cx| act(l, window, cx))
        });
        for _ in 0..3 {
            crate::shell::ui_tests::frame(cx, h);
        }
        in_window(cx, h, |w, _| {
            dump_to_file(w, name);
            for &(field_id, button_id) in pairs {
                let field = bounds(w, field_id);
                let button = bounds(w, button_id);
                let height = f32::from(field.size.height);
                assert!(
                    (height - crate::shell::scale::H_CONTROL).abs() <= 0.5,
                    "{field_id} is {height} px high"
                );
                assert_v_centers_aligned(&[(field_id, field), (button_id, button)], 0.5);
            }
        });
    }

    #[gpui_kit::test]
    fn saved_search_field_lines_up_with_its_buttons(cx: &mut TestAppContext) {
        assert_fields_beside_buttons(
            cx,
            "field-saved",
            &[("sq-search", "sq-import")],
            |l, w, cx| l.open_saved(w, cx),
        );
    }

    #[gpui_kit::test]
    fn find_fields_line_up_with_their_buttons(cx: &mut TestAppContext) {
        assert_fields_beside_buttons(
            cx,
            "field-find",
            &[
                ("find-input", "find-close"),
                ("replace-input", "replace-all"),
            ],
            |l, window, cx| {
                let tab = l.active_tab(cx);
                tab.update(cx, |t, cx| t.open_find(true, window, cx));
            },
        );
    }

    #[gpui_kit::test]
    fn mcp_port_field_lines_up_with_apply(cx: &mut TestAppContext) {
        assert_fields_beside_buttons(
            cx,
            "field-mcp-port",
            &[("mcp-port", "mcp-port-apply")],
            |l, w, cx| l.open_settings_mcp(w, cx),
        );
    }

    fn font_settings(ui: f32, editor: f32, grid: f32) -> locus_settings::Settings {
        locus_settings::Settings {
            font_size: Some(ui),
            editor_font_size: Some(editor),
            grid_font_size: Some(grid),
            reduce_motion: true,
            ..Default::default()
        }
    }

    /// Settings › Fonts, and the main window, at the smallest, default and largest sizes.
    #[gpui_kit::test]
    fn layout_sweep_font_sizes(cx: &mut TestAppContext) {
        for (ui, editor, grid) in [(12., 10., 10.), (14., 14., 13.), (16., 32., 24.)] {
            let name = format!("sweep-fonts-{ui}");
            sweep_after(cx, &format!("{name}-main"), |_, window, cx| {
                cx.set_global(crate::settings::AppSettings(font_settings(
                    ui, editor, grid,
                )));
                crate::shell::apply_theme(window, cx);
            });
            sweep_after(cx, &name, |l, window, cx| {
                cx.set_global(crate::settings::AppSettings(font_settings(
                    ui, editor, grid,
                )));
                crate::shell::apply_theme(window, cx);
                l.open_settings_fonts(window, cx);
            });
            // Leave the shared settings as the other tests expect them.
            cx.update(|cx| cx.set_global(crate::settings::AppSettings(Default::default())));
        }
    }

    /// Width `text` takes on one line in the interface font.
    fn natural_width(w: &mut Window, cx: &gpui_kit::App, text: &str, size: f32, bold: bool) -> f32 {
        use gpui_kit::component::ActiveTheme as _;
        let mut font = gpui_kit::font(cx.theme().font_family.clone());
        if bold {
            font.weight = gpui_kit::FontWeight::SEMIBOLD;
        }
        let run = gpui_kit::TextRun {
            len: text.len(),
            font,
            color: Default::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = w.text_system().layout_line(text, px(size), &[run], None);
        f32::from(line.width)
    }

    /// Short column names and the result tab are never cut, at the smallest, default and
    /// largest fonts.
    #[test]
    fn short_labels_are_whole_at_every_font_size() {
        use locus_core::connection::db::ColumnMeta;
        for (ui, grid) in [(12., 10.), (14., 13.), (16., 15.), (16., 24.)] {
            crate::shell::ui_tests::with_fallback_text(|cx| {
                let (h, view) = locus(
                    cx,
                    1180.,
                    vec![sqlite("d1", "demo", Env::Dev)],
                    &["d1"],
                    Some("d1"),
                );
                let names = ["id", "note", "amount", "客戶名稱"];
                in_window(cx, h, |window, cx| {
                    cx.set_global(crate::settings::AppSettings(font_settings(ui, 14., grid)));
                    crate::shell::apply_theme(window, cx);
                    let cols = |ty: &str| -> Vec<ColumnMeta> {
                        names
                            .iter()
                            .map(|n| ColumnMeta {
                                name: (*n).into(),
                                type_name: ty.into(),
                                nullable: None,
                                origin: None,
                            })
                            .collect()
                    };
                    let tab = view.read(cx).active_tab(cx);
                    tab.update(cx, |t, cx| t.test_push_columns(cols(""), window, cx));
                    let table = tab.read(cx).current_table().unwrap().clone();
                    table.update(cx, |t, cx| t.refresh(cx));
                });
                for _ in 0..4 {
                    crate::shell::ui_tests::frame(cx, h);
                }
                in_window(cx, h, |w, cx| {
                    dump_to_file(w, &format!("whole-labels-{ui}-{grid}"));
                    for (i, n) in names.iter().enumerate() {
                        let got = f32::from(w.find(("th-name", i)).bounds().size.width);
                        let want = natural_width(w, cx, n, grid, false);
                        assert!(got + 0.5 >= want, "{ui}/{grid} {n}: {got} of {want}");
                    }
                    let data = rust_i18n::t!("rt.data").to_string();
                    let got = f32::from(text_bounds(w, &data).size.width);
                    let want = natural_width(w, cx, &data, ui, true);
                    assert!(got + 0.5 >= want, "{ui} {data}: {got} of {want}");
                    // The Run button gives its shortcut's room to the connection state.
                    let hint = texts(w)
                        .iter()
                        .any(|t| t.visible() && t.text() == "Ctrl+Enter");
                    assert_eq!(hint, ui < 16., "{ui}: shortcut beside Run");
                });
                cx.update(|cx| cx.set_global(crate::settings::AppSettings(Default::default())));
            });
        }
    }

    /// Settings › Fonts: the controls of a place end on one line, and each stepper is a row
    /// of buttons centred on its value.
    #[gpui_kit::test]
    fn font_controls_line_up(cx: &mut TestAppContext) {
        let (h, view) = locus(cx, 1300., vec![], &[], None);
        in_window(cx, h, |window, cx| {
            view.update(cx, |l, cx| l.open_settings_fonts(window, cx))
        });
        for _ in 0..3 {
            crate::shell::ui_tests::frame(cx, h);
        }
        in_window(cx, h, |w, _| {
            for p in ["editor", "grid", "ui"] {
                let id = |s: &str| gpui_kit::SharedString::from(format!("{s}-{p}"));
                let family = w.find(id("font")).bounds();
                let less = w.find(id("size-less")).bounds();
                let value = w.find(id("size")).bounds();
                let more = w.find(id("size-more")).bounds();
                assert!((family.right() - more.right()).abs() <= px(0.5), "{p}");
                assert_v_centers_aligned(&[("less", less), ("value", value), ("more", more)], 0.5);
            }
        });
    }

    /// Automatic sweep: the main window with a query tab.
    #[gpui_kit::test]
    fn sweep_main_window(cx: &mut TestAppContext) {
        sweep_after(cx, "sweep-main", |_, _, _| {});
        sweep_after(cx, "sweep-tab-search", |l, window, cx| {
            l.toggle_tab_search(window, cx)
        });
    }

    /// .sql files dragged from the OS onto the window: one tab per file, titled with the
    /// file name, holding the text, with SQL highlighting. A .csv in the same drop is ignored.
    #[gpui_kit::test]
    fn dropped_sql_files_open_in_new_tabs(cx: &mut TestAppContext) {
        use gpui_kit::{ExternalPaths, FileDropEvent, PlatformInput, point};
        let dir = std::env::temp_dir().join(format!("locus-drop-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = dir.join("alpha.sql");
        let b = dir.join("Beta.SQL");
        let c = dir.join("data.csv");
        std::fs::write(&a, "\u{FEFF}select 1;").unwrap();
        std::fs::write(&b, "select 2;").unwrap();
        std::fs::write(&c, "x,y\n1,2\n").unwrap();
        let (h, view) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            Some("d1"),
        );
        let before = cx.update(|cx| view.read(cx).space().tabs.len());
        // The drop lands on the sidebar (outside the main card): the whole window accepts it.
        let pos = point(px(40.), px(300.));
        let paths = ExternalPaths([a, b, c].into_iter().collect());
        in_window(cx, h, |window, cx| {
            for ev in [
                FileDropEvent::Entered {
                    position: pos,
                    paths,
                },
                FileDropEvent::Pending { position: pos },
                FileDropEvent::Submit { position: pos },
            ] {
                window.dispatch_event(PlatformInput::FileDrop(ev), cx);
            }
        });
        for _ in 0..4 {
            crate::shell::ui_tests::frame(cx, h);
        }
        cx.update(|cx| {
            let l = view.read(cx);
            let tabs = &l.space().tabs;
            assert_eq!(tabs.len(), before + 2, "one tab per .sql file");
            let new: Vec<_> = tabs[before..]
                .iter()
                .map(|t| {
                    let t = t.read(cx);
                    let ed = t.editor.read(cx);
                    (
                        t.display_title(cx),
                        ed.state.read(cx).value().to_string(),
                        ed.plain,
                    )
                })
                .collect();
            assert_eq!(
                new,
                vec![
                    ("alpha.sql".to_string(), "select 1;".to_string(), false),
                    ("Beta.SQL".to_string(), "select 2;".to_string(), false),
                ]
            );
            let active = l.active_tab(cx).read(cx);
            assert_eq!(
                active.display_title(cx),
                "Beta.SQL",
                "the last file is shown"
            );
        });
        in_window(cx, h, |w, _| {
            dump_to_file(w, "drop-sql");
            assert_clean(w, "drop-sql");
        });
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Automatic sweep: a table view (filter bar and grid).
    #[gpui_kit::test]
    fn sweep_tabs_of_many_connections(cx: &mut TestAppContext) {
        use locus_core::workspace::groups::Group;
        let conns = vec![
            sqlite("p1", "訂單 Production 主資料庫與備援節點的連線", Env::Prod),
            sqlite("d1", "demo", Env::Dev),
        ];
        let (h, view) = locus(cx, 1300., conns, &["p1", "d1"], Some("p1"));
        in_window(cx, h, |window, cx| {
            view.update(cx, |l, cx| {
                for c in ["p1", "d1", "d1", "p1"] {
                    l.new_tab_on(Some(c.into()), window, cx);
                }
                // A split of both, listed under d1.
                let ids: Vec<String> = l
                    .space()
                    .tabs
                    .iter()
                    .map(|t| t.read(cx).id.clone())
                    .collect();
                l.space_mut().groups.0.push(Group {
                    id: "g".into(),
                    panes: ids[3..].to_vec(),
                    focus: ids[3].clone(),
                    open: true,
                    layout: None,
                    zoom: false,
                });
            })
        });
        for name in ["sweep-tab-groups", "sweep-tab-groups-off"] {
            for _ in 0..3 {
                crate::shell::ui_tests::frame(cx, h);
            }
            in_window(cx, h, |w, cx| {
                dump_to_file(w, name);
                assert_clean(w, name);
                for tag in w.find_all("tab-prod") {
                    assert!(
                        f32::from(tag.bounds().right()) < 270.,
                        "{name}: PROD tag cut off"
                    );
                }
                if name == "sweep-tab-groups" {
                    // The line hangs from the dot; the tabs stand under the name.
                    let at = |id: ElementId| w.find(id).bounds();
                    let first = view.read(cx).listed_tabs(cx)[0].1.read(cx).id.clone();
                    let dot = at(("tab-group-dot", 0usize).into());
                    let line = at(("tab-group-line", 0usize).into());
                    let off = f32::from(dot.center().x - line.center().x).abs();
                    assert!(off <= 0.5, "line {off} px beside its dot");
                    assert!(line.top() >= dot.bottom(), "the line runs into the dot");
                    let icon = at(gpui_kit::SharedString::from(format!("tab-icon-{first}")).into());
                    let head = at(("tab-group-name", 0usize).into());
                    assert_left_aligned(&[("name", head), ("tab icon", icon)], 0.5);
                    let row = at(gpui_kit::SharedString::from(format!("tab-{first}")).into());
                    assert!(row.left() > line.right(), "a tab lies on the line");
                    assert_v_centers_aligned(
                        &[
                            ("dot", dot),
                            ("name", head),
                            ("chevron", at(("tab-group-chevron", 0usize).into())),
                        ],
                        0.6,
                    );
                }
            });
            cx.update(|cx| view.update(cx, |l, cx| l.toggle_tabs_by_conn(cx)));
        }
    }

    #[gpui_kit::test]
    fn sweep_table_view(cx: &mut TestAppContext) {
        sweep_after(cx, "sweep-table-view", |l, window, cx| {
            l.add_table_view("d1".into(), "main".into(), "users".into(), window, cx);
        });
    }

    /// Editable Structure > Columns grid with pending-changes bar: sweep + alignment
    /// checks (pending-bar buttons vertically centred, row cells vertically centred).
    #[gpui_kit::test]
    fn sweep_structure_columns_grid_and_pending_bar(cx: &mut TestAppContext) {
        use locus_core::connection::db::{
            Driver, Outcome, QueryHandle, QueryOptions, StructColumn, TableStructure,
        };
        use locus_core::connection::driver::DriverHandle;
        use locus_core::connection::store::{DbKind, SavedConnection};
        use std::sync::Arc;

        struct MysqlStub;
        impl Driver for MysqlStub {
            fn kind(&self) -> &'static str {
                "mysql"
            }
            fn quote_identifier(&self, name: &str) -> String {
                format!("`{}`", name.replace('`', "``"))
            }
            fn query(&self, _: String, _: QueryOptions) -> QueryHandle {
                locus_core::connection::db::finished(Outcome::Done { rows: 0 })
            }
            fn kill_session(&self, _: u64) -> QueryHandle {
                locus_core::connection::db::finished(Outcome::Done { rows: 0 })
            }
        }
        let mysql = SavedConnection {
            kind: DbKind::Mysql,
            id: "m1".into(),
            name: "mysql".into(),
            host: "127.0.0.1".into(),
            port: 3306,
            user: "u".into(),
            database: Some("shop".into()),
            tls: Default::default(),
            allow_legacy_certs: false,
            program: None,
            color: None,
            icon: None,
            env: Env::Dev,
            read_only: false,
            ssh: None,
            mcp: None,
        };
        let (h, view) = locus(cx, 1300., vec![mysql], &["m1"], Some("m1"));
        in_window(cx, h, |window, cx| {
            view.update(cx, |l, cx| {
                *l.pool.slot("m1").try_lock().unwrap() = Some(Arc::new(DriverHandle::from_driver(
                    DbKind::Mysql,
                    MysqlStub,
                )));
                l.open_structure("m1".into(), "shop".into(), "items".into(), window, cx);
            });
        });
        for _ in 0..2 {
            crate::shell::ui_tests::frame(cx, h);
        }
        in_window(cx, h, |_window, cx| {
            view.update(cx, |l, cx| {
                let tab = l.active_tab(cx);
                tab.update(cx, |t, cx| {
                    if let Some(s) = t.structure.as_mut() {
                        let st = Arc::new(TableStructure {
                            columns: vec![
                                StructColumn {
                                    name: "id".into(),
                                    type_name: "int".into(),
                                    nullable: false,
                                    default: None,
                                    primary_key: true,
                                    auto_increment: true,
                                    comment: None,
                                    extra: None,
                                },
                                StructColumn {
                                    name: "title".into(),
                                    type_name: "varchar(255)".into(),
                                    nullable: false,
                                    default: Some("untitled".into()),
                                    primary_key: false,
                                    auto_increment: false,
                                    comment: Some("item title".into()),
                                    extra: None,
                                },
                            ],
                            ..Default::default()
                        });
                        s.editor
                            .reseed(locus_core::util::copyfmt::Dialect::Mysql, &st);
                        s.editor.rows[1].col.name = "heading".into();
                        s.editor.rows[1].col.type_sql = "text".into();
                        s.editor.append_new_row();
                        s.editor.rows.last_mut().unwrap().col.name = "notes".into();
                        s.data = crate::structure::Load::Ready(st);
                    }
                    t.sync_structure_dirty(cx);
                    cx.notify();
                });
            });
        });
        for _ in 0..3 {
            crate::shell::ui_tests::frame(cx, h);
        }
        in_window(cx, h, |w, _| {
            dump_to_file(w, "sweep-structure-columns-grid");
            assert_clean(w, "sweep-structure-columns-grid");

            let bar = bounds(w, "st-pending-bar");
            let discard = bounds(w, "st-discard");
            let view_sql = bounds(w, "st-view-sql");
            let apply = bounds(w, "st-apply");
            assert_v_centers_aligned(
                &[
                    ("bar", bar),
                    ("discard", discard),
                    ("view_sql", view_sql),
                    ("apply", apply),
                ],
                0.5,
            );

            let row1 = bounds(w, "st-col-row-1");
            let menu1 = bounds(w, "st-col-menu-1");
            let null1 = bounds(w, "st-col-null-cell-1");
            assert_v_centers_aligned(&[("row1", row1), ("menu1", menu1), ("null1", null1)], 0.5);
        });
    }

    #[gpui_kit::test]
    fn ui_inspect_structure_type_picker_sections(cx: &mut TestAppContext) {
        use crate::structure::type_picker::{PgTypeKind, PickerEntry, TypeSource};
        use locus_core::connection::db::{StructColumn, TableStructure};
        use locus_core::connection::store::DbKind;
        use std::sync::Arc;

        let mut pg = crate::shell::ui_tests::sqlite("pg1", "pg", Env::Dev);
        pg.kind = DbKind::Postgres;
        pg.host = "127.0.0.1".into();
        pg.port = 5432;
        pg.database = Some("app".into());
        let (h, view) = locus(cx, 1300., vec![pg], &["pg1"], Some("pg1"));
        in_window(cx, h, |window, cx| {
            view.update(cx, |l, cx| {
                l.open_structure("pg1".into(), "public".into(), "items".into(), window, cx);
                let tab = l.active_tab(cx);
                tab.update(cx, |t, cx| {
                    if let Some(s) = t.structure.as_mut() {
                        let st = Arc::new(TableStructure {
                            columns: vec![StructColumn {
                                name: "title".into(),
                                type_name: "integer".into(),
                                nullable: false,
                                default: None,
                                primary_key: false,
                                auto_increment: false,
                                comment: None,
                                extra: None,
                            }],
                            ..Default::default()
                        });
                        s.editor
                            .reseed(locus_core::util::copyfmt::Dialect::Postgres, &st);
                        s.editor.cached_udts = Some(vec![
                            PickerEntry {
                                label: "citext_x".into(),
                                source: TypeSource::Extension("citext".into()),
                            },
                            PickerEntry {
                                label: "mood_x".into(),
                                source: TypeSource::User(PgTypeKind::Enum),
                            },
                            PickerEntry {
                                label: r#""analytics_reporting"."very_long_x_composite_type_name_for_truncation""#.into(),
                                source: TypeSource::User(PgTypeKind::Composite),
                            },
                        ]);
                        s.data = crate::structure::Load::Ready(st);
                    }
                    cx.notify();
                });
            });
        });
        for _ in 0..2 {
            crate::shell::ui_tests::frame(cx, h);
        }
        in_window(cx, h, |window, cx| {
            view.update(cx, |l, cx| {
                let tab = l.active_tab(cx);
                tab.update(cx, |t, cx| {
                    let row_id = t.structure.as_ref().unwrap().editor.rows[0].id;
                    t.start_structure_cell_edit(
                        row_id,
                        crate::structure::columns_editor::ColField::Type,
                        window,
                        cx,
                    );
                });
            });
        });
        crate::shell::ui_tests::frame(cx, h);
        in_window(cx, h, |w, cx| {
            w.click("st-col-type-drop", cx);
        });
        for _ in 0..2 {
            crate::shell::ui_tests::frame(cx, h);
        }
        // Check initial open state (`Common` header left-aligned with row text).
        in_window(cx, h, |w, _| {
            dump_to_file(w, "sweep-structure-type-menu");
            assert_clean(w, "sweep-structure-type-menu");
            let sec_hdr = text_bounds(w, rust_i18n::t!("structure.type_sec_common").as_ref());
            let first_row = bounds(w, "st-col-type-item-label-0-0");
            assert_left_aligned(&[("common_header", sec_hdr), ("row_text", first_row)], 0.5);
        });

        // Filter to `"x"` so Common (`text`), Extensions (`citext_x`), and This database
        // (`mood_x`, `very_long_x_...`) all fit in the menu together, then check header
        // left-alignment and right-aligned tags (including long-name truncation).
        in_window(cx, h, |window, cx| {
            view.update(cx, |l, cx| {
                let tab = l.active_tab(cx);
                tab.update(cx, |t, cx| {
                    if let Some(s) = t.structure.as_ref()
                        && let Some(crate::structure::columns_editor::ActiveCellEdit::Type {
                            picker,
                            ..
                        }) = &s.editor.editing
                    {
                        picker.list.update(cx, |list, cx| {
                            list.set_query("x", window, cx);
                        });
                    }
                });
            });
        });
        for _ in 0..2 {
            crate::shell::ui_tests::frame(cx, h);
        }
        in_window(cx, h, |w, _| {
            dump_to_file(w, "sweep-structure-type-menu-filtered");
            assert_clean(w, "sweep-structure-type-menu-filtered");

            let menu_b = bounds(w, "st-col-type-menu");
            let common_hdr = text_bounds(w, rust_i18n::t!("structure.type_sec_common").as_ref());
            let ext_hdr = text_bounds(w, rust_i18n::t!("structure.type_sec_extensions").as_ref());
            let db_hdr = text_bounds(w, rust_i18n::t!("structure.type_sec_database").as_ref());
            let common_row = bounds(w, "st-col-type-item-label-0-0");
            let ext_row = bounds(w, "st-col-type-item-label-1-0");
            let db_row = bounds(w, "st-col-type-item-label-2-1");
            assert_left_aligned(
                &[
                    ("common_header", common_hdr),
                    ("ext_header", ext_hdr),
                    ("db_header", db_hdr),
                    ("common_text", common_row),
                    ("ext_text", ext_row),
                    ("db_text", db_row),
                ],
                0.5,
            );

            let ext_tag = bounds(w, "st-col-type-item-tag-1-0");
            let db_tag_enum = bounds(w, "st-col-type-item-tag-2-0");
            let db_tag_long = bounds(w, "st-col-type-item-tag-2-1");
            assert!(
                f32::from(db_tag_long.right()) <= f32::from(menu_b.right()),
                "long type name pushed tag out: tag={db_tag_long:?}, menu={menu_b:?}"
            );
            assert_right_aligned(
                &[
                    ("ext_tag", ext_tag),
                    ("db_tag_enum", db_tag_enum),
                    ("db_tag_long", db_tag_long),
                ],
                0.5,
            );
        });
    }

    /// Automatic sweep: the settings page.
    #[gpui_kit::test]
    fn sweep_settings(cx: &mut TestAppContext) {
        sweep_after(cx, "sweep-settings", |l, window, cx| {
            l.open_settings(window, cx)
        });
    }

    /// Settings › About with `updates` as the app's update state: the window, after layout.
    fn about_window(
        cx: &mut TestAppContext,
        name: &str,
        updates: crate::update::Updates,
    ) -> gpui_kit::AnyWindowHandle {
        cx.update(|cx| {
            updates.set_global_for_test(cx);
        });
        let (h, view) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            Some("d1"),
        );
        in_window(cx, h, |window, cx| {
            view.update(cx, |l, cx| l.open_settings_about(window, cx))
        });
        for _ in 0..3 {
            crate::shell::ui_tests::frame(cx, h);
        }
        in_window(cx, h, |w, _| {
            dump_to_file(w, name);
        });
        h
    }

    /// A long Markdown body, so the notes card has to scroll.
    fn long_notes() -> locus_core::update::update::Latest {
        let mut body = String::from("## Features\n\n");
        for i in 0..40 {
            body.push_str(&format!(
                "- **Item {i}**: something that changed, in one line\n"
            ));
        }
        locus_core::update::update::Latest {
            version: "99.0.0".into(),
            url: "https://github.com/sao-coding/locus/releases/tag/v99.0.0".into(),
            body: Some(body),
            date: Some("2026-12-01".into()),
        }
    }

    /// About: hero and support row start at the page content's left edge, the buttons are
    /// 28 px high and share one centre line, the version pill and its badge too, and the
    /// notes card grows to about 280 px and no further, in every state the page has.
    #[gpui_kit::test]
    fn about_hero_support_and_notes_layout(cx: &mut TestAppContext) {
        use crate::update::{Dl, Status, Updates};
        use locus_core::update::update::Install;
        let states = [
            (
                "about-up-to-date",
                Updates::for_test(Install::Installer, None, Dl::Idle)
                    .with_notes(Some(long_notes()), Status::UpToDate),
                true,
            ),
            (
                "about-update-available",
                Updates::for_test(Install::Installer, Some("99.0.0"), Dl::Idle)
                    .with_notes(Some(long_notes()), Status::UpToDate),
                true,
            ),
            (
                "about-offline",
                Updates::for_test(Install::Installer, None, Dl::Idle)
                    .with_notes(None, Status::Failed("offline".into())),
                false,
            ),
        ];
        for (name, updates, has_notes) in states {
            let h = about_window(cx, name, updates);
            in_window(cx, h, |w, _| {
                assert_clean(w, name);
                let content = bounds(w, "settings-content");
                let hero = bounds(w, "about-hero");
                let support = bounds(w, "about-support");
                let notes = bounds(w, "about-notes");
                assert_left_aligned(
                    &[
                        ("content", content),
                        ("hero", hero),
                        ("support", support),
                        ("notes", notes),
                    ],
                    0.5,
                );
                assert_left_aligned(&[("hero", hero), ("logo", bounds(w, "about-logo"))], 0.5);
                assert_eq!(f32::from(bounds(w, "about-logo").size.height), 56.);
                assert!(hero.bottom() <= support.top(), "hero above the support row");

                // The three buttons: 28 px, one centre line, the copy on it too.
                let ids = ["about-star", "about-github", "about-issues"];
                let btns: Vec<_> = ids.iter().map(|id| (*id, bounds(w, id))).collect();
                for (id, b) in &btns {
                    assert_eq!(f32::from(b.size.height), 28., "{id} is 28 px high");
                }
                assert_v_centers_aligned(&btns, 0.5);
                assert_v_centers_aligned(
                    &[
                        ("star", bounds(w, "about-star")),
                        ("copy", bounds(w, "about-support-text")),
                    ],
                    1.0,
                );
                let strip = bounds(w, "about-support-buttons");
                assert!(
                    strip.right() <= support.right() + px(0.5),
                    "buttons inside the row"
                );
                assert!(
                    strip.top() - support.top() >= px(8.)
                        && support.bottom() - strip.bottom() >= px(8.),
                    "buttons keep 8 px above and below"
                );

                // The version pill and the badge share a centre line.
                let pill = bounds(w, "about-version");
                if name == "about-offline" {
                    assert!(
                        w.find_all("about-badge").is_empty(),
                        "no badge while unknown"
                    );
                } else {
                    let badge = bounds(w, "about-badge");
                    assert_v_centers_aligned(&[("pill", pill), ("badge", badge)], 0.5);
                    assert!(badge.left() > pill.right(), "badge after the pill");
                }

                // The notes card never outgrows 280 px (+ its 1 px borders).
                let card = bounds(w, "about-notes-card");
                assert_inset(content, card, 0., "notes card in the page");
                let h = f32::from(card.size.height);
                if has_notes {
                    assert!(
                        (278.0..=283.0).contains(&h),
                        "scrolling card is {h} px high"
                    );
                } else {
                    assert!(h < 120., "message card is {h} px high");
                }
                let link = bounds(w, "about-notes-open");
                assert_eq!(f32::from(link.size.height), 24., "compact link button");
                assert!(link.right() <= content.right() + px(0.5));
            });
        }
    }

    /// Empty state: welcome card with "新增連線" button, paste-URL input, and 3 shortcut rows.
    #[gpui_kit::test]
    fn welcome_card_layout_and_primary_action(cx: &mut TestAppContext) {
        let (h, view) = locus(cx, 1300., vec![], &[], None);
        for _ in 0..3 {
            crate::shell::ui_tests::frame(cx, h);
        }
        in_window(cx, h, |w, cx| {
            dump_to_file(w, "welcome");
            assert_clean(w, "welcome");
            let card = bounds(w, "welcome-card");
            let add = bounds(w, "welcome-add");
            let url = bounds(w, "welcome-url");
            let open = bounds(w, "welcome-open");
            let pal = bounds(w, "welcome-palette");
            let cfg = bounds(w, "welcome-settings");
            // Primary button centered horizontally in the card.
            assert!(
                (f32::from(add.center().x) - f32::from(card.center().x)).abs() <= 1.0,
                "add button centered in card: add={add:?} card={card:?}"
            );
            assert!(add.bottom() < url.top(), "button above URL input");
            assert!(url.bottom() < open.top(), "URL input above shortcuts");
            assert_left_aligned(
                &[("url", url), ("open", open), ("pal", pal), ("cfg", cfg)],
                0.5,
            );
            assert_right_aligned(
                &[("url", url), ("open", open), ("pal", pal), ("cfg", cfg)],
                0.5,
            );
            w.click("welcome-add", cx);
        });
        crate::shell::ui_tests::frame(cx, h);
        let opened = cx.update(|cx| view.read(cx).form.is_some());
        assert!(opened, "clicking 新增連線 opens the connection form");
    }

    /// New connection dialog: sweep + 4-column grid, host/port, user/password, footer alignments.
    #[gpui_kit::test]
    fn new_connection_dialog_grid_and_footer_alignments(cx: &mut TestAppContext) {
        let (h, view) = locus(
            cx,
            1300.,
            vec![sqlite("other", "192.168.0.11", Env::Dev)],
            &[],
            None,
        );
        in_window(cx, h, |window, cx| {
            view.update(cx, |l, cx| l.open_form(None, window, cx));
        });
        for _ in 0..3 {
            crate::shell::ui_tests::frame(cx, h);
        }
        in_window(cx, h, |w, cx| {
            dump_to_file(w, "new-conn");
            assert_clean(w, "new-conn");

            let form = bounds(w, "conn-form");
            let header = bounds(w, "conn-header");
            let rail = bounds(w, "conn-rail");
            let footer = bounds(w, "conn-footer");
            let url = bounds(w, "conn-url");
            let name = bounds(w, "conn-name");
            let env = bounds(w, "conn-env");
            let host = bounds(w, "conn-host");
            let port = bounds(w, "conn-port");
            let user = bounds(w, "conn-user");
            let pw = bounds(w, "conn-password");
            let db = bounds(w, "conn-database");
            let test_btn = bounds(w, "test");
            let cancel_btn = bounds(w, "cancel");
            let save_btn = bounds(w, "save");

            // Left edges of full/first-col fields match.
            assert_left_aligned(
                &[
                    ("url", url),
                    ("name", name),
                    ("env", env),
                    ("host", host),
                    ("user", user),
                    ("db", db),
                ],
                0.5,
            );
            // Right edges of full/last-col fields match.
            assert_right_aligned(
                &[
                    ("url", url),
                    ("name", name),
                    ("env", env),
                    ("port", port),
                    ("pw", pw),
                    ("db", db),
                ],
                0.5,
            );
            // Host (3 cols) + Port (1 col).
            assert_v_centers_aligned(&[("host", host), ("port", port)], 0.5);
            assert!(host.right() < port.left(), "host left of port");
            assert!(
                f32::from(host.size.width) > f32::from(port.size.width) * 2.5,
                "host 3 cols vs port 1 col: host={host:?} port={port:?}"
            );
            // User (2 cols) + Password (2 cols).
            assert_v_centers_aligned(&[("user", user), ("pw", pw)], 0.5);
            assert!(user.right() < pw.left(), "user left of password");
            assert!(
                (f32::from(user.size.width) - f32::from(pw.size.width)).abs() <= 1.0,
                "user/pw equal width: user={user:?} pw={pw:?}"
            );
            // Full-bleed header, rail, and footer.
            assert_left_aligned(
                &[
                    ("form", form),
                    ("header", header),
                    ("rail", rail),
                    ("footer", footer),
                ],
                0.5,
            );
            assert_right_aligned(
                &[("form", form), ("header", header), ("footer", footer)],
                0.5,
            );
            assert_v_centers_aligned(
                &[
                    ("test", test_btn),
                    ("cancel", cancel_btn),
                    ("save", save_btn),
                ],
                0.5,
            );
            assert!(test_btn.right() < cancel_btn.left(), "test on left");
            assert!(cancel_btn.right() < save_btn.left(), "cancel before save");

            // Switch to 正式 (Prod) and verify clean single-line hint.
            w.click("conn-env-4", cx);
        });
        for _ in 0..2 {
            crate::shell::ui_tests::frame(cx, h);
        }
        in_window(cx, h, |w, _| {
            dump_to_file(w, "new-conn-prod");
            assert_clean(w, "new-conn-prod");
            let hint = bounds(w, "env-hint");
            assert!(
                hint.size.height <= px(24.),
                "prod env hint stays single-line: {hint:?}"
            );
        });
    }

    /// A deliberately broken row: the sweep must report it.
    struct Broken;
    impl gpui_kit::Render for Broken {
        fn render(
            &mut self,
            _: &mut Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            use gpui_kit::base::TestTextExt as _;
            use gpui_kit::{
                InteractiveElement as _, ParentElement as _, Styled as _, TestSupportExt as _, div,
            };
            div().p(px(10.)).child(
                div()
                    .id("bad-row")
                    .flex()
                    .items_start() // text pinned to the top: off-centre
                    .h(px(32.))
                    .w(px(200.))
                    .child(div().id("bad-a").w(px(60.)).h(px(20.)).test_support())
                    // pulled left onto `bad-a`: overlap
                    .child(
                        div()
                            .id("bad-b")
                            .ml(px(-8.))
                            .w(px(60.))
                            .h(px(20.))
                            .test_support(),
                    )
                    .child(div().text_size(px(12.)).child("Hi").test_text("Hi"))
                    .test_support(),
            )
        }
    }

    #[test]
    fn sweep_reports_overlap_and_off_centre_text() {
        crate::shell::ui_tests::with_fallback_text(|cx| {
            let (h, _) = crate::shell::ui_tests::open(cx, 400., 100., |_, cx| {
                gpui_kit::AppContext::new(cx, |_| Broken)
            });
            in_window(cx, h, |w, _| {
                let issues = sweep(w, 40., 1.);
                println!("{issues:#?}");
                assert!(
                    issues.iter().any(|i| i.starts_with("overlap")
                        && i.contains("bad-a")
                        && i.contains("bad-b")),
                    "{issues:#?}"
                );
                assert!(
                    issues
                        .iter()
                        .any(|i| i.starts_with("off-centre") && i.contains("\"Hi\"")),
                    "{issues:#?}"
                );
            });
        });
    }

    /// Unified button design system checks across main toolbar, results strip, sidebar,
    /// delete confirm dialog, settings, git panel, and theme radius.
    #[gpui_kit::test]
    fn buttons_match_design_system_across_screens(cx: &mut TestAppContext) {
        use gpui_kit::component::ActiveTheme as _;
        crate::shell::btn::inspect::clear();
        let (h, view) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            Some("d1"),
        );
        // Push results so the results strip buttons render too.
        in_window(cx, h, |window, cx| {
            let tab = view.read(cx).active_tab(cx);
            tab.update(cx, |t, cx| {
                t.test_push_results(&[("users", 12), ("orders", 5)], window, cx)
            });
        });
        for _ in 0..3 {
            crate::shell::ui_tests::frame(cx, h);
        }
        in_window(cx, h, |w, cx| {
            // Theme radius for inputs/selects matches button radius (R_SM = 6 px).
            assert_eq!(
                cx.theme().radius,
                px(crate::shell::scale::R_SM),
                "theme radius must be 6 px"
            );
            assert_clean(w, "main+results");

            // Main toolbar buttons share one vertical center.
            let toolbar_items: Vec<(&str, Bounds<Pixels>)> = [
                "toggle-sidebar",
                "conn-picker",
                "run-split",
                "explain",
                "format",
                "find",
                "header-save",
                "panel-toggle",
            ]
            .into_iter()
            .filter_map(|id| w.try_find(id).map(|e| (id, e.bounds())))
            .collect();
            assert!(toolbar_items.len() >= 6, "toolbar items: {toolbar_items:?}");
            assert_v_centers_aligned(&toolbar_items, 0.5);

            // Results strip: result tabs and strip action buttons share one vertical center.
            let mut strip_items: Vec<(&str, Bounds<Pixels>)> =
                ["relations", "structure", "copy-as", "export", "tools-more"]
                    .into_iter()
                    .filter_map(|id| w.try_find(id).map(|e| (id, e.bounds())))
                    .collect();
            if let Some((_, tab_b)) = result_tabs(w).into_iter().next() {
                strip_items.push(("rtab-0", tab_b));
            }
            if strip_items.len() >= 2 {
                assert_v_centers_aligned(&strip_items, 0.5);
            }

            // Sidebar header buttons align with their section toggles and are compact 24x24.
            assert_v_centers_aligned(
                &[
                    ("conns-toggle", bounds(w, "conns-toggle")),
                    ("add-conn", bounds(w, "add-conn")),
                ],
                0.5,
            );
            assert_v_centers_aligned(
                &[
                    ("tabs-label", text_bounds(w, &rust_i18n::t!("sidebar.tabs"))),
                    ("new-tab-position", bounds(w, "new-tab-position")),
                    ("tab-search", bounds(w, "tab-search")),
                ],
                1.0,
            );
        });

        // Open delete-connection confirm dialog: [Secondary Cancel] [Danger Delete], 8 px gap.
        in_window(cx, h, |window, cx| {
            view.update(cx, |l, cx| {
                l.confirm_delete_connection("d1".into(), window, cx)
            });
        });
        for _ in 0..2 {
            crate::shell::ui_tests::frame(cx, h);
        }
        in_window(cx, h, |w, _| {
            assert_clean(w, "delete-conn-confirm");
            let cancel = bounds(w, "del-conn-cancel");
            let ok = bounds(w, "del-conn-ok");
            assert_v_centers_aligned(&[("del-conn-cancel", cancel), ("del-conn-ok", ok)], 0.5);
            assert!(cancel.right() < ok.left(), "cancel left of delete");
            let gap = f32::from(ok.left() - cancel.right());
            assert!(
                (gap - crate::shell::scale::S4).abs() <= 0.5,
                "dialog footer gap {gap} px != 8 px"
            );
        });

        // Open Git panel and verify its buttons.
        in_window(cx, h, |window, cx| {
            use gpui_kit::component::WindowExt as _;
            window.close_dialog(cx);
            view.update(cx, |l, cx| {
                l.set_right_panel(Some(locus_core::workspace::spaces::RightPanel::Git), cx)
            });
        });
        for _ in 0..2 {
            crate::shell::ui_tests::frame(cx, h);
        }
        in_window(cx, h, |w, _| {
            assert_clean(w, "git-panel");
        });
    }

    /// Loading state replaces the icon in place (or overlays a centered spinner for label-only
    /// buttons) without changing the button's width.
    #[gpui_kit::test]
    fn loading_button_keeps_constant_width(cx: &mut TestAppContext) {
        use crate::shell::btn;
        struct LoadHost {
            loading: bool,
        }
        impl gpui_kit::Render for LoadHost {
            fn render(
                &mut self,
                _: &mut Window,
                _: &mut gpui_kit::Context<Self>,
            ) -> impl IntoElement {
                gpui_kit::component::h_flex()
                    .p(px(16.))
                    .gap(px(8.))
                    .items_center()
                    .child(
                        btn::secondary("load-with-icon")
                            .icon(crate::shell::icons::icon("refresh"))
                            .label("Test connection")
                            .loading(self.loading),
                    )
                    .child(
                        btn::primary("load-label-only")
                            .label("Compile")
                            .loading(self.loading),
                    )
                    .child(
                        btn::icon("load-icon-only", crate::shell::icons::icon("refresh"))
                            .loading(self.loading),
                    )
            }
        }
        let (h, host) = crate::shell::ui_tests::open(cx, 500., 100., |_, cx| {
            cx.new(|_| LoadHost { loading: false })
        });
        let (w_icon_idle, w_label_idle, w_sq_idle) = in_window(cx, h, |w, _| {
            assert_buttons_clean(w, "loading-idle");
            (
                f32::from(bounds(w, "load-with-icon").size.width),
                f32::from(bounds(w, "load-label-only").size.width),
                f32::from(bounds(w, "load-icon-only").size.width),
            )
        });
        cx.update(|cx| {
            host.update(cx, |h, cx| {
                h.loading = true;
                cx.notify();
            });
        });
        crate::shell::ui_tests::frame(cx, h);
        in_window(cx, h, |w, _| {
            assert_buttons_clean(w, "loading-active");
            let w_icon_busy = f32::from(bounds(w, "load-with-icon").size.width);
            let w_label_busy = f32::from(bounds(w, "load-label-only").size.width);
            let w_sq_busy = f32::from(bounds(w, "load-icon-only").size.width);
            assert!(
                (w_icon_idle - w_icon_busy).abs() <= 0.5,
                "icon+label width shifted: idle={w_icon_idle} busy={w_icon_busy}"
            );
            assert!(
                (w_label_idle - w_label_busy).abs() <= 0.5,
                "label-only width shifted: idle={w_label_idle} busy={w_label_busy}"
            );
            assert!(
                (w_sq_idle - w_sq_busy).abs() <= 0.5,
                "icon-only width shifted: idle={w_sq_idle} busy={w_sq_busy}"
            );
            assert_v_centers_aligned(
                &[
                    ("load-with-icon", bounds(w, "load-with-icon")),
                    ("load-label-only", bounds(w, "load-label-only")),
                    ("load-icon-only", bounds(w, "load-icon-only")),
                ],
                0.5,
            );
        });
    }

    /// The Space dots sit at the centre of the sidebar (window left edge to the divider).
    #[gpui_kit::test]
    fn space_dots_are_centred_in_the_sidebar(cx: &mut TestAppContext) {
        let (h, view) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            None,
        );
        // The sidebar spans window x = 0 .. sidebar_width, where the divider sits.
        let width = in_window(cx, h, |_, cx| view.read(cx).sidebar_width);
        in_window(cx, h, |w, _| {
            let dots = bounds(w, "space-dots");
            let dots_mid = f32::from(dots.origin.x) + f32::from(dots.size.width) / 2.0;
            assert!(
                (width / 2.0 - dots_mid).abs() <= 0.5,
                "dots centre {dots_mid} vs midpoint {}",
                width / 2.0
            );
        });
    }

    /// Space popover: the delete button is 28 px, S4 under the divider, and the card
    /// closes with CARD_P of padding (no doubled gap).
    #[gpui_kit::test]
    fn space_popover_delete_button_spacing(cx: &mut TestAppContext) {
        let (h, view) = locus(
            cx,
            1300.,
            vec![sqlite("d1", "demo", Env::Dev)],
            &["d1"],
            None,
        );
        in_window(cx, h, |window, cx| {
            view.update(cx, |l, cx| l.new_space(window, cx))
        });
        for _ in 0..3 {
            crate::shell::ui_tests::frame(cx, h);
        }
        in_window(cx, h, |w, _| {
            dump_to_file(w, "space-popover");
            let pop = bounds(w, "space-popover");
            let rule = bounds(w, "space-delete-rule");
            let del = bounds(w, "space-delete");
            let f = |v: gpui_kit::Pixels| f32::from(v);
            assert!((f(del.size.height) - 28.0).abs() <= 0.5, "height");
            let gap = f(del.origin.y) - (f(rule.origin.y) + f(rule.size.height));
            assert!((gap - 8.0).abs() <= 0.5, "divider to button: {gap}");
            let bottom =
                f(pop.origin.y) + f(pop.size.height) - (f(del.origin.y) + f(del.size.height));
            assert!(
                (bottom - 17.0).abs() <= 0.5,
                "button to card bottom (16 pad + 1 border): {bottom}"
            );
            let label = text_bounds(w, &rust_i18n::t!("space.delete_menu"));
            let dy = (f(label.origin.y) + f(label.size.height) / 2.0)
                - (f(del.origin.y) + f(del.size.height) / 2.0);
            assert!(dy.abs() <= 1.0, "label off-centre by {dy}");
        });
    }
}
