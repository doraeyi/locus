//! The one right-click menu of a tab. Every place a tab can be right-clicked (the vertical
//! list, the icon rail, a pinned tile, a split group's sub-row, a pane header) builds it with
//! [`Locus::tab_context_menu`], so the items and their order never depend on where you click.
//!
//! Order (VS Code's tab menu, plus Spaces and splits):
//!
//! ```text
//! Close  Ctrl+W · Close others · Close to the right · Close all
//! ──────
//! Pin / Unpin · Rename…
//! ──────
//! Split ▸ (right, down, left, up) · Remove from split · Move to Space ▸ · Move to new window
//! ──────
//! Copy name
//! ```
//!
//! Rule (documented once, applied by [`spec`]): the menu never changes shape. An item that does
//! not apply right now is **disabled**, never hidden (Rename on a History / Settings page,
//! Split on a page or a pane, Remove from split outside a group, Close others / to the right /
//! all with nothing to close, Move to new window on a tab that is running or in a transaction). Move to Space always lists the other Spaces and "New Space…".
//! Icons: only rows with a distinct glyph have one (Close has the x, the other close rows keep
//! the empty icon column), so no two rows show the same icon. Kind-specific extras would go in a
//! group of their own at the end; no tab kind has any yet.
use super::*;
use crate::ui::menu::{item, off, row};
use std::rc::Rc;

/// What closing "the others" etc. means: pinned tabs stay, like VS Code.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum CloseScope {
    This,
    Others,
    Right,
    All,
}

/// One command of the menu.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Cmd {
    Close(CloseScope),
    Pin(bool),
    Rename,
    Split(SplitAxis, bool),
    Unsplit,
    MoveToSpace(usize),
    MoveToNewSpace,
    MoveToNewWindow,
    CopyName,
}

/// One entry of the menu, before it is turned into rows.
#[derive(Clone, PartialEq, Eq, Debug)]
pub(crate) enum Entry {
    Item { cmd: Cmd, enabled: bool },
    Sep,
    SplitMenu { enabled: bool },
    SpaceMenu(Vec<(usize, String)>),
}

/// Everything the menu depends on. Derived from the tab only, never from where it was clicked.
#[derive(Clone, Debug)]
pub(crate) struct TabFacts {
    pub pinned: bool,
    /// History / Settings pages: no editor, so no split and no rename.
    pub page: bool,
    /// Already one of the panes (so it cannot be split off again).
    pub in_pane: bool,
    pub grouped: bool,
    /// Tabs that "close others" / "to the right" / "all" would close.
    pub others: usize,
    pub right: usize,
    pub all: usize,
    pub spaces: Vec<(usize, String)>,
    /// No running query or open transaction: the tab can open in another window.
    pub movable: bool,
}

/// The menu as data (one place decides, the unit test checks it).
pub(crate) fn spec(f: &TabFacts) -> Vec<Entry> {
    let it = |cmd, enabled| Entry::Item { cmd, enabled };
    let mut v = vec![
        it(Cmd::Close(CloseScope::This), true),
        it(Cmd::Close(CloseScope::Others), f.others > 0),
        it(Cmd::Close(CloseScope::Right), f.right > 0),
        it(Cmd::Close(CloseScope::All), f.all > 0),
        Entry::Sep,
        it(Cmd::Pin(!f.pinned), true),
    ];
    v.push(it(Cmd::Rename, !f.page));
    v.push(Entry::Sep);
    v.push(Entry::SplitMenu {
        enabled: !f.page && !f.in_pane,
    });
    v.push(it(Cmd::Unsplit, f.grouped));
    v.push(Entry::SpaceMenu(f.spaces.clone()));
    v.push(it(Cmd::MoveToNewWindow, f.movable));
    v.push(Entry::Sep);
    v.push(it(Cmd::CopyName, true));
    v
}

/// Ids a close command closes, given the tabs in list order as `(id, pinned)`.
pub(crate) fn close_targets(order: &[(String, bool)], id: &str, scope: CloseScope) -> Vec<String> {
    let at = order.iter().position(|(i, _)| i == id);
    order
        .iter()
        .enumerate()
        .filter(|(n, (i, pinned))| match scope {
            CloseScope::This => i == id,
            CloseScope::Others => i != id && !pinned,
            CloseScope::Right => at.is_some_and(|a| *n > a) && !pinned,
            CloseScope::All => !pinned || i == id,
        })
        .map(|(_, (i, _))| i.clone())
        .collect()
}

fn label(cmd: &Cmd) -> String {
    match cmd {
        Cmd::Close(CloseScope::This) => t!("tm.close"),
        Cmd::Close(CloseScope::Others) => t!("tm.close_others"),
        Cmd::Close(CloseScope::Right) => t!("tm.close_right"),
        Cmd::Close(CloseScope::All) => t!("tm.close_all"),
        Cmd::Pin(true) => t!("tab.pin"),
        Cmd::Pin(false) => t!("tab.unpin"),
        Cmd::Rename => t!("tab.rename"),
        Cmd::Split(SplitAxis::Row, false) => t!("tm.split_right"),
        Cmd::Split(SplitAxis::Row, true) => t!("tm.split_left"),
        Cmd::Split(SplitAxis::Column, false) => t!("tm.split_down"),
        Cmd::Split(SplitAxis::Column, true) => t!("tm.split_up"),
        Cmd::Unsplit => t!("tm.unsplit"),
        Cmd::MoveToSpace(_) => t!("t4.menu_move_space"),
        Cmd::MoveToNewSpace => t!("tm.new_space"),
        Cmd::MoveToNewWindow => t!("tm.move_window"),
        Cmd::CopyName => t!("tm.copy_name"),
    }
    .into_owned()
}

fn icon(cmd: &Cmd) -> Option<&'static str> {
    Some(match cmd {
        Cmd::Close(CloseScope::This) => "close",
        Cmd::Pin(_) => "push",
        Cmd::Rename => "pencil",
        Cmd::Unsplit => "minus",
        Cmd::CopyName => "copy",
        _ => return None,
    })
}

/// Shortcut shown on the right; matches `docs/keymap.md`.
fn kbd(cmd: &Cmd) -> Option<&'static str> {
    match cmd {
        Cmd::Close(CloseScope::This) => Some("Ctrl+W"),
        Cmd::Split(SplitAxis::Row, false) => Some("Ctrl+\\"),
        Cmd::Split(SplitAxis::Column, false) => Some("Ctrl+Shift+\\"),
        _ => None,
    }
}

impl Locus {
    /// Facts of tab `id` in the active Space.
    pub(crate) fn tab_facts(&self, id: &str, cx: &App) -> TabFacts {
        let s = self.space();
        let order = self.close_order(cx);
        let count = |sc| close_targets(&order, id, sc).len();
        TabFacts {
            pinned: s.tab(id, cx).is_some_and(|t| t.read(cx).pinned),
            page: self.is_page(id, cx),
            in_pane: s.panes().iter().any(|p| p == id),
            grouped: s.groups.group_of(id).is_some(),
            others: count(CloseScope::Others),
            right: count(CloseScope::Right),
            all: count(CloseScope::All),
            movable: self.can_move_to_window(id, cx),
            spaces: self
                .spaces
                .iter()
                .enumerate()
                .filter(|(j, _)| *j != self.active_space)
                .map(|(j, s)| (j, s.name.clone()))
                .collect(),
        }
    }

    /// Tabs as listed, each with whether it is pinned.
    fn close_order(&self, cx: &App) -> Vec<(String, bool)> {
        self.listed_tabs(cx)
            .iter()
            .map(|(_, t)| (t.read(cx).id.clone(), t.read(cx).pinned))
            .collect()
    }

    fn run_tab_cmd(&mut self, id: &str, cmd: &Cmd, window: &mut Window, cx: &mut Context<Self>) {
        match cmd {
            Cmd::Close(scope) => {
                let order = self.close_order(cx);
                for c in close_targets(&order, id, *scope) {
                    self.close_tab(&c, window, cx);
                }
            }
            Cmd::Pin(on) => self.set_pinned(id, *on, cx),
            Cmd::Rename => self.rename_tab_dialog(id, window, cx),
            Cmd::Split(axis, before) => {
                self.split(Some(id.to_string()), *axis, *before, window, cx)
            }
            Cmd::Unsplit => self.unsplit_tab(id, window, cx),
            Cmd::MoveToSpace(j) => self.move_tab_to_space(id, *j, window, cx),
            Cmd::MoveToNewSpace => {
                let to = self.push_space(window, cx);
                self.move_tab_to_space(id, to, window, cx);
                self.switch_space(to, window, cx);
            }
            Cmd::MoveToNewWindow => self.move_tab_to_new_window(id, window, cx),
            Cmd::CopyName => {
                if let Some(t) = self.space().tab(id, cx) {
                    let name = t.read(cx).display_title(cx);
                    cx.write_to_clipboard(ClipboardItem::new_string(name));
                }
            }
        }
    }

    /// A dialog (the same from every place) that renames the tab.
    fn rename_tab_dialog(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.space().tab(id, cx) else {
            return;
        };
        let cur = tab.read(cx).display_title(cx);
        let (me, id) = (cx.entity().downgrade(), id.to_string());
        crate::redis::prompt(
            window,
            cx,
            t!("tm.rename_title").into_owned(),
            vec![crate::redis::Field::line(
                t!("tab.rename").into_owned(),
                cur,
            )],
            t!("common.save").into_owned(),
            Rc::new(move |v, _, cx| {
                let v = v.into_iter().next().unwrap_or_default().trim().to_string();
                let _ = me.update(cx, |this, cx| {
                    if let Some(t) = this.space().tab(&id, cx) {
                        t.update(cx, |t, cx| {
                            t.title = (!v.is_empty()).then_some(v);
                            cx.notify();
                        });
                    }
                    this.schedule_save(cx);
                    cx.notify();
                });
            }),
        );
    }

    /// The right-click menu of tab `id`; use it everywhere a tab is shown.
    pub(crate) fn tab_context_menu(
        &self,
        id: &str,
        me: WeakEntity<Locus>,
        cx: &App,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static + use<>
    {
        let entries = spec(&self.tab_facts(id, cx));
        let id = id.to_string();
        move |menu: PopupMenu, window, cx| {
            let run = {
                let (id, me) = (id.clone(), me.clone());
                move |cmd: Cmd| {
                    let (id, me) = (id.clone(), me.clone());
                    move |window: &mut Window, cx: &mut App| {
                        let _ = me.update(cx, |this, cx| this.run_tab_cmd(&id, &cmd, window, cx));
                    }
                }
            };
            let mut menu = menu;
            for e in entries.iter().cloned() {
                menu = match e {
                    Entry::Sep => menu.separator(),
                    Entry::Item { cmd, enabled } => {
                        let (l, ic, k) = (label(&cmd), icon(&cmd), kbd(&cmd));
                        if enabled {
                            menu.item(row(l, ic, k, false, run(cmd)))
                        } else {
                            menu.item(off(l, ic, k))
                        }
                    }
                    Entry::SplitMenu { enabled: false } => menu.item(off(
                        t!("t4.menu_split").to_string(),
                        Some("panel-right"),
                        None,
                    )),
                    Entry::SplitMenu { enabled: true } => {
                        let run = run.clone();
                        menu.submenu_with_icon(
                            Some(crate::ui::menu::slot(Some("panel-right"))),
                            t!("t4.menu_split").to_string(),
                            window,
                            cx,
                            move |mut sub, _, _| {
                                for (axis, before) in [
                                    (SplitAxis::Row, false),
                                    (SplitAxis::Column, false),
                                    (SplitAxis::Row, true),
                                    (SplitAxis::Column, true),
                                ] {
                                    let cmd = Cmd::Split(axis, before);
                                    sub = sub.item(row(
                                        label(&cmd),
                                        None,
                                        kbd(&cmd),
                                        false,
                                        run(cmd),
                                    ));
                                }
                                sub
                            },
                        )
                    }
                    Entry::SpaceMenu(spaces) => {
                        let run = run.clone();
                        menu.submenu_with_icon(
                            Some(crate::ui::menu::slot(Some("folder"))),
                            t!("t4.menu_move_space").to_string(),
                            window,
                            cx,
                            move |mut sub, _, _| {
                                for (j, name) in spaces.clone() {
                                    sub = sub.item(item(name, None, run(Cmd::MoveToSpace(j))));
                                }
                                if !spaces.is_empty() {
                                    sub = sub.separator();
                                }
                                let cmd = Cmd::MoveToNewSpace;
                                sub.item(row(label(&cmd), Some("plus"), None, false, run(cmd)))
                            },
                        )
                    }
                };
            }
            menu
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{CloseScope, Cmd, Entry, TabFacts, close_targets, spec};

    fn facts() -> TabFacts {
        TabFacts {
            pinned: false,
            page: false,
            in_pane: false,
            grouped: false,
            others: 2,
            right: 1,
            all: 3,
            spaces: vec![(1, "B".into())],
            movable: true,
        }
    }

    /// The commands of the common part, in order.
    fn cmds(f: &TabFacts) -> Vec<Cmd> {
        spec(f)
            .into_iter()
            .filter_map(|e| match e {
                Entry::Item { cmd, .. } => Some(cmd),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn same_common_items_for_every_kind_and_state() {
        use CloseScope::*;
        let common_head = [
            Cmd::Close(This),
            Cmd::Close(Others),
            Cmd::Close(Right),
            Cmd::Close(All),
        ];
        for page in [false, true] {
            for pinned in [false, true] {
                for in_pane in [false, true] {
                    for grouped in [false, true] {
                        let f = TabFacts {
                            page,
                            pinned,
                            in_pane,
                            grouped,
                            ..facts()
                        };
                        let s = cmds(&f);
                        assert_eq!(s[..4], common_head, "{f:?}");
                        assert_eq!(s[4], Cmd::Pin(!pinned), "{f:?}");
                        assert_eq!(*s.last().unwrap(), Cmd::CopyName, "{f:?}");
                        assert!(s.contains(&Cmd::Rename), "{f:?}");
                        assert!(s.contains(&Cmd::Unsplit), "{f:?}");
                        let e = spec(&f);
                        assert!(e.contains(&Entry::SplitMenu {
                            enabled: !page && !in_pane
                        }));
                        assert!(e.iter().any(|x| matches!(x, Entry::SpaceMenu(_))));
                        // The same entries in the same order wherever and for whatever tab.
                        let shape = |e: &[Entry]| -> Vec<std::mem::Discriminant<Entry>> {
                            e.iter().map(std::mem::discriminant).collect()
                        };
                        assert_eq!(shape(&e), shape(&spec(&facts())), "{f:?}");
                        assert_eq!(cmds(&f).len(), cmds(&facts()).len(), "{f:?}");
                        // No two separators in a row, none at either end.
                        assert!(!matches!(e.first(), Some(Entry::Sep)));
                        assert!(!matches!(e.last(), Some(Entry::Sep)));
                        assert!(e.windows(2).all(|w| w != [Entry::Sep, Entry::Sep]));
                    }
                }
            }
        }
    }

    #[test]
    fn nothing_to_close_disables_not_hides() {
        let f = TabFacts {
            others: 0,
            right: 0,
            all: 0,
            ..facts()
        };
        let e = spec(&f);
        for sc in [CloseScope::Others, CloseScope::Right, CloseScope::All] {
            assert!(e.contains(&Entry::Item {
                cmd: Cmd::Close(sc),
                enabled: false
            }));
        }
    }

    #[test]
    fn move_to_new_window_is_disabled_not_hidden_while_busy() {
        let item = |movable| Entry::Item {
            cmd: Cmd::MoveToNewWindow,
            enabled: movable,
        };
        assert!(spec(&facts()).contains(&item(true)));
        let busy = TabFacts {
            movable: false,
            ..facts()
        };
        assert!(spec(&busy).contains(&item(false)));
    }

    #[test]
    fn close_scopes_keep_pinned_tabs() {
        let order: Vec<(String, bool)> = [("p", true), ("a", false), ("b", false), ("c", false)]
            .iter()
            .map(|(i, p)| (i.to_string(), *p))
            .collect();
        assert_eq!(close_targets(&order, "b", CloseScope::This), ["b"]);
        assert_eq!(close_targets(&order, "b", CloseScope::Others), ["a", "c"]);
        assert_eq!(close_targets(&order, "b", CloseScope::Right), ["c"]);
        assert_eq!(close_targets(&order, "b", CloseScope::All), ["a", "b", "c"]);
        assert_eq!(
            close_targets(&order, "p", CloseScope::Right),
            ["a", "b", "c"]
        );
    }
}
