use super::*;

// ---- the shell side ----------------------------------------------------

impl Locus {
    /// Opens (or shows) the Source tab of an object from the object tree.
    pub(crate) fn open_source(
        &mut self,
        conn_id: String,
        schema: String,
        kind: DbObjectKind,
        name: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(conn) = self.conns.iter().find(|c| c.id == conn_id).cloned() else {
            return;
        };
        let Some(dialect) = dialect_of(conn.kind).filter(|d| routine::editable(*d, kind)) else {
            return self.show_ddl(conn_id, schema, kind, name, window, cx);
        };
        let mariadb = self
            .conn_version(&conn_id)
            .is_some_and(|v| v.contains("MariaDB"));
        let r = SourceRef {
            conn_id: conn_id.clone(),
            schema,
            kind,
            name,
            dialect,
            mariadb,
        };
        let same = |s: &Source| {
            s.r.conn_id == r.conn_id
                && s.r.schema == r.schema
                && s.r.kind == r.kind
                && s.r.name == r.name
        };
        let found = self
            .space()
            .tabs
            .iter()
            .find(|t| t.read(cx).routine.as_ref().is_some_and(same))
            .cloned();
        if let Some(t) = found {
            let id = t.read(cx).id.clone();
            return self.show_tab(&id, window, cx);
        }
        let Some(driver) = self.pool.open_driver(&conn_id) else {
            crate::shell::toast::show(t!("error.no_connection").to_string(), cx);
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let res = read_all(driver, r.clone()).await;
            let _ = this.update_in(cx, |this, window, cx| match res {
                Err(e) => crate::shell::toast::show(
                    t!("routines.open_error", msg = e.message).to_string(),
                    cx,
                ),
                Ok(o) => {
                    let mut data = this.blank_tab(Some(r.conn_id.clone()), cx);
                    data.sql = o.spec.clone();
                    data.title = Some(r.name.clone());
                    let tab = this.make_tab(&data, window, cx);
                    let mut opened = HashMap::from([(Part::Spec, o.spec)]);
                    let mut hidden = HashMap::new();
                    if let Some(b) = o.body {
                        opened.insert(Part::Body, b.clone());
                        hidden.insert(Part::Body, b);
                    }
                    tab.update(cx, |t, _| {
                        t.routine = Some(Source {
                            r,
                            part: Part::Spec,
                            hidden,
                            opened,
                            status: o.status,
                            errors: Vec::new(),
                            err_offset: 0,
                            busy: false,
                            note: None,
                        });
                    });
                    let s = this.space_mut();
                    s.tabs.push(tab);
                    s.show_alone(&data.id, cx);
                    this.sync_space_conns(this.active_space, cx);
                    this.schedule_save(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Reload: the server's source replaces both parts (unsaved edits are lost).
    pub(crate) fn reload_source(
        &mut self,
        tab: Entity<QueryTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(r) = tab.read(cx).routine.as_ref().map(|s| s.r.clone()) else {
            return;
        };
        let Some(driver) = self.pool.open_driver(&r.conn_id) else {
            crate::shell::toast::show(t!("error.no_connection").to_string(), cx);
            return;
        };
        cx.spawn_in(window, async move |_, cx| {
            let res = read_all(driver, r).await;
            let _ = tab.update_in(cx, |t, window, cx| match res {
                Err(e) => crate::shell::toast::show(
                    t!("routines.open_error", msg = e.message).to_string(),
                    cx,
                ),
                Ok(o) => {
                    let Some(src) = t.routine.as_mut() else {
                        return;
                    };
                    let part = src.part;
                    src.opened = HashMap::from([(Part::Spec, o.spec.clone())]);
                    src.hidden.clear();
                    if let Some(b) = o.body {
                        src.opened.insert(Part::Body, b);
                    }
                    for (p, text) in src.opened.clone() {
                        if p != part {
                            src.hidden.insert(p, text);
                        }
                    }
                    src.status = o.status;
                    src.errors.clear();
                    src.note = None;
                    let text = src.opened.get(&part).cloned().unwrap_or_default();
                    t.set_editor_text(text, window, cx);
                    t.doc.modified = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Compile / Save: conflict check, MySQL DROP + CREATE confirmation, the
    /// Production gate, then the save itself.
    pub(crate) fn compile_source(
        &mut self,
        tab: Entity<QueryTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A restored tab did not know the server flavour yet.
        if let Some(id) = tab.read(cx).routine.as_ref().map(|s| s.r.conn_id.clone())
            && let Some(v) = self.conn_version(&id)
        {
            tab.update(cx, |t, _| {
                if let Some(s) = t.routine.as_mut() {
                    s.r.mariadb = v.contains("MariaDB");
                }
            });
        }
        let (r, part, opened, text) = {
            let t = tab.read(cx);
            let Some(src) = t.routine.as_ref() else {
                return;
            };
            if src.busy {
                return;
            }
            (
                src.r.clone(),
                src.part,
                src.opened.get(&src.part).cloned().unwrap_or_default(),
                t.editor.read(cx).state.read(cx).value().to_string(),
            )
        };
        if text.trim().is_empty() {
            crate::shell::toast::show(t!("routines.empty").to_string(), cx);
            return;
        }
        let Some(driver) = self.pool.open_driver(&r.conn_id) else {
            crate::shell::toast::show(t!("error.no_connection").to_string(), cx);
            return;
        };
        if let Some(want) = routine::oracle_unit_part(r.kind, &text)
            && want != part
        {
            let name = |p: Part| {
                if p == Part::Body {
                    t!("wavea.part_body")
                } else {
                    t!("wavea.part_spec")
                }
                .into_owned()
            };
            let msg = t!("wavea.wrong_part", want = name(want), active = name(part)).into_owned();
            tab.update(cx, |t, cx| {
                if let Some(s) = t.routine.as_mut() {
                    s.note = Some((false, msg.clone()));
                }
                cx.notify();
            });
            crate::shell::toast::show(msg, cx);
            return;
        }
        set_busy(&tab, true, cx);
        cx.spawn_in(window, async move |this, cx| {
            // Changed by someone else since it was opened? (A read error is no conflict.)
            let fresh = read_source(driver, r, part).await.ok();
            let _ = this.update_in(cx, |this, window, cx| {
                set_busy(&tab, false, cx);
                match fresh {
                    Some(f) if !opened.trim().is_empty() && !routine::same_source(&f, &opened) => {
                        this.open_conflict(tab, f, window, cx)
                    }
                    _ => this.confirm_save(tab, window, cx),
                }
            });
        })
        .detach();
    }

    fn open_conflict(
        &mut self,
        tab: Entity<QueryTab>,
        fresh: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let me = cx.entity().downgrade();
        window.open_pop_dialog(cx, move |dialog, _, cx| {
            let t = crate::shell::theme::tokens(cx);
            let (me1, me2, tab1, tab2, fresh1) = (
                me.clone(),
                me.clone(),
                tab.clone(),
                tab.clone(),
                fresh.clone(),
            );
            dialog
                .title(t!("routines.conflict_title").to_string())
                .w(px(W_DLG_M))
                .child(
                    v_flex()
                        .gap(px(S5))
                        .child(
                            div()
                                .text_size(px(TX_SM))
                                .text_color(t.tx2)
                                .whitespace_normal()
                                .child(t!("routines.conflict_body").into_owned()),
                        )
                        .child(
                            h_flex()
                                .gap(px(S4))
                                .child(div().flex_1())
                                .child(
                                    Button::new("cf-cancel")
                                        .h(px(H_ROW))
                                        .label(t!("common.cancel").to_string())
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    Button::new("cf-reload")
                                        .h(px(H_ROW))
                                        .label(t!("routines.reload").to_string())
                                        .on_click(move |_, window, cx| {
                                            window.close_dialog(cx);
                                            let tab = tab1.clone();
                                            let _ = me1.update(cx, |this, cx| {
                                                this.reload_source(tab, window, cx)
                                            });
                                        }),
                                )
                                .child(
                                    Button::new("cf-overwrite")
                                        .h(px(H_ROW))
                                        .primary()
                                        .label(t!("routines.overwrite").to_string())
                                        .on_click(move |_, window, cx| {
                                            window.close_dialog(cx);
                                            let tab = tab2.clone();
                                            // Overwrite: the server's text becomes the new base.
                                            tab.update(cx, |t, _| {
                                                if let Some(s) = t.routine.as_mut() {
                                                    s.opened.insert(s.part, fresh1.clone());
                                                }
                                            });
                                            let _ = me2.update(cx, |this, cx| {
                                                this.confirm_save(tab, window, cx)
                                            });
                                        }),
                                ),
                        ),
                )
        });
    }

    /// MySQL (not MariaDB) has no CREATE OR REPLACE for routines: confirm the
    /// non-atomic DROP + CREATE first.
    /// Oracle: an object the session user does not own, or any object while
    /// connected as APPS, is shared: name it and ask for its name first.
    fn confirm_save(&mut self, tab: Entity<QueryTab>, window: &mut Window, cx: &mut Context<Self>) {
        let Some((r, conn)) = tab
            .read(cx)
            .routine
            .as_ref()
            .map(|s| s.r.clone())
            .and_then(|r| {
                self.conns
                    .iter()
                    .find(|c| c.id == r.conn_id)
                    .cloned()
                    .map(|c| (r, c))
            })
        else {
            return;
        };
        let why = (r.dialect == Dialect::Oracle)
            .then(|| routine::shared_object(&conn.user, &r.schema))
            .flatten();
        let Some(why) = why else {
            return self.confirm_drop_create(tab, window, cx);
        };
        let me = cx.entity().downgrade();
        let typed = cx.new(|cx| InputState::new(window, cx));
        let first = std::cell::Cell::new(true);
        window.open_pop_dialog(cx, move |dialog, window, cx| {
            let t = crate::shell::theme::tokens(cx);
            if first.replace(false) {
                typed.read(cx).focus_handle(cx).focus(window, cx);
            }
            let ok = typed.read(cx).value().trim().eq_ignore_ascii_case(&r.name);
            let text = match why {
                routine::Shared::NotOwner => t!(
                    "wavea.shared_not_owner",
                    user = conn.user.clone(),
                    owner = r.schema.clone(),
                    name = r.name.clone()
                ),
                routine::Shared::Privileged => t!(
                    "wavea.shared_apps",
                    owner = r.schema.clone(),
                    name = r.name.clone()
                ),
            }
            .into_owned();
            let go: Rc<dyn Fn(&mut Window, &mut App)> = {
                let (me, tab) = (me.clone(), tab.clone());
                Rc::new(move |window, cx| {
                    window.close_dialog(cx);
                    let tab = tab.clone();
                    let _ = me.update(cx, |this, cx| this.confirm_drop_create(tab, window, cx));
                })
            };
            let (go_click, go_enter) = (go.clone(), go);
            dialog
                .title(t!("wavea.shared_title").to_string())
                .w(px(W_DLG_M))
                .child(
                    v_flex()
                        .gap(px(S5))
                        .child(
                            div()
                                .text_size(px(TX_SM))
                                .text_color(t.red_text)
                                .whitespace_normal()
                                .child(text),
                        )
                        .child(
                            div()
                                .text_size(px(TX_SM))
                                .text_color(t.tx3)
                                .child(t!("wavea.shared_type", name = r.name.clone()).into_owned()),
                        )
                        .child(Input::new(&typed).px(px(S5)))
                        .child(
                            h_flex()
                                .gap(px(S4))
                                .child(div().flex_1())
                                .child(
                                    Button::new("sh-cancel")
                                        .h(px(H_ROW))
                                        .label(t!("common.cancel").to_string())
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    Button::new("sh-go")
                                        .h(px(H_ROW))
                                        .primary()
                                        .disabled(!ok)
                                        .label(t!("routines.compile").to_string())
                                        .on_click(move |_, window, cx| go_click(window, cx)),
                                ),
                        ),
                )
                .on_ok(move |_, window, cx| {
                    if ok {
                        go_enter(window, cx);
                    }
                    false
                })
        });
    }

    fn confirm_drop_create(
        &mut self,
        tab: Entity<QueryTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(plan) = save_plan_of(&tab, cx) else {
            return;
        };
        if plan.atomic {
            return self.gate_save(tab, window, cx);
        }
        let me = cx.entity().downgrade();
        window.open_pop_dialog(cx, move |dialog, _, cx| {
            let t = crate::shell::theme::tokens(cx);
            let (me, tab) = (me.clone(), tab.clone());
            dialog
                .title(t!("routines.drop_create_title").to_string())
                .w(px(W_DLG_M))
                .child(
                    v_flex()
                        .gap(px(S5))
                        .child(
                            div()
                                .text_size(px(TX_SM))
                                .text_color(t.tx2)
                                .whitespace_normal()
                                .child(t!("routines.drop_create_body").into_owned()),
                        )
                        .child(
                            h_flex()
                                .gap(px(S4))
                                .child(div().flex_1())
                                .child(
                                    Button::new("dc-cancel")
                                        .h(px(H_ROW))
                                        .label(t!("common.cancel").to_string())
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    Button::new("dc-go")
                                        .h(px(H_ROW))
                                        .primary()
                                        .label(t!("routines.save").to_string())
                                        .on_click(move |_, window, cx| {
                                            window.close_dialog(cx);
                                            let tab = tab.clone();
                                            let _ = me.update(cx, |this, cx| {
                                                this.gate_save(tab, window, cx)
                                            });
                                        }),
                                ),
                        ),
                )
        });
    }

    fn gate_save(&mut self, tab: Entity<QueryTab>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(plan) = save_plan_of(&tab, cx) else {
            return;
        };
        let Some(conn_id) = tab.read(cx).routine.as_ref().map(|s| s.r.conn_id.clone()) else {
            return;
        };
        let Some(conn) = self.conns.iter().find(|c| c.id == conn_id).cloned() else {
            return;
        };
        // Each statement is classified whole: a body is never split on its `;`.
        let classified = plan
            .statements
            .iter()
            .map(|s| locus_core::query::types::classify(s))
            .collect();
        let preview = plan.statements.join("\n;\n");
        let go: crate::prod::Cont = {
            let tab = tab.clone();
            Rc::new(move |wb, window, cx| wb.run_save(tab.clone(), window, cx))
        };
        self.gate(
            crate::prod::Gated {
                tab: Some(tab),
                conn,
                classified,
                preview,
                go,
            },
            window,
            cx,
        );
    }

    /// Sends the save. Only the gate calls this.
    fn run_save(&mut self, tab: Entity<QueryTab>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(plan) = save_plan_of(&tab, cx) else {
            return;
        };
        let (r, part, text) = {
            let t = tab.read(cx);
            let Some(s) = t.routine.as_ref() else { return };
            (
                s.r.clone(),
                s.part,
                t.editor.read(cx).state.read(cx).value().to_string(),
            )
        };
        let Some(driver) = self.pool.open_driver(&r.conn_id) else {
            crate::shell::toast::show(t!("error.no_connection").to_string(), cx);
            return;
        };
        let offset = routine::error_line_offset(&text);
        set_busy(&tab, true, cx);
        let conn_id = r.conn_id.clone();
        let oracle = r.dialect == Dialect::Oracle;
        cx.spawn_in(window, async move |this, cx| {
            let res = save(driver, r, part, plan.statements).await;
            tab.update(cx, |t, cx| {
                let Some(src) = t.routine.as_mut() else {
                    return;
                };
                src.busy = false;
                match res {
                    Err(e) => {
                        src.errors.clear();
                        src.note = Some((
                            false,
                            t!("routines.save_failed", msg = e.message).into_owned(),
                        ));
                    }
                    Ok(s) => {
                        src.err_offset = offset;
                        src.errors = s.errors;
                        if !s.status.is_empty() {
                            src.status = s.status;
                        }
                        for (p, f) in s.fresh {
                            // The hidden part's unsaved text stays; only its baseline moves.
                            src.opened.insert(p, f);
                        }
                        src.note = Some(if s.with_errors {
                            (false, t!("routines.compiled_errors").into_owned())
                        } else if oracle {
                            (true, t!("routines.compiled_ok").into_owned())
                        } else {
                            (true, t!("routines.saved_ok").into_owned())
                        });
                        t.doc.baseline = text;
                        t.doc.modified = false;
                    }
                }
                cx.notify();
            });
            let _ = this.update(cx, |this, cx| {
                this.after_run(&conn_id, cx);
                this.objects.update(cx, |o, cx| o.refresh(cx));
            });
        })
        .detach();
    }
}

fn set_busy(tab: &Entity<QueryTab>, busy: bool, cx: &mut App) {
    tab.update(cx, |t, cx| {
        if let Some(s) = t.routine.as_mut() {
            s.busy = busy;
            cx.notify();
        }
    });
}

fn save_plan_of(tab: &Entity<QueryTab>, cx: &App) -> Option<routine::SavePlan> {
    let t = tab.read(cx);
    let s = t.routine.as_ref()?;
    let text = t.editor.read(cx).state.read(cx).value().to_string();
    Some(routine::save_plan(
        s.r.dialect,
        s.r.mariadb,
        &s.r.schema,
        s.r.kind,
        &s.r.name,
        &text,
    ))
}
