use super::*;
use crate::ui::input;

impl ImportWizard {
    fn sg(
        &self,
        cx: &Context<Self>,
        id: &str,
        label: String,
        on: bool,
        f: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> SegItem {
        let me = cx.entity().downgrade();
        SegItem::new(
            SharedString::from(id.to_string()),
            label,
            on,
            Rc::new(move |_, w, cx| {
                let _ = me.update(cx, |this, cx| {
                    f(this, w, cx);
                    cx.notify();
                });
            }),
        )
    }

    fn field(&self, label: String, body: impl IntoElement, cx: &App) -> Div {
        let t = crate::shell::theme::tokens(cx);
        h_flex()
            .gap(px(S5))
            .items_center()
            .child(
                div()
                    .w(px(130.))
                    .flex_none()
                    .text_size(text_rem(TX_SM))
                    .text_color(t.tx3)
                    .child(label),
            )
            .child(body)
    }

    fn file_step(&mut self, cx: &mut Context<Self>) -> Div {
        let t = crate::shell::theme::tokens(cx);
        let mut body = v_flex().gap(px(S5));
        let shown = self
            .path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| t!("imp.no_file").to_string());
        body = body.child(
            h_flex()
                .gap(px(S4))
                .items_center()
                .child(
                    btn::secondary("imp-pick")
                        .label(t!("imp.choose").to_string())
                        .on_click(cx.listener(|this, _, window, cx| this.pick_file(window, cx))),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(text_rem(TX_SM))
                        .text_color(t.tx2)
                        .child(shown),
                ),
        );
        if self.existing.is_none() {
            body = body.child(self.field(
                t!("imp.new_table").to_string(),
                div().w(px(260.)).child(input::field(&self.table_in)),
                cx,
            ));
        } else if let Some(tb) = &self.existing {
            body = body.child(
                self.field(
                    t!("imp.target").to_string(),
                    div()
                        .text_size(text_rem(TX_BASE))
                        .child(format!("{}.{}", self.schema, tb)),
                    cx,
                ),
            );
        }
        if self
            .path
            .as_ref()
            .is_some_and(|p| source::is_spreadsheet(p))
        {
            let items: Vec<SegItem> = self
                .sheets
                .clone()
                .into_iter()
                .enumerate()
                .map(|(i, s)| {
                    let on = self.sheet.as_deref() == Some(s.as_str());
                    self.sg(
                        cx,
                        &format!("imp-sheet-{i}"),
                        s.clone(),
                        on,
                        move |w, win, cx| {
                            w.sheet = Some(s.clone());
                            w.reload(win, cx);
                        },
                    )
                })
                .collect();
            body = body.child(self.field(t!("imp.sheet").to_string(), seg(items, cx), cx));
        } else if self.path.is_some() {
            body = self.csv_options(body, cx);
        }
        if let Some(pv) = &self.pv {
            body = body.child(self.preview_table(pv, cx));
        }
        body
    }

    /// CSV options: delimiter, quote, header row and encoding.
    fn csv_options(&self, mut body: Div, cx: &mut Context<Self>) -> Div {
        let delims: [(u8, &str); 4] = [(b',', ","), (b';', ";"), (b'\t', "Tab"), (b'|', "|")];
        let items = delims.iter().map(|(d, l)| {
            let d = *d;
            self.sg(
                cx,
                &format!("imp-d-{d}"),
                l.to_string(),
                self.csv.delimiter == d,
                move |w, win, cx| {
                    w.csv.delimiter = d;
                    w.reload(win, cx);
                },
            )
        });
        body = body.child(self.field(
            t!("imp.delimiter").to_string(),
            seg(items.collect(), cx),
            cx,
        ));
        let quotes: [(u8, &str); 3] = [(b'"', "\""), (b'\'', "'"), (0, "—")];
        let items = quotes.iter().map(|(q, l)| {
            let q = *q;
            self.sg(
                cx,
                &format!("imp-q-{q}"),
                l.to_string(),
                self.csv.quote == q,
                move |w, win, cx| {
                    w.csv.quote = q;
                    w.reload(win, cx);
                },
            )
        });
        body = body.child(self.field(t!("imp.quote").to_string(), seg(items.collect(), cx), cx));
        let items = vec![
            self.sg(
                cx,
                "imp-h-yes",
                t!("imp.yes").to_string(),
                self.csv.has_header,
                |w, win, cx| {
                    w.csv.has_header = true;
                    w.reload(win, cx);
                },
            ),
            self.sg(
                cx,
                "imp-h-no",
                t!("imp.no").to_string(),
                !self.csv.has_header,
                |w, win, cx| {
                    w.csv.has_header = false;
                    w.reload(win, cx);
                },
            ),
        ];
        body = body.child(self.field(t!("imp.header").to_string(), seg(items, cx), cx));
        let items: Vec<SegItem> = source::ENCODINGS
            .iter()
            .map(|e| {
                let e = e.to_string();
                let on = self.csv.encoding.eq_ignore_ascii_case(&e);
                self.sg(
                    cx,
                    &format!("imp-e-{e}"),
                    e.clone(),
                    on,
                    move |w, win, cx| {
                        w.csv.encoding = e.clone();
                        w.reload(win, cx);
                    },
                )
            })
            .collect();
        body = body.child(self.field(t!("imp.encoding").to_string(), seg(items, cx), cx));
        body
    }

    fn preview_table(&self, pv: &Preview, cx: &App) -> impl IntoElement + use<> {
        let t = crate::shell::theme::tokens(cx);
        let cell = |s: String, head: bool| {
            div()
                .w(px(120.))
                .flex_none()
                .px(px(S3))
                .h(px(H_COMPACT))
                .flex()
                .items_center()
                .text_size(text_rem(TX_SM))
                .overflow_hidden()
                .whitespace_nowrap()
                .when(head, |d| {
                    d.font_weight(FontWeight::SEMIBOLD).text_color(t.tx)
                })
                .when(!head, |d| d.text_color(t.tx2))
                .child(s)
        };
        let mut rows = v_flex().min_w_0();
        rows = rows.child(
            h_flex()
                .bg(t.hv)
                .children(self.names.iter().map(|n| cell(n.clone(), true))),
        );
        for r in &pv.rows {
            rows = rows.child(h_flex().children(
                (0..pv.ncols).map(|i| cell(r.get(i).cloned().unwrap_or_default(), false)),
            ));
        }
        v_flex()
            .gap(px(S2))
            .child(
                div()
                    .text_size(text_rem(TX_XS))
                    .text_color(t.tx3)
                    .child(t!("imp.preview", n = pv.rows.len().to_string()).to_string()),
            )
            .child(
                div()
                    .id("imp-preview")
                    .h(px(220.))
                    .overflow_scroll()
                    .rounded(px(R_SM))
                    .border_1()
                    .border_color(t.hv)
                    .child(rows),
            )
    }

    fn mapping_step(&mut self, cx: &mut Context<Self>) -> Div {
        let t = crate::shell::theme::tokens(cx);
        let mut list = v_flex().gap(px(S2));
        let ncols = self.names.len();
        let sample = |pv: &Option<Preview>, i: usize| {
            pv.as_ref()
                .and_then(|p| p.rows.first())
                .and_then(|r| r.get(i))
                .cloned()
                .unwrap_or_default()
        };
        if self.existing.is_some() {
            for i in 0..ncols {
                let tgt = self
                    .map_to
                    .get(i)
                    .copied()
                    .flatten()
                    .and_then(|j| self.target_cols.get(j));
                let label = match tgt {
                    Some(c) => format!("{}  ({})", c.name, c.type_name),
                    None => t!("imp.skip").to_string(),
                };
                list = list.child(
                    h_flex()
                        .gap(px(S5))
                        .items_center()
                        .child(
                            div()
                                .w(px(180.))
                                .truncate()
                                .text_size(text_rem(TX_BASE))
                                .child(self.names[i].clone()),
                        )
                        .child(
                            div()
                                .w(px(140.))
                                .truncate()
                                .text_size(text_rem(TX_SM))
                                .text_color(t.tx3)
                                .child(sample(&self.pv, i)),
                        )
                        .child(div().text_color(t.tx3).child("→"))
                        .child(
                            btn::secondary(("imp-map", i))
                                .w(px(240.))
                                .label(label)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.cycle_target(i);
                                    cx.notify();
                                })),
                        ),
                );
            }
        } else {
            for i in 0..ncols {
                let skip = self.new_skip.get(i).copied().unwrap_or(false);
                list = list.child(
                    h_flex()
                        .gap(px(S4))
                        .items_center()
                        .child(
                            div()
                                .w(px(150.))
                                .truncate()
                                .text_size(text_rem(TX_SM))
                                .text_color(t.tx3)
                                .child(format!("{} · {}", self.names[i], sample(&self.pv, i))),
                        )
                        .child(div().text_color(t.tx3).child("→"))
                        .child(
                            div()
                                .w(px(200.))
                                .child(input::field(&self.new_name[i]).disabled(skip)),
                        )
                        .child(
                            div()
                                .w(px(170.))
                                .child(input::field(&self.new_type[i]).disabled(skip)),
                        )
                        .child(
                            btn::secondary(("imp-skip", i))
                                .label(if skip {
                                    t!("imp.use").to_string()
                                } else {
                                    t!("imp.skip").to_string()
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(s) = this.new_skip.get_mut(i) {
                                        *s = !*s;
                                    }
                                    cx.notify();
                                })),
                        ),
                );
            }
        }
        let hint = if self.existing.is_some() {
            t!("imp.map_hint").to_string()
        } else {
            t!("imp.new_hint").to_string()
        };
        v_flex()
            .gap(px(S5))
            .child(
                div()
                    .text_size(text_rem(TX_SM))
                    .text_color(t.tx3)
                    .child(hint),
            )
            .child(
                div()
                    .id("imp-map-scroll")
                    .max_h(px(380.))
                    .overflow_y_scroll()
                    .child(list),
            )
    }

    fn options_step(&mut self, cx: &mut Context<Self>) -> Div {
        let t = crate::shell::theme::tokens(cx);
        let yn = |this: &Self,
                  cx: &Context<Self>,
                  id: &'static str,
                  on: bool,
                  f: fn(&mut Self, bool)| {
            seg(
                vec![
                    this.sg(
                        cx,
                        &format!("{id}-y"),
                        t!("imp.yes").to_string(),
                        on,
                        move |w, _, _| f(w, true),
                    ),
                    this.sg(
                        cx,
                        &format!("{id}-n"),
                        t!("imp.no").to_string(),
                        !on,
                        move |w, _, _| f(w, false),
                    ),
                ],
                cx,
            )
        };
        let mut b = v_flex().gap(px(S5));
        b = b.child(self.field(
            t!("imp.empty_null").to_string(),
            yn(self, cx, "imp-en", self.empty_null, |w, v| w.empty_null = v),
            cx,
        ));
        b = b.child(self.field(
            t!("imp.trim").to_string(),
            yn(self, cx, "imp-tr", self.trim, |w, v| w.trim = v),
            cx,
        ));
        b = b.child(self.field(
            t!("imp.date_format").to_string(),
            div().w(px(220.)).child(input::field(&self.date_in)),
            cx,
        ));
        let on_err = seg(
            vec![
                self.sg(
                    cx,
                    "imp-oe-stop",
                    t!("imp.on_stop").to_string(),
                    !self.skip_errors,
                    |w, _, _| w.skip_errors = false,
                ),
                self.sg(
                    cx,
                    "imp-oe-skip",
                    t!("imp.on_skip").to_string(),
                    self.skip_errors,
                    |w, _, _| w.skip_errors = true,
                ),
            ],
            cx,
        );
        b = b.child(self.field(t!("imp.on_error").to_string(), on_err, cx));
        if self.skip_errors {
            b = b.child(self.field(
                t!("imp.save_errors").to_string(),
                yn(self, cx, "imp-se", self.save_errors, |w, v| {
                    w.save_errors = v
                }),
                cx,
            ));
        }
        let scope = seg(
            vec![
                self.sg(
                    cx,
                    "imp-tx-one",
                    t!("imp.tx_single").to_string(),
                    !self.per_batch,
                    |w, _, _| w.per_batch = false,
                ),
                self.sg(
                    cx,
                    "imp-tx-batch",
                    t!("imp.tx_batch").to_string(),
                    self.per_batch,
                    |w, _, _| w.per_batch = true,
                ),
            ],
            cx,
        );
        b = b.child(self.field(t!("imp.tx").to_string(), scope, cx));
        b = b.child(self.field(
            t!("imp.batch").to_string(),
            div().w(px(120.)).child(input::field(&self.batch_in)),
            cx,
        ));
        if self.existing.is_some() {
            b = b.child(self.field(
                t!("imp.clear").to_string(),
                yn(self, cx, "imp-cl", self.clear_first, |w, v| {
                    w.clear_first = v;
                    w.confirm_clear = false;
                }),
                cx,
            ));
        }
        if self.confirm_clear {
            b = b.child(
                div()
                    .text_size(text_rem(TX_SM))
                    .text_color(t.red_text)
                    .child(t!("imp.clear_confirm", table = self.table_name(cx)).to_string()),
            );
        }
        b
    }

    fn run_step(&mut self, cx: &mut Context<Self>) -> Div {
        let t = crate::shell::theme::tokens(cx);
        let p = &self.progress;
        let mut b = v_flex().gap(px(S5));
        let eta = p
            .eta
            .map(|d| format!("  ·  ETA {}s", d.as_secs()))
            .unwrap_or_default();
        b = b.child(
            div().text_size(text_rem(TX_BASE)).child(
                t!(
                    "imp.progress",
                    read = p.read.to_string(),
                    ok = p.inserted.to_string(),
                    skipped = p.skipped.to_string(),
                    rate = format!("{:.0}", p.rows_per_sec)
                )
                .to_string()
                    + &eta,
            ),
        );
        let w = (p.fraction.clamp(0.0, 1.0) as f32) * 100.0;
        b = b.child(
            div().h(px(6.)).w_full().rounded_full().bg(t.hv).child(
                div()
                    .h_full()
                    .w(relative(w / 100.0))
                    .rounded_full()
                    .bg(t.tx2),
            ),
        );
        if let Some(r) = &self.report {
            let line = if let Some(e) = &r.fatal {
                t!("imp.failed", msg = e.clone()).to_string()
                    + &if r.rolled_back {
                        format!("  {}", t!("imp.rolled_back"))
                    } else {
                        String::new()
                    }
            } else if r.cancelled {
                if r.table_dropped {
                    t!("imp.cancelled_dropped").to_string()
                } else if r.rolled_back {
                    t!("imp.cancelled_rolled").to_string()
                } else {
                    t!("imp.cancelled_kept", n = r.inserted.to_string()).to_string()
                }
            } else {
                t!(
                    "imp.done",
                    n = r.inserted.to_string(),
                    skipped = r.skipped.to_string(),
                    secs = format!("{:.1}", r.elapsed.as_secs_f64())
                )
                .to_string()
            };
            let bad = r.fatal.is_some();
            b = b.child(
                div()
                    .text_size(text_rem(TX_BASE))
                    .font_weight(FontWeight::MEDIUM)
                    .when(bad, |d| d.text_color(t.red_text))
                    .child(line),
            );
            if let Some(p) = &r.error_log {
                b = b.child(
                    div()
                        .text_size(text_rem(TX_SM))
                        .text_color(t.tx3)
                        .child(t!("imp.errors_saved", path = p.display().to_string()).to_string()),
                );
            }
            for e in r.errors.iter().take(8) {
                b = b.child(
                    div()
                        .text_size(text_rem(TX_SM))
                        .text_color(t.tx2)
                        .truncate()
                        .child(format!("{}: {}", e.line, e.message)),
                );
            }
        }
        b
    }
}

impl Render for ImportWizard {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = crate::shell::theme::tokens(cx);
        let body = match self.step {
            Step::File => self.file_step(cx),
            Step::Mapping => self.mapping_step(cx),
            Step::Options => self.options_step(cx),
            Step::Run => self.run_step(cx),
        };
        let titles = [
            (Step::File, "imp.s_file"),
            (Step::Mapping, "imp.s_map"),
            (Step::Options, "imp.s_opts"),
            (Step::Run, "imp.s_run"),
        ];
        let crumbs = h_flex().gap(px(S5)).children(titles.iter().map(|(s, k)| {
            div()
                .text_size(text_rem(TX_SM))
                .text_color(if *s == self.step { t.tx } else { t.tx4 })
                .when(*s == self.step, |d| d.font_weight(FontWeight::SEMIBOLD))
                .child(t!(*k).to_string())
        }));
        let mut foot = h_flex().gap(px(S4)).items_center().child(div().flex_1());
        let step = self.step;
        if self.running {
            foot = foot.child(
                btn::secondary("imp-cancel")
                    .label(t!("common.cancel").to_string())
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.cancel.store(true, Ordering::Relaxed);
                        cx.notify();
                    })),
            );
        } else if step == Step::Run {
            foot = foot.child(
                btn::primary("imp-close")
                    .label(t!("imp.close").to_string())
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            );
        } else {
            foot = foot.child(
                btn::secondary("imp-x")
                    .label(t!("common.cancel").to_string())
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            );
            if step != Step::File {
                foot = foot.child(
                    btn::secondary("imp-back")
                        .label(t!("imp.back").to_string())
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.step = if step == Step::Options {
                                Step::Mapping
                            } else {
                                Step::File
                            };
                            this.confirm_clear = false;
                            cx.notify();
                        })),
                );
            }
            let next_ok = self.pv.is_some()
                && (step != Step::File
                    || self.existing.is_some()
                    || !self.table_in.read(cx).value().trim().is_empty());
            if step == Step::Options {
                let label = if self.confirm_clear {
                    t!("imp.run_confirm").to_string()
                } else {
                    t!("imp.run").to_string()
                };
                foot = foot.child(
                    if self.confirm_clear {
                        btn::danger("imp-run")
                    } else {
                        btn::primary("imp-run")
                    }
                    .label(label)
                    .on_click(cx.listener(|this, _, window, cx| this.request(window, cx))),
                );
            } else {
                foot = foot.child(
                    btn::primary("imp-next")
                        .label(t!("imp.next").to_string())
                        .disabled(!next_ok)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.step = if step == Step::File {
                                Step::Mapping
                            } else {
                                Step::Options
                            };
                            cx.notify();
                        })),
                );
            }
        }
        let mut root = v_flex().gap(px(S6)).child(crumbs);
        if let Some(e) = &self.err {
            root = root.child(
                div()
                    .text_size(text_rem(TX_SM))
                    .text_color(t.red_text)
                    .child(e.clone()),
            );
        }
        root.child(body).child(foot)
    }
}
