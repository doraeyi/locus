//! Values with a line break. A cell shows only their first line, so the cell gets a small icon
//! and a popup with the whole value: monospace, whitespace kept, selectable, scrolling. The popup
//! is also where such a value is edited: the one-line cell editor cannot hold a line break.
//!
//! The popup lives in `ResultGrid::editing` next to the one-line cell editor, so everything that
//! ends an edit (sort, filter, Esc, a new result) closes it too.
use super::*;
use crate::shell::scale as sc;
use crate::shell::{btn, icons};
use crate::ui::input;
use gpui_kit::base::ElementExt as _;
use gpui_kit::component::input::TextareaState;
use std::cell::Cell as StdCell;

/// Popup width range and height cap (px).
const POP_MIN_W: f32 = 360.;
const POP_MAX_W: f32 = 560.;
const POP_MAX_H: f32 = 320.;
/// Rows of text before the popup scrolls (header + padding + this many 13 px lines stay under `POP_MAX_H`).
const POP_ROWS: usize = 12;
/// Icon on a multi-line cell.
const ICON: f32 = 14.;
/// Width of one monospace character against the font size, for sizing the popup to its longest line.
const MONO_W: f32 = 0.6;

/// Whether `s` has a line break.
pub(super) fn has_break(s: &str) -> bool {
    s.contains(['\n', '\r'])
}

/// `edited` with the line endings of `old` when `old` used CRLF throughout: the multi-line editor
/// may hand back plain LF (it types LF), and a value must not change its endings behind the user's back.
pub(super) fn keep_line_endings(old: &str, edited: &str) -> String {
    let crlf = old.matches("\r\n").count();
    if crlf > 0 && crlf == old.matches('\n').count() {
        edited.replace("\r\n", "\n").replace('\n', "\r\n")
    } else {
        edited.to_string()
    }
}

/// Popup width for text whose longest line has `chars` characters.
fn popup_width(text: &str, font_size: f32) -> f32 {
    let chars = text
        .split(['\n', '\r'])
        .map(|l| l.chars().count())
        .max()
        .unwrap_or(0)
        .min(100) as f32;
    (chars * MONO_W * font_size + 2. * sc::S5 + 2.).clamp(POP_MIN_W, POP_MAX_W)
}

pub(super) enum EditInput {
    /// The one-line editor drawn in the cell.
    Line(Entity<InputState>),
    /// The multi-line editor in the popup.
    Text(Entity<TextareaState>),
    /// The popup only shows the value.
    View(Entity<TextareaState>),
}

/// The cell being edited (or shown in the popup).
pub(super) struct CellEdit {
    pub r: usize,
    pub c: usize,
    pub input: EditInput,
    /// What the editor held when it opened, as the editor reports it.
    pub initial: String,
    /// Popup width.
    pub width: f32,
    /// Window bounds of the cell's icon, from its last paint: a click on it is not an outside click.
    pub icon: Rc<StdCell<Bounds<Pixels>>>,
    pub _sub: Option<Subscription>,
}

impl CellEdit {
    /// The editor's text when it differs from what it started with.
    pub fn changed(&self, cx: &App) -> Option<String> {
        let now = match &self.input {
            EditInput::Line(i) => i.read(cx).value().to_string(),
            EditInput::Text(t) => t.read(cx).value().to_string(),
            EditInput::View(_) => return None,
        };
        (now != self.initial).then_some(now)
    }
}

impl ResultGrid {
    /// Whether the text shown in display cell (`r`, `c`) has a line break.
    pub fn cell_has_break(&self, r: usize, c: usize) -> bool {
        match self.source_row(r) {
            Some(src) => match self.staged.cells.get(&(src, c)) {
                Some(v) => v.as_deref().is_some_and(has_break),
                None => matches!(self.rs.cell(src, c), Cell::Text(s) if has_break(s)),
            },
            None => self
                .staged
                .new_rows
                .get(r - self.view_rows())
                .and_then(|row| row.get(c))
                .and_then(|v| v.as_ref())
                .and_then(|v| v.as_deref())
                .is_some_and(has_break),
        }
    }

    /// The popup is open for display cell (`r`, `c`).
    pub fn popup_open(&self, r: usize, c: usize) -> bool {
        self.editing
            .as_ref()
            .is_some_and(|e| e.r == r && e.c == c && !matches!(e.input, EditInput::Line(_)))
    }

    /// Opens the popup with the whole value, or closes it when it is open on this cell.
    pub fn toggle_value_popup(
        &mut self,
        r: usize,
        c: usize,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        if self.popup_open(r, c) {
            // An edit in the popup is ended like any other (changed text is kept).
            if matches!(
                self.editing.as_ref().map(|e| &e.input),
                Some(EditInput::Text(_))
            ) {
                self.commit_edit(cx);
            } else {
                self.editing = None;
            }
            cx.notify();
            return;
        }
        if !self.cell_has_break(r, c) {
            return;
        }
        let Some(text) = self.value(r, c) else {
            return;
        };
        // An edit in another cell ends first.
        if self.editing.is_some() {
            self.commit_edit(cx);
        }
        let width = popup_width(&text, crate::shell::theme::grid_size(cx));
        let state = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, POP_ROWS)
                .default_value(text)
        });
        let initial = state.read(cx).value().to_string();
        self.editing = Some(CellEdit {
            r,
            c,
            input: EditInput::View(state),
            initial,
            width,
            icon: Rc::default(),
            _sub: None,
        });
        cx.notify();
    }

    /// Edits a value with a line break in the popup's multi-line editor.
    pub(super) fn start_text_edit(
        &mut self,
        r: usize,
        c: usize,
        text: String,
        window: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        let width = popup_width(&text, crate::shell::theme::grid_size(cx));
        let state = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, POP_ROWS)
                .default_value(text)
        });
        // What the editor holds now: leaving it unchanged stages nothing, whatever the editor did to the text.
        let initial = state.read(cx).value().to_string();
        let sub = cx.subscribe_in(
            &state,
            window,
            |table, _, ev: &InputEvent, window, cx| match ev {
                // Enter types a line break here; Ctrl+Enter ends the edit.
                InputEvent::PressEnter {
                    secondary: true, ..
                } => {
                    table.delegate_mut().commit_edit(cx);
                    table.focus_handle(cx).focus(window, cx);
                }
                InputEvent::Blur => table.delegate_mut().commit_edit(cx),
                _ => {}
            },
        );
        state.update(cx, |s, cx| s.focus(window, cx));
        let icon = self
            .editing
            .as_ref()
            .filter(|e| e.r == r && e.c == c)
            .map(|e| e.icon.clone())
            .unwrap_or_default();
        self.editing = Some(CellEdit {
            r,
            c,
            input: EditInput::Text(state),
            initial,
            width,
            icon,
            _sub: Some(sub),
        });
        cx.notify();
    }

    /// A cell was selected (click or keys): rows picked in the gutter and a popup on another cell give way.
    pub fn on_cell_selected(&mut self, r: usize, c: usize) {
        self.clear_row_selection();
        if self
            .editing
            .as_ref()
            .is_some_and(|e| matches!(e.input, EditInput::View(_)) && (e.r, e.c) != (r, c))
        {
            self.editing = None;
        }
    }

    /// `content` of display cell (`r`, `c`) with the icon that opens the popup, and the popup
    /// itself while it is open. Cells without a line break are returned as they are.
    pub(super) fn with_value_popup(
        &self,
        content: AnyElement,
        r: usize,
        c: usize,
        cx: &mut Context<TableState<Self>>,
    ) -> AnyElement {
        let open = self.popup_open(r, c);
        if !open && !self.cell_has_break(r, c) {
            return content;
        }
        let tk = crate::shell::theme::tokens(cx);
        let n = r * 4096 + c;
        let icon_bounds = self
            .editing
            .as_ref()
            .filter(|e| e.r == r && e.c == c)
            .map(|e| e.icon.clone());
        // The icon sits over the cell's right edge: the text keeps its place under it.
        let icon = div()
            .id(("vp-hit", n))
            .test_support()
            .absolute()
            .right(px(sc::S2))
            .top_0()
            .h_full()
            .flex()
            .items_center()
            .child(
                div()
                    .id(("vp-icon", n))
                    .test_support()
                    .size(px(ICON))
                    .flex_none()
                    .cursor_pointer()
                    .text_color(if open { tk.tx } else { tk.tx3 })
                    .hover(|d| d.text_color(tk.tx))
                    .tooltip(|w, cx| {
                        crate::shell::style::Tip::new(t!("cellpop.show").to_string()).build(w, cx)
                    })
                    .on_prepaint(move |b, _, _| {
                        if let Some(cell) = &icon_bounds {
                            cell.set(b);
                        }
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |t, _, window, cx| {
                            t.focus_handle(cx).focus(window, cx);
                            t.delegate_mut().toggle_value_popup(r, c, window, cx);
                        }),
                    )
                    .child(icons::icon("maximize").size(px(ICON))),
            );
        let card = self.popup_card(r, c, cx);
        div()
            .relative()
            .size_full()
            .min_w_0()
            .flex()
            .items_center()
            .child(
                div()
                    .id(("vp-text", n))
                    .test_support()
                    .min_w_0()
                    .flex_1()
                    .overflow_hidden()
                    .child(content),
            )
            .child(icon)
            .children(card.map(|card| {
                // A zero-size anchor at the cell's bottom-left corner (the cell's own padding is
                // outside this box); the popup hangs from it and moves above the cell when there is
                // no room below.
                let pad = gpui_kit::component::Size::default().table_cell_padding();
                div()
                    .absolute()
                    .left(-pad.left)
                    .bottom(-px(1.))
                    .size_0()
                    .child(deferred(anchored().child(card)).with_priority(1))
            }))
            .into_any_element()
    }

    /// The popup of cell (`r`, `c`) when it is open.
    fn popup_card(
        &self,
        r: usize,
        c: usize,
        cx: &mut Context<TableState<Self>>,
    ) -> Option<AnyElement> {
        let edit = self.editing.as_ref().filter(|e| e.r == r && e.c == c)?;
        let (state, editing) = match &edit.input {
            EditInput::Text(s) => (s.clone(), true),
            EditInput::View(s) => (s.clone(), false),
            EditInput::Line(_) => return None,
        };
        let theme = cx.theme().clone();
        let tk = crate::shell::theme::tokens(cx);
        let column = self.rs.columns().get(c)?.name.clone();
        let editable = self.can_edit(r, c) && !self.is_binary(r, c);
        let mono = theme.mono_font_family.clone();
        let icon = edit.icon.clone();
        let header = h_flex()
            .id("vp-header")
            .test_support()
            .flex_none()
            .h(px(sc::H_ROW))
            .pl(px(sc::S5))
            .pr(px(sc::S3))
            .gap(px(sc::S2))
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(sc::text_rem(sc::TX_SM))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(tk.tx)
                    .child(column),
            )
            .children(if editing {
                vec![
                    btn::ghost("vp-cancel")
                        .compact()
                        .label(t!("common.cancel").to_string())
                        .on_click(cx.listener(|t, _, window, cx| {
                            t.delegate_mut().cancel_edit(cx);
                            t.focus_handle(cx).focus(window, cx);
                        }))
                        .into_any_element(),
                    btn::primary("vp-save")
                        .compact()
                        .label(t!("common.save").to_string())
                        .on_click(cx.listener(|t, _, window, cx| {
                            t.delegate_mut().commit_edit(cx);
                            t.focus_handle(cx).focus(window, cx);
                        }))
                        .into_any_element(),
                ]
            } else {
                let mut v = vec![
                    btn::ghost("vp-copy")
                        .compact()
                        .icon(icons::icon("copy"))
                        .label(t!("cellpop.copy").to_string())
                        .on_click(cx.listener(move |t, _, _, cx| {
                            if let Some(text) = t.delegate().value(r, c) {
                                cx.write_to_clipboard(ClipboardItem::new_string(text));
                                crate::shell::toast::show(t!("cellpop.copied").to_string(), cx);
                            }
                        }))
                        .into_any_element(),
                ];
                if editable {
                    v.push(
                        btn::ghost("vp-edit")
                            .compact()
                            .icon(icons::icon("pencil"))
                            .label(t!("cellpop.edit").to_string())
                            .on_click(cx.listener(move |t, _, window, cx| {
                                t.delegate_mut().start_edit(r, c, window, cx);
                            }))
                            .into_any_element(),
                    );
                }
                v
            });
        let body = div()
            .id("vp-body")
            .test_support()
            .flex_1()
            .min_h_0()
            .px(px(sc::S5))
            .pb(px(sc::S5))
            .font_family(mono)
            .text_size(px(crate::shell::theme::grid_size(cx)))
            .text_color(tk.tx)
            .child(if editing {
                input::area(&state)
            } else {
                input::area(&state).readonly(true)
            });
        Some(
            v_flex()
                .id("value-popup")
                .test_support()
                .occlude()
                .w(px(edit.width))
                .max_h(px(POP_MAX_H))
                .overflow_hidden()
                .mt(px(sc::S1))
                .rounded(px(sc::R_MD))
                .bg(theme.popover)
                .border_1()
                .border_color(theme.border)
                .shadow_lg()
                .on_mouse_down_out(cx.listener(move |t, ev: &MouseDownEvent, _, cx| {
                    // A click on the icon is the icon's own toggle.
                    if icon.get().contains(&ev.position) {
                        return;
                    }
                    let g = t.delegate_mut();
                    if matches!(
                        g.editing.as_ref().map(|e| &e.input),
                        Some(EditInput::Text(_))
                    ) {
                        g.commit_edit(cx);
                    } else {
                        g.editing = None;
                    }
                    cx.notify();
                }))
                .child(header)
                .child(body)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    // Not `super::*`: that brings in gpui's own `test` attribute.
    use super::{POP_MAX_W, POP_MIN_W, has_break, keep_line_endings, popup_width};

    #[test]
    fn only_line_breaks_count() {
        assert!(has_break("a\nb"));
        assert!(has_break("a\r\nb"));
        assert!(has_break("a\n"));
        assert!(!has_break(""));
        assert!(!has_break(&"x".repeat(5000)));
        assert!(!has_break("tab\tand space "));
    }

    #[test]
    fn crlf_stays_crlf_after_an_edit() {
        assert_eq!(keep_line_endings("a\r\nb\r\n", "a\nB\n"), "a\r\nB\r\n");
        assert_eq!(keep_line_endings("a\r\nb", "a\r\nb\nc"), "a\r\nb\r\nc");
        // LF text and mixed text are left as they are.
        assert_eq!(keep_line_endings("a\nb", "a\nB"), "a\nB");
        assert_eq!(keep_line_endings("a\r\nb\nc", "a\nB"), "a\nB");
        assert_eq!(keep_line_endings("plain", "plain!"), "plain!");
    }

    #[test]
    fn popup_width_follows_the_longest_line_within_the_range() {
        assert_eq!(popup_width("a\nb", 13.), POP_MIN_W);
        assert_eq!(popup_width(&"x".repeat(300), 13.), POP_MAX_W);
        let w = popup_width(&format!("{}\nshort", "x".repeat(60)), 13.);
        assert!(w > POP_MIN_W && w < POP_MAX_W, "{w}");
    }
}
