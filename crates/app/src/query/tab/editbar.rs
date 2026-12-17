//! The two bars above an editable grid: the rows picked in the row-number
//! gutter (copy, delete or restore them), and the edits waiting for Apply,
//! counted by kind (edited, deleted and added rows).
use super::*;

impl QueryTab {
    pub(super) fn add_row_button(&self, cx: &mut Context<Self>) -> crate::shell::btn::Btn {
        crate::shell::btn::ghost("add-row")
            .compact()
            .icon(IconName::Plus)
            .label(t!("grid.add_row").to_string())
            .disabled(self.ap.applying)
            .on_click(cx.listener(|this, _, _, cx| {
                if let Some(t) = this.current_table() {
                    t.update(cx, |t, cx| {
                        let r = t.delegate_mut().add_row();
                        t.scroll_to_row(r, cx);
                        cx.notify();
                    });
                }
                cx.notify();
            }))
    }

    /// `n` rows picked in the gutter, `hidden` of them off screen (another page or
    /// filtered out). `all_deleted`: they are all marked for deletion already, so
    /// the button restores them.
    pub(super) fn render_row_pick(
        &self,
        n: usize,
        hidden: usize,
        all_deleted: bool,
        editable: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        let tk = crate::shell::theme::tokens(cx);
        let count = n.to_string();
        h_flex()
            .id("row-pick")
            .flex_none()
            .px(px(sc::S5))
            .py(px(sc::S2))
            .gap(px(sc::S4))
            .items_center()
            .bg(tk.sel)
            .border_b_1()
            .border_color(theme.border)
            .child(
                div()
                    .flex_none()
                    .text_size(px(sc::TX_BASE))
                    .font_medium()
                    .child(if hidden > 0 {
                        t!(
                            "grid.rows_picked_hidden",
                            n = count.clone(),
                            m = hidden.to_string()
                        )
                        .to_string()
                    } else {
                        t!("grid.rows_picked", n = count.clone()).to_string()
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(sc::TX_SM))
                    .text_color(theme.muted_foreground)
                    .child(t!("grid.rows_pick_hint").to_string()),
            )
            .child(
                crate::shell::btn::ghost("pick-copy")
                    .compact()
                    .icon(IconName::Copy)
                    .label(t!("grid.copy_rows").to_string())
                    .on_click(cx.listener(|this, _, _, cx| {
                        let text = this
                            .current_table()
                            .and_then(|t| t.read(cx).delegate().copy_selected_rows());
                        if let Some(text) = text {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                        }
                    })),
            )
            .when(editable, |h| {
                let label = if all_deleted {
                    t!("grid.restore_rows", n = count.clone())
                } else {
                    t!("grid.delete_rows", n = count.clone())
                };
                h.child(
                    crate::shell::btn::secondary("pick-delete")
                        .compact()
                        .when(!all_deleted, |b| b.text_color(tk.red_text))
                        .label(label.to_string())
                        .tooltip("Del")
                        .disabled(self.ap.applying)
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(t) = this.current_table() {
                                t.update(cx, |t, cx| {
                                    t.delegate_mut().delete_selected();
                                    cx.notify();
                                });
                            }
                            cx.notify();
                        })),
                )
            })
            .child(
                crate::shell::btn::icon("pick-clear", IconName::Close)
                    .compact()
                    .tooltip(t!("grid.clear_pick").to_string())
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Some(t) = this.current_table() {
                            t.update(cx, |t, cx| {
                                t.delegate_mut().clear_row_selection();
                                cx.notify();
                            });
                        }
                        cx.notify();
                    })),
            )
    }

    /// Edits waiting for Apply: `(edited, deleted, added)` rows.
    pub(super) fn render_pending(
        &self,
        (edited, deleted, added): (usize, usize, usize),
        rows: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme().clone();
        let total = edited + deleted + added;
        let chip = |key: &str, n: usize, tone: Hsla| {
            div()
                .flex_none()
                .px(px(sc::S3))
                .py(px(1.))
                .rounded(px(sc::R_SM))
                .bg(tone.opacity(0.16))
                .text_color(tone)
                .text_size(px(sc::TX_SM))
                .font_medium()
                .child(t!(key, n = n.to_string()).to_string())
        };
        let chips = [
            ("edit.count_edited", edited, theme.warning),
            ("edit.count_deleted", deleted, theme.danger),
            ("edit.count_added", added, theme.success),
        ]
        .into_iter()
        .filter(|(_, n, _)| *n > 0)
        .map(|(k, n, tone)| chip(k, n, tone));
        v_flex()
            .id("pending")
            .flex_none()
            .px(px(sc::S5))
            .py(px(sc::S2))
            .gap(px(sc::S2))
            .bg(theme.warning.opacity(0.06))
            .border_b_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .gap(px(sc::S3))
                    .items_center()
                    .children(chips)
                    .child(div().flex_1())
                    .when(rows, |h| h.child(self.add_row_button(cx)))
                    .child(
                        crate::shell::btn::ghost("preview")
                            .compact()
                            .label(t!("edit.preview").to_string())
                            .on_click(
                                cx.listener(|this, _, window, cx| this.preview_edits(window, cx)),
                            ),
                    )
                    .child(
                        crate::shell::btn::ghost("discard")
                            .compact()
                            .label(t!("edit.discard").to_string())
                            .disabled(self.ap.applying)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(t) = this.current_table() {
                                    t.update(cx, |t, cx| {
                                        t.delegate_mut().discard();
                                        cx.notify();
                                    });
                                }
                                this.ap.error = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        crate::shell::btn::primary("apply")
                            .compact()
                            .label(
                                if self.ap.applying {
                                    t!("edit.applying")
                                } else {
                                    t!("edit.apply_n", n = total.to_string())
                                }
                                .to_string(),
                            )
                            .disabled(self.ap.applying || total == 0)
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(TabEvent::ApplyRequest))),
                    ),
            )
            .when_some(self.ap.error.clone(), |v, e| {
                v.child(
                    div()
                        .id("apply-error")
                        .text_size(px(sc::TX_BASE))
                        .text_color(theme.danger)
                        .whitespace_normal()
                        .child(e),
                )
            })
    }
}
