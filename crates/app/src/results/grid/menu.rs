use super::*;

/// The grid's context menu for display row `r`, column `col`.
pub fn grid_menu(
    me: WeakEntity<TableState<ResultGrid>>,
    r: usize,
    col: usize,
    editable: bool,
    nav: Vec<NavItem>,
    menu: PopupMenu,
) -> PopupMenu {
    use crate::shell::scale::*;
    // Label on the left, the shortcut (if any) right-aligned in `tx4`.
    let item = |label: String,
                kbd: Option<&'static str>,
                f: fn(
        &mut ResultGrid,
        usize,
        usize,
        &mut Window,
        &mut Context<TableState<ResultGrid>>,
    )| {
        let me = me.clone();
        PopupMenuItem::element(move |_, cx| {
            let t = crate::shell::theme::tokens(cx);
            h_flex()
                .w_full()
                .min_w(px(220.))
                .py(px(S2))
                .gap(px(S6))
                .justify_between()
                .items_center()
                .text_size(px(TX_SM))
                .child(div().child(label.clone()))
                .children(kbd.map(|k| div().text_size(px(TX_MONO)).text_color(t.tx4).child(k)))
        })
        .on_click(move |_, window, cx| {
            let _ = me.update(cx, |t, cx| f(t.delegate_mut(), r, col, window, cx));
        })
    };
    let mut menu = menu
        .item(item(
            t!("grid.copy_selection").into_owned(),
            Some("Ctrl+C"),
            |g, r, c, _, cx| {
                let text = g.copy_range().unwrap_or_else(|| g.copy_cell(r, c));
                cx.write_to_clipboard(ClipboardItem::new_string(text))
            },
        ))
        .item(item(
            t!("grid.copy_cell").into_owned(),
            None,
            |g, r, c, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(g.copy_cell(r, c))),
        ))
        .item(item(
            t!("grid.copy_row").into_owned(),
            None,
            |g, r, _, _, cx| {
                let n = g.rs.columns().len();
                cx.write_to_clipboard(ClipboardItem::new_string(g.copy_rows_tsv(&[r], 0..n)))
            },
        ))
        .item(item(
            t!("grid.copy_csv").into_owned(),
            None,
            |g, r, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(g.copy_rows_csv(&[r])))
            },
        ))
        .item(item(
            t!("grid.copy_insert").into_owned(),
            None,
            |g, r, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(g.copy_rows_insert(&[r])))
            },
        ))
        .separator()
        .item(item(
            t!("grid.copy_column_name").into_owned(),
            Some("Ctrl+Shift+C"),
            |g, _, c, _, cx| {
                if let Some(col) = g.rs.columns().get(c) {
                    cx.write_to_clipboard(ClipboardItem::new_string(col.name.clone()))
                }
            },
        ))
        .item(item(
            t!("grid.copy_column_names").into_owned(),
            None,
            |g, _, _, _, cx| {
                let names: Vec<String> = g.rs.columns().iter().map(|c| c.name.clone()).collect();
                cx.write_to_clipboard(ClipboardItem::new_string(names.join(", ")))
            },
        ))
        .separator()
        .item(item(
            t!("grid.view_value").into_owned(),
            None,
            |g, r, c, window, cx| open_viewer(g, r, c, window, cx),
        ));
    if !nav.is_empty() {
        menu = menu.separator();
        for n in nav {
            let me = me.clone();
            let sql = n.sql;
            menu = menu.item(PopupMenuItem::new(n.label).on_click(move |_, _, cx| {
                let _ = me.update(cx, |t, cx| t.delegate().up(GridUp::Open(sql.clone()), cx));
            }));
        }
    }
    if editable {
        menu = menu
            .separator()
            .item(item(
                t!("grid.edit_cell").into_owned(),
                Some("F2"),
                |g, r, c, window, cx| g.start_edit(r, c, window, cx),
            ))
            .item(item(
                t!("grid.set_null").into_owned(),
                None,
                |g, r, c, _, cx| {
                    g.stage(r, c, None);
                    cx.notify();
                },
            ))
            .item(item(
                t!("grid.add_row").into_owned(),
                None,
                |g, _, _, _, cx| {
                    let r = g.add_row();
                    cx.notify();
                    let _ = r;
                },
            ))
            .separator()
            .item({
                let me = me.clone();
                crate::shell::menu::danger(
                    t!("grid.delete_row").into_owned(),
                    None,
                    move |_, cx| {
                        let _ = me.update(cx, |t, cx| {
                            t.delegate_mut().toggle_delete(r);
                            cx.notify();
                        });
                    },
                )
            });
    }
    menu
}
