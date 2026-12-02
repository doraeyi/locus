use super::*;
use gpui_kit::component::Icon;
use gpui_kit::component::{Disableable as _, Selectable as _};
use std::ops::Range;

impl KeyView {
    // ---- rendering ----------------------------------------------------------------------

    fn cells(&self, ix: usize) -> (String, String, bool, bool) {
        // (first column, second column, editable, removable)
        match &self.body {
            Body::Hash { rows, .. } => rows
                .get(ix)
                .map(|(f, v)| (core::cell_text(f, 120), core::cell_text(v, 400), true, true))
                .unwrap_or_default(),
            Body::List { rows } => rows
                .get(ix)
                .map(|v| {
                    (
                        (self.page * PAGE + ix as u64).to_string(),
                        core::cell_text(v, 400),
                        true,
                        true,
                    )
                })
                .unwrap_or_default(),
            Body::Set { rows, .. } => rows
                .get(ix)
                .map(|v| (String::new(), core::cell_text(v, 400), true, true))
                .unwrap_or_default(),
            Body::Zset { rows } => rows
                .get(ix)
                .map(|(m, s)| (s.to_string(), core::cell_text(m, 400), true, true))
                .unwrap_or_default(),
            Body::Stream { rows, .. } => rows
                .get(ix)
                .map(|e| {
                    (
                        e.id.clone(),
                        core::cell_text(
                            e.fields
                                .iter()
                                .map(|(k, v)| format!("{k}={v}"))
                                .collect::<Vec<_>>()
                                .join("  ")
                                .as_bytes(),
                            400,
                        ),
                        false,
                        false,
                    )
                })
                .unwrap_or_default(),
            _ => Default::default(),
        }
    }

    /// One cell of a row: its text, or the text field while it is edited. Double-click edits.
    fn cell_el(
        &self,
        ix: usize,
        col: u8,
        text: String,
        editable: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = crate::shell::theme::tokens(cx);
        let mono = cx.theme().mono_font_family.clone();
        // Padding and the negative margin cancel: the highlight reaches past the text, nothing moves.
        let el = div()
            .id(("redis-cell", ix * 2 + col as usize))
            .px(px(3.))
            .mx(px(-3.))
            .rounded(px(R_XS))
            .font_family(mono)
            .text_size(px(12.));
        if let Some(c) = self.cell.as_ref().filter(|c| c.ix == ix && c.col == col) {
            return el
                .on_action(
                    cx.listener(|this, _: &crate::shell::keymap::act::Escape, _, cx| {
                        this.cancel_cell(cx)
                    }),
                )
                .child(Input::new(&c.input).w_full());
        }
        el.truncate()
            .when(self.sel == Some((ix, col)), |d| d.bg(t.on))
            .when(editable, |d| {
                d.on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                    if ev.click_count() >= 2 {
                        this.start_cell(ix, col, window, cx);
                    } else {
                        this.sel = Some((ix, col));
                        cx.notify();
                    }
                }))
            })
            .child(text)
    }

    fn render_row(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let mono = cx.theme().mono_font_family.clone();
        if let Body::Str { lines, .. } = &self.body {
            return div()
                .h(px(ROW - 6.))
                .px(px(S6))
                .font_family(mono)
                .text_size(px(12.))
                .text_color(t.tx)
                .whitespace_nowrap()
                .child(lines.get(ix).cloned().unwrap_or_default())
                .into_any_element();
        }
        let (a, b, editable, removable) = self.cells(ix);
        // Hash field names and zset scores are editable too; list indexes and set rows have no first column.
        let can0 = matches!(self.body, Body::Hash { .. } | Body::Zset { .. });
        let first_w = match &self.body {
            Body::List { .. } | Body::Zset { .. } => 90.,
            Body::Set { .. } => 0.,
            Body::Stream { .. } => 170.,
            _ => 220.,
        };
        h_flex()
            .id(("redis-row", ix))
            .w_full()
            .h(px(ROW))
            .px(px(S6))
            .gap(px(S5))
            .items_center()
            .hover(|d| d.bg(t.hv))
            .when(first_w > 0., |d| {
                d.child(
                    self.cell_el(ix, 0, a, can0, cx)
                        .flex_none()
                        .w(px(first_w))
                        .text_color(t.tx2),
                )
            })
            .child(
                self.cell_el(ix, 1, b, editable, cx)
                    .flex_1()
                    .min_w_0()
                    .text_color(t.tx),
            )
            // A set row has no dialog to open: its member is edited in the cell.
            .when(editable && !matches!(self.body, Body::Set { .. }), |d| {
                d.child(
                    ib(
                        ("redis-edit", ix),
                        crate::shell::icons::icon("pencil"),
                        22.,
                        false,
                        cx,
                    )
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.edit_row(ix, window, cx)),
                    ),
                )
            })
            .when(removable, |d| {
                d.child(
                    ib(
                        ("redis-del", ix),
                        crate::shell::icons::icon("close"),
                        22.,
                        false,
                        cx,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.delete_row(ix, cx))),
                )
            })
            .into_any_element()
    }
}

impl Render for KeyView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = crate::shell::theme::tokens(cx);
        self.ensure_editor(window, cx);
        let ty = self.meta.as_ref().map(|m| m.ty.clone()).unwrap_or_default();
        let len = self.meta.as_ref().map_or(0, |m| m.len);
        let head = self.render_head(cx);
        let tools = self.render_tools(len, cx);
        let n = self.row_count();
        let body = self.render_body(n, &ty, cx);
        let pager = self.render_pager(n, len, cx);
        v_flex()
            .id("redis-key")
            .track_focus(&self.focus)
            .size_full()
            // F2 edits the selected cell.
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "f2"
                    && this.cell.is_none()
                    && let Some((ix, col)) = this.sel
                {
                    this.start_cell(ix, col, window, cx);
                }
            }))
            // Ctrl+S (the Save command, as bound) saves the string editor; elsewhere it passes on.
            .on_action(
                cx.listener(|this, _: &crate::shell::keymap::act::Save, _, cx| {
                    if this.is_dirty(cx) {
                        this.save_string(cx);
                    } else {
                        cx.propagate();
                    }
                }),
            )
            .child(head)
            .children(self.error.as_ref().map(|e| error_box(e, cx)))
            .children(tools.map(|x| {
                div()
                    .flex_none()
                    .px(px(S6))
                    .py(px(S4))
                    .border_b_1()
                    .border_color(t.ln2)
                    .child(x)
            }))
            .child(body)
            .children(pager.map(|p| {
                div()
                    .flex_none()
                    .px(px(S6))
                    .py(px(S3))
                    .border_t_1()
                    .border_color(t.ln)
                    .child(p)
            }))
    }
}

impl KeyView {
    /// Type pill, key name, refresh / copy / delete and the TTL, size and lock chips.
    fn render_head(&self, cx: &mut Context<Self>) -> Div {
        let t = crate::shell::theme::tokens(cx);
        let meta = self.meta.clone();
        let ty = meta.as_ref().map(|m| m.ty.clone()).unwrap_or_default();
        let locked = self.ctx.locked();
        let have = !ty.is_empty() && ty != "none";
        let mono = cx.theme().mono_font_family.clone();
        let chip = |text: String| {
            div()
                .flex_none()
                .px(px(S4))
                .h(px(20.))
                .flex()
                .items_center()
                .rounded(px(R_XS))
                .bg(t.hv)
                .text_size(px(TX_XS))
                .text_color(t.tx2)
                .child(text)
        };
        let acts = |id: &'static str, icon: Icon, tip_text: String, danger: bool, cx: &App| {
            let mut b = ib(id, icon, H_CONTROL, false, cx).tooltip(tip(tip_text));
            if danger {
                b = b.text_color(t.red_text);
            }
            b
        };
        let write_tip = |s: String| {
            if locked {
                t!("redis2.locked_tip").into_owned()
            } else {
                s
            }
        };
        let mut title = h_flex().flex_none().gap(px(S4)).items_center();
        if have {
            title = title.child(type_pill(&ty, cx));
        }
        title = title
            .child(
                div()
                    .id("redis-k-name")
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .cursor_pointer()
                    .font_family(mono)
                    .text_size(px(TX_MD))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(t.tx1)
                    .tooltip(tip(write_tip(t!("redis2.click_rename").into_owned())))
                    .on_click(cx.listener(|this, _, window, cx| this.rename(window, cx)))
                    .child(self.key.clone()),
            )
            .child(
                acts(
                    "redis-k-refresh",
                    crate::shell::icons::icon("refresh"),
                    t!("redis.refresh").into_owned(),
                    false,
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            )
            .when(have, |h| {
                h.child(
                    acts(
                        "redis-k-copy",
                        crate::shell::icons::icon("copy"),
                        t!("redis2.copy_name").into_owned(),
                        false,
                        cx,
                    )
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(this.key.clone()))
                    })),
                )
                .child(
                    acts(
                        "redis-k-del",
                        crate::shell::icons::icon("trash"),
                        write_tip(t!("redis.delete").into_owned()),
                        true,
                        cx,
                    )
                    .when(locked, |d| d.opacity(0.45))
                    .on_click(cx.listener(|this, _, window, cx| this.delete(window, cx))),
                )
            });
        let mut chips = h_flex().flex_none().gap(px(S3)).items_center().flex_wrap();
        if let Some(m) = meta.clone().filter(|m| m.ty != "none") {
            chips = chips
                .child(
                    chip(format!(
                        "TTL {}",
                        if m.ttl_ms.is_none() {
                            "∞".to_string()
                        } else {
                            core::fmt_ttl(m.ttl_ms)
                        }
                    ))
                    .id("redis-k-ttl")
                    .cursor_pointer()
                    .when(locked, |d| d.opacity(0.45))
                    .tooltip(tip(write_tip(t!("redis2.click_ttl").into_owned())))
                    .on_click(cx.listener(|this, _, window, cx| this.set_ttl(window, cx))),
                )
                .child(chip(match m.ty.as_str() {
                    "string" => {
                        t!("redis.bytes", n = locus_core::util::fmt::count(m.len)).into_owned()
                    }
                    _ => t!("redis.items", n = locus_core::util::fmt::count(m.len)).into_owned(),
                }))
                .children(
                    self.mem
                        .map(|b| chip(format!("{} {}", t!("redis2.memory"), core::fmt_bytes(b)))),
                );
        }
        if locked {
            chips = chips.child(
                div()
                    .flex_none()
                    .px(px(S4))
                    .h(px(20.))
                    .flex()
                    .items_center()
                    .gap(px(S3))
                    .rounded(px(R_XS))
                    .bg(t.red.opacity(0.12))
                    .text_size(px(TX_XS))
                    .text_color(t.red_text)
                    .child(crate::shell::icons::icon("lock").size(px(10.)))
                    .child(t!("redis2.locked").into_owned()),
            );
        }
        v_flex()
            .flex_none()
            .gap(px(S3))
            .px(px(S6))
            .py(px(S4))
            .border_b_1()
            .border_color(t.ln)
            .child(title)
            .child(chips)
    }

    /// Type-specific tool row.
    fn render_tools(&self, len: u64, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = crate::shell::theme::tokens(cx);
        let btn = |id: &'static str, label: String| Button::new(id).label(label);
        let mode = self.mode;
        let dirty = self.is_dirty(cx);
        match &self.body {
            Body::Str { .. } => Some(
                h_flex()
                    .gap(px(S4))
                    .items_center()
                    .child(
                        btn("redis-s-auto", t!("redis.fmt_auto").into_owned())
                            .selected(mode == StrMode::Auto)
                            .on_click(
                                cx.listener(|this, _, _, cx| this.set_mode(StrMode::Auto, cx)),
                            ),
                    )
                    .child(
                        btn("redis-s-raw", t!("redis.fmt_raw").into_owned())
                            .selected(mode == StrMode::Raw)
                            .on_click(
                                cx.listener(|this, _, _, cx| this.set_mode(StrMode::Raw, cx)),
                            ),
                    )
                    .child(
                        btn("redis-s-hex", "Hex".into())
                            .selected(mode == StrMode::Hex)
                            .on_click(
                                cx.listener(|this, _, _, cx| this.set_mode(StrMode::Hex, cx)),
                            ),
                    )
                    .child(
                        btn("redis-s-viewer", t!("viewer2.open").into_owned()).on_click(
                            cx.listener(|this, _, window, cx| this.open_viewer(window, cx)),
                        ),
                    )
                    .child(div().flex_1())
                    .when(len as usize > STR_MAX, |h| {
                        h.child(
                            div().text_size(px(TX_XS)).text_color(t.tx3).child(
                                t!("redis.str_capped", n = core::fmt_bytes(STR_MAX as u64))
                                    .into_owned(),
                            ),
                        )
                    })
                    // Editable text: Save / Revert act on the inline editor. Binary, partial or Hex
                    // values keep the dialog, which explains why they cannot be edited.
                    .when(self.text.is_none(), |h| {
                        h.child(
                            btn("redis-s-edit", t!("redis.edit_value").into_owned())
                                .primary()
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.edit_string(window, cx)),
                                ),
                        )
                    })
                    .when(self.text.is_some(), |h| {
                        h.when(dirty, |h| {
                            h.child(
                                div()
                                    .text_size(px(TX_XS))
                                    .text_color(t.yel)
                                    .child(format!("● {}", t!("redis2.modified"))),
                            )
                        })
                        .child(
                            btn("redis-s-revert", t!("redis2.revert").into_owned())
                                .disabled(!dirty)
                                .tooltip(t!("redis2.revert_tip").to_string())
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.revert_string(window, cx)
                                })),
                        )
                        .child(
                            btn("redis-s-save", t!("redis.save").into_owned())
                                .primary()
                                .disabled(!dirty)
                                .on_click(cx.listener(|this, _, _, cx| this.save_string(cx))),
                        )
                    })
                    .into_any_element(),
            ),
            Body::List { .. } => Some(
                h_flex()
                    .gap(px(S4))
                    .child(
                        btn("redis-l-head", t!("redis.push_head").into_owned()).on_click(
                            cx.listener(|this, _, window, cx| this.push_head(window, cx)),
                        ),
                    )
                    .child(
                        btn("redis-l-tail", t!("redis.push_tail").into_owned())
                            .on_click(cx.listener(|this, _, window, cx| this.add_item(window, cx))),
                    )
                    .into_any_element(),
            ),
            Body::Hash { .. } | Body::Set { .. } | Body::Zset { .. } => Some(
                btn("redis-add", t!("redis.add").into_owned())
                    .on_click(cx.listener(|this, _, window, cx| this.add_item(window, cx)))
                    .into_any_element(),
            ),
            _ => None,
        }
    }

    /// The value list, or a centred message while loading, missing or empty.
    fn render_body(&self, n: usize, ty: &str, cx: &mut Context<Self>) -> AnyElement {
        let t = crate::shell::theme::tokens(cx);
        let mono = cx.theme().mono_font_family.clone();
        match &self.body {
            Body::Loading => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.tx3)
                .child(t!("redis.loading").into_owned())
                .into_any_element(),
            Body::Missing => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.tx3)
                .child(t!("redis.key_missing").into_owned())
                .into_any_element(),
            Body::Other => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.tx3)
                .child(t!("redis.type_unsupported", ty = ty.to_string()).into_owned())
                .into_any_element(),
            Body::Str { .. } if self.text.is_some() => div()
                .flex_1()
                .min_h_0()
                .p(px(S4))
                .children(self.text.as_ref().map(|e| {
                    Textarea::new(&e.state)
                        .h(relative(1.))
                        .font_family(mono.clone())
                }))
                .into_any_element(),
            _ if n == 0 => div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(t.tx3)
                .child(t!("redis.empty").into_owned())
                .into_any_element(),
            _ => div()
                .relative()
                .flex_1()
                .min_h_0()
                .child(
                    uniform_list(
                        "redis-value",
                        n,
                        cx.processor(|this, range: Range<usize>, _, cx| {
                            range.map(|i| this.render_row(i, cx)).collect::<Vec<_>>()
                        }),
                    )
                    .track_scroll(&self.scroll)
                    .size_full(),
                )
                .vertical_scrollbar(&self.scroll)
                .into_any_element(),
        }
    }

    /// Pager: list / zset by index range, the others load more.
    fn render_pager(&self, n: usize, len: u64, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = crate::shell::theme::tokens(cx);
        let btn = |id: &'static str, label: String| Button::new(id).label(label);
        match &self.body {
            Body::List { .. } | Body::Zset { .. } => {
                let (from, to) = (self.page * PAGE + 1, (self.page * PAGE + n as u64).min(len));
                Some(
                    h_flex()
                        .gap(px(S4))
                        .items_center()
                        .child(
                            btn("redis-prev", "<".into())
                                .disabled(self.page == 0)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.goto_page(this.page.saturating_sub(1), cx)
                                })),
                        )
                        .child(
                            btn("redis-next", ">".into())
                                .disabled((self.page + 1) * PAGE >= len)
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.goto_page(this.page + 1, cx)),
                                ),
                        )
                        .child(
                            div().text_size(px(TX_XS)).text_color(t.tx3).child(
                                t!(
                                    "redis.range",
                                    from = from,
                                    to = to,
                                    total = locus_core::util::fmt::count(len)
                                )
                                .into_owned(),
                            ),
                        )
                        .into_any_element(),
                )
            }
            Body::Hash { done, .. } | Body::Set { done, .. } | Body::Stream { done, .. } => Some(
                h_flex()
                    .gap(px(S4))
                    .items_center()
                    .when(!*done, |h| {
                        h.child(
                            btn("redis-more", t!("redis.load_more").into_owned())
                                .on_click(cx.listener(|this, _, _, cx| this.load_more(cx))),
                        )
                    })
                    .child(
                        div().text_size(px(TX_XS)).text_color(t.tx3).child(
                            t!(
                                "redis.shown",
                                n = n,
                                total = locus_core::util::fmt::count(len)
                            )
                            .into_owned(),
                        ),
                    )
                    .into_any_element(),
            ),
            _ => None,
        }
    }
}
