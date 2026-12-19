use super::*;

/// What the grid menu may offer: edit this cell, and add / delete rows (not in a joined result).
#[derive(Clone, Copy)]
pub struct MenuEdit {
    pub cell: bool,
    pub rows: bool,
}

/// The grid's context menu for display row `r`, column `col`. `picked` is the
/// number of rows picked in the gutter when `r` is one of them (0 otherwise): the
/// row items then act on all of them. `col_name` names column `col` in the
/// "set the picked rows" items.
#[allow(clippy::too_many_arguments)]
pub fn grid_menu(
    me: WeakEntity<TableState<ResultGrid>>,
    r: usize,
    col: usize,
    col_name: String,
    edit: MenuEdit,
    picked: usize,
    nav: Vec<NavItem>,
    menu: PopupMenu,
) -> PopupMenu {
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
        crate::ui::menu::row(label, None, kbd, false, move |window, cx| {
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
                cx.write_to_clipboard(ClipboardItem::new_string(
                    g.copy_ids_tsv(&g.menu_rows(r), 0..n),
                ))
            },
        ))
        .item(item(
            t!("grid.copy_csv").into_owned(),
            None,
            |g, r, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(g.copy_ids_csv(&g.menu_rows(r))))
            },
        ))
        .item(item(
            t!("grid.copy_insert").into_owned(),
            None,
            |g, r, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(
                    g.copy_ids_insert(&g.menu_rows(r)),
                ))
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
            menu = menu.item(crate::ui::menu::new(n.label).on_click(move |_, _, cx| {
                let _ = me.update(cx, |t, cx| t.delegate().up(GridUp::Open(sql.clone()), cx));
            }));
        }
    }
    let MenuEdit {
        cell: editable,
        rows,
    } = edit;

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
            ));
        // Several rows picked: give this column one value on all of them.
        if picked > 1 {
            let n = picked.to_string();
            menu = menu
                .item(item(
                    t!("grid.set_rows", n = n.clone(), col = col_name.clone()).into_owned(),
                    None,
                    |g, r, c, window, cx| g.start_edit_rows(r, c, window, cx),
                ))
                .item(item(
                    t!("grid.set_rows_null", n = n, col = col_name).into_owned(),
                    None,
                    |g, _, c, _, cx| {
                        g.set_selected(c, None);
                        cx.notify();
                    },
                ));
        }
        // A joined result edits cells only: a new or deleted row would be ambiguous.
        if rows {
            menu = menu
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
                    let label = if picked > 1 {
                        t!("grid.delete_rows", n = picked.to_string()).into_owned()
                    } else {
                        t!("grid.delete_row").into_owned()
                    };
                    crate::ui::menu::row(label, None, Some("Del"), true, move |_, cx| {
                        let _ = me.update(cx, |t, cx| {
                            let g = t.delegate_mut();
                            if picked > 1 {
                                g.delete_selected();
                            } else {
                                g.toggle_delete(r);
                            }
                            cx.notify();
                        });
                    })
                });
        }
    }
    menu
}

/// Entries of the right-click menu on the header of column `col`: the label and
/// the text that row puts on the clipboard. Empty for a column that is not there.
pub fn header_entries(names: &[String], col: usize) -> Vec<(String, String)> {
    let Some(name) = names.get(col) else {
        return Vec::new();
    };
    vec![
        (t!("grid.copy_column_name").into_owned(), name.clone()),
        (t!("grid.copy_column_names").into_owned(), names.join(", ")),
    ]
}

/// The right-click menu of a column header, built from [`header_entries`].
pub fn header_menu(names: &[String], col: usize, mut menu: PopupMenu) -> PopupMenu {
    for (label, text) in header_entries(names, col) {
        menu = menu.item(crate::ui::menu::item(label, None, move |_, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()))
        }));
    }
    menu
}

#[cfg(test)]
mod header_tests {
    use super::header_entries;

    #[test]
    fn header_menu_copies_the_column_name() {
        let names = vec!["id".to_string(), "user name".to_string()];
        let e = header_entries(&names, 1);
        assert_eq!(e[0].0, rust_i18n::t!("grid.copy_column_name"));
        assert_eq!(e[0].1, "user name");
        assert_eq!(e[1].1, "id, user name");
        assert!(header_entries(&names, 2).is_empty());
    }
}
