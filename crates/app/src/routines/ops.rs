use super::mysql_save::{Failed, Kept};
use super::*;
use crate::ui::input;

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
                    data.sql = o.parts.get(&Part::Spec).cloned().unwrap_or_default();
                    data.title = Some(r.name.clone());
                    let tab = this.make_tab(&data, window, cx);
                    let owner = cx.entity().downgrade();
                    tab.update(cx, |t, _| {
                        let mut src = Source::new(r, Part::Spec, owner);
                        src.set_server(o);
                        t.routine = Some(src);
                    });
                    let s = this.space_mut();
                    s.add_tab(tab, cx);
                    s.show_alone(&data.id, cx);
                    this.sync_space_conns(this.active_space, cx);
                    this.schedule_save(cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Reload was clicked: unsaved edits in either part are given up only when the user agrees.
    pub(crate) fn request_reload_source(
        &mut self,
        tab: Entity<QueryTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !tab.read(cx).any_part_dirty(cx) {
            return self.reload_source(tab, window, cx);
        }
        let name = tab.read(cx).display_title(cx);
        self.confirm_discard(
            t!("routines.reload_title").into_owned(),
            t!("routines.reload_body", name = name).into_owned(),
            Rc::new(move |wb, window, cx| wb.reload_source(tab.clone(), window, cx)),
            window,
            cx,
        );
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
                    src.set_server(o);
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
                src.opened.get(&src.part).cloned(),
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
                    Some(f) if opened.is_some_and(|o| !routine::same_source(&f, &o)) => {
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
                                .text_size(text_rem(TX_SM))
                                .text_color(t.tx2)
                                .whitespace_normal()
                                .child(t!("routines.conflict_body").into_owned()),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(S4))
                                .child(div().flex_1())
                                .child(
                                    btn::secondary("cf-cancel")
                                        .label(t!("common.cancel").to_string())
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    btn::secondary("cf-reload")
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
                                    btn::danger("cf-overwrite")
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
                                .text_size(text_rem(TX_SM))
                                .text_color(t.red_text)
                                .whitespace_normal()
                                .child(text),
                        )
                        .child(
                            div()
                                .text_size(text_rem(TX_SM))
                                .text_color(t.tx3)
                                .child(t!("wavea.shared_type", name = r.name.clone()).into_owned()),
                        )
                        .child(input::field(&typed))
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(S4))
                                .child(div().flex_1())
                                .child(
                                    btn::secondary("sh-cancel")
                                        .label(t!("common.cancel").to_string())
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    btn::primary("sh-go")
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
                                .text_size(text_rem(TX_SM))
                                .text_color(t.tx2)
                                .whitespace_normal()
                                .child(t!("routines.drop_create_body").into_owned()),
                        )
                        .child(
                            h_flex()
                                .items_center()
                                .gap(px(S4))
                                .child(div().flex_1())
                                .child(
                                    btn::secondary("dc-cancel")
                                        .label(t!("common.cancel").to_string())
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    btn::primary("dc-go")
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
        set_busy(&tab, true, cx);
        let conn_id = r.conn_id.clone();
        let oracle = r.dialect == Dialect::Oracle;
        cx.spawn_in(window, async move |this, cx| {
            let res = save(driver, r, part, plan).await;
            let mut lost = None;
            tab.update(cx, |t, cx| {
                let Some(src) = t.routine.as_mut() else {
                    return;
                };
                src.busy = false;
                match res {
                    Err(f) => {
                        src.errors.clear();
                        src.note = Some((false, failure_text(&src.r, &f)));
                        if let Kept::Lost { text, .. } = f.kept {
                            lost = Some(text);
                        }
                    }
                    Ok(s) => {
                        src.note = Some(if s.with_errors {
                            (false, t!("routines.compiled_errors").into_owned())
                        } else if oracle {
                            (true, t!("routines.compiled_ok").into_owned())
                        } else {
                            (true, t!("routines.saved_ok").into_owned())
                        });
                        if src.part == part {
                            src.errors = s.errors;
                            for e in &mut src.errors {
                                (e.line, e.col) = routine::error_position(&text, e.line, e.col);
                            }
                        }
                        if !s.status.is_empty() {
                            src.status = s.status;
                        }
                        t.after_save(part, text, s.fresh, cx);
                    }
                }
                cx.notify();
            });
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(text) = lost {
                    this.keep_lost_original(&tab, text, window, cx);
                }
                this.schedule_save(cx);
                this.after_run(&conn_id, cx);
                this.objects.update(cx, |o, cx| o.refresh(cx));
            });
        })
        .detach();
    }

    /// The dropped original as an unsaved query tab next to the Source tab: the
    /// only copy left, kept over a restart like every tab.
    pub(super) fn keep_lost_original(
        &mut self,
        tab: &Entity<QueryTab>,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(r) = tab.read(cx).routine.as_ref().map(|s| s.r.clone()) else {
            return;
        };
        let mut data = self.blank_tab(Some(r.conn_id.clone()), cx);
        data.sql = text;
        data.title = Some(original_title(&r));
        data.modified = true;
        let kept = self.make_tab(&data, window, cx);
        let ix = self
            .spaces
            .iter()
            .position(|s| s.tabs.contains(tab))
            .unwrap_or(self.active_space);
        self.spaces[ix].add_tab(kept, cx);
        self.sync_space_conns(ix, cx);
        cx.notify();
    }
}

fn original_title(r: &SourceRef) -> String {
    t!("routines.original_tab", name = r.name.clone()).into_owned()
}

/// Why a save failed and what that did to the object.
pub(super) fn failure_text(r: &SourceRef, f: &Failed) -> String {
    let msg = f.err.message.clone();
    match &f.kept {
        Kept::Untouched => t!("routines.save_failed", msg = msg),
        Kept::Unreadable => t!("routines.save_unreadable", msg = msg),
        Kept::NotRestorable => t!("routines.save_not_restorable", msg = msg),
        Kept::Restored => t!("routines.save_restored", msg = msg),
        Kept::Lost { why, .. } => t!(
            "routines.save_lost",
            msg = msg,
            name = format!("{}.{}", r.schema, r.name),
            err = why.clone(),
            tab = original_title(r)
        ),
    }
    .into_owned()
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
