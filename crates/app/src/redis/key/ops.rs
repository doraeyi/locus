use super::*;

impl KeyView {
    // ---- writes -------------------------------------------------------------------------

    /// Sends commands one after another, then reloads. Blocked while the Production lock is on.
    pub(super) fn write(&mut self, cmds: Vec<Vec<Vec<u8>>>, cx: &mut Context<Self>) {
        self.write_cmds(cmds, false, cx);
    }

    /// An edit plan: in one MULTI / EXEC when the plan says so.
    pub(super) fn write_plan(
        &mut self,
        plan: locus_core::redis::redis_edit::EditPlan,
        cx: &mut Context<Self>,
    ) {
        if !plan.cmds.is_empty() {
            self.write_cmds(plan.cmds, plan.atomic, cx);
        }
    }

    fn write_cmds(&mut self, cmds: Vec<Vec<Vec<u8>>>, atomic: bool, cx: &mut Context<Self>) {
        if self.ctx.locked() {
            cx.emit(RedisEvent::Locked);
            return;
        }
        run(
            cx,
            &self.ctx,
            move |d| async move {
                if atomic {
                    return d.atomic(&cmds).await;
                }
                for c in cmds {
                    d.cmd(&c).await?;
                }
                Ok(())
            },
            |this: &mut Self, r: Result<(), String>, cx| {
                if let Err(e) = r {
                    crate::shell::toast::show(e.clone(), cx);
                    this.error = Some(e);
                    this.structural = false;
                    this.deleted = false;
                    // A failed save keeps what was typed.
                    if this.is_dirty(cx) {
                        return cx.notify();
                    }
                }
                let structural = std::mem::take(&mut this.structural);
                if structural {
                    let gone = this.deleted;
                    cx.emit(RedisEvent::Selected((!gone).then(|| this.key.clone())));
                    cx.emit(RedisEvent::KeyChanged);
                } else {
                    cx.emit(RedisEvent::MetaChanged(this.key.clone()));
                }
                this.load(cx);
            },
        )
        .detach();
    }

    fn cmd(parts: &[&str]) -> Vec<Vec<u8>> {
        parts.iter().map(|p| p.as_bytes().to_vec()).collect()
    }

    pub(super) fn guard(&self, cx: &mut Context<Self>) -> bool {
        if self.ctx.locked() {
            cx.emit(RedisEvent::Locked);
            return false;
        }
        true
    }

    fn weak_ok(
        cx: &mut Context<Self>,
        f: impl Fn(&mut Self, Vec<String>, &mut Context<Self>) + 'static,
    ) -> Rc<dyn Fn(Vec<String>, &mut Window, &mut App)> {
        let me = cx.entity().downgrade();
        Rc::new(move |vals, _, cx| {
            let _ = me.update(cx, |this, cx| f(this, vals, cx));
        })
    }

    pub(super) fn edit_string(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Body::Str { raw, .. } = &self.body else {
            return;
        };
        let is_json = self.meta.as_ref().is_some_and(|m| m.ty == "ReJSON-RL");
        let total = self.meta.as_ref().map_or(0, |m| m.len);
        let Ok(text) = String::from_utf8(raw.clone()) else {
            crate::shell::toast::show(t!("redis.binary_readonly").to_string(), cx);
            return;
        };
        let partial = !is_json && raw.len() as u64 != total;
        if partial || !self.guard(cx) {
            if partial {
                crate::shell::toast::show(t!("redis.too_big_edit").to_string(), cx);
            }
            return;
        }
        let ok = Self::weak_ok(cx, move |this, v, cx| {
            if is_json {
                if serde_json::from_str::<serde_json::Value>(&v[0]).is_err() {
                    crate::shell::toast::show(t!("redis.json_invalid").to_string(), cx);
                    return;
                }
                let cmd = vec![
                    b"JSON.SET".to_vec(),
                    this.key.clone().into_bytes(),
                    b"$".to_vec(),
                    v[0].clone().into_bytes(),
                ];
                this.write(vec![cmd], cx);
                return;
            }
            let cmd = vec![
                b"SET".to_vec(),
                this.key.clone().into_bytes(),
                v[0].clone().into_bytes(),
                b"KEEPTTL".to_vec(),
            ];
            this.write(vec![cmd], cx);
        });
        prompt(
            window,
            cx,
            t!("redis.edit_value").into_owned(),
            vec![Field::text(self.key.clone(), text)],
            t!("redis.save").into_owned(),
            ok,
        );
    }

    pub(crate) fn set_ttl(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(cx) {
            return;
        }
        let ok = Self::weak_ok(cx, |this, v, cx| {
            let s = v[0].trim();
            let key = this.key.as_str();
            if s.is_empty() || s == "0" || s.eq_ignore_ascii_case("persist") {
                this.write(vec![Self::cmd(&["PERSIST", key])], cx);
            } else if let Some(secs) = core::parse_ttl_input(s) {
                this.write(vec![Self::cmd(&["EXPIRE", key, &secs.to_string()])], cx);
            } else {
                crate::shell::toast::show(t!("redis.ttl_invalid").to_string(), cx);
            }
        });
        let cur = self
            .meta
            .as_ref()
            .and_then(|m| m.ttl_ms)
            .map(|ms| (ms / 1000).to_string())
            .unwrap_or_default();
        prompt(
            window,
            cx,
            t!("redis.ttl_title").into_owned(),
            vec![Field::line(t!("redis.ttl_hint").into_owned(), cur)],
            t!("redis.save").into_owned(),
            ok,
        );
    }

    pub(crate) fn rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(cx) {
            return;
        }
        let ok = Self::weak_ok(cx, |this, v, cx| {
            let new = v[0].trim().to_string();
            if new.is_empty() || new == this.key {
                return;
            }
            let old = std::mem::replace(&mut this.key, new.clone());
            // RENAME replaces an existing target: the user typed it, so that is intended.
            this.structural = true;
            this.write(vec![Self::cmd(&["RENAME", &old, &new])], cx);
        });
        prompt(
            window,
            cx,
            t!("redis.rename_title").into_owned(),
            vec![Field::line(
                t!("redis.new_name").into_owned(),
                self.key.clone(),
            )],
            t!("redis.rename").into_owned(),
            ok,
        );
    }

    pub(crate) fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(cx) {
            return;
        }
        let ok = Self::weak_ok(cx, |this, _, cx| {
            let key = this.key.clone();
            this.structural = true;
            this.deleted = true;
            this.write(vec![Self::cmd(&["DEL", &key])], cx);
        });
        let ok2 = ok.clone();
        confirm(
            window,
            cx,
            t!("redis.delete_title").into_owned(),
            t!("redis.delete_body", key = self.key.clone()).into_owned(),
            t!("redis.delete").into_owned(),
            true,
            Rc::new(move |w, cx| ok2(vec![], w, cx)),
        );
    }

    /// "Add" dialog of the current type.
    pub(super) fn add_item(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(cx) {
            return;
        }
        let ty = self.meta.as_ref().map(|m| m.ty.clone()).unwrap_or_default();
        let (title, fields): (String, Vec<Field>) = match ty.as_str() {
            "hash" => (
                t!("redis.add_field").into_owned(),
                vec![
                    Field::line(t!("redis.field").into_owned(), ""),
                    Field::text(t!("redis.value").into_owned(), ""),
                ],
            ),
            "list" => (
                t!("redis.push_tail").into_owned(),
                vec![Field::text(t!("redis.value").into_owned(), "")],
            ),
            "set" => (
                t!("redis.add_member").into_owned(),
                vec![Field::line(t!("redis.member").into_owned(), "")],
            ),
            "zset" => (
                t!("redis.add_member").into_owned(),
                vec![
                    Field::line(t!("redis.member").into_owned(), ""),
                    Field::line(t!("redis.score").into_owned(), "0"),
                ],
            ),
            _ => return,
        };
        let ok = Self::weak_ok(cx, move |this, v, cx| {
            let key = this.key.as_bytes().to_vec();
            let b = |i: usize| v[i].clone().into_bytes();
            let cmd = match ty.as_str() {
                "hash" if !v[0].is_empty() => vec![b"HSET".to_vec(), key, b(0), b(1)],
                "list" => vec![b"RPUSH".to_vec(), key, b(0)],
                "set" if !v[0].is_empty() => vec![b"SADD".to_vec(), key, b(0)],
                "zset" if v[1].trim().parse::<f64>().is_ok() && !v[0].is_empty() => {
                    vec![b"ZADD".to_vec(), key, v[1].trim().as_bytes().to_vec(), b(0)]
                }
                _ => return,
            };
            this.write(vec![cmd], cx);
        });
        prompt(window, cx, title, fields, t!("redis.add").into_owned(), ok);
    }

    pub(super) fn push_head(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(cx) {
            return;
        }
        let ok = Self::weak_ok(cx, |this, v, cx| {
            let cmd = vec![
                b"LPUSH".to_vec(),
                this.key.clone().into_bytes(),
                v[0].clone().into_bytes(),
            ];
            this.write(vec![cmd], cx);
        });
        prompt(
            window,
            cx,
            t!("redis.push_head").into_owned(),
            vec![Field::text(t!("redis.value").into_owned(), "")],
            t!("redis.add").into_owned(),
            ok,
        );
    }

    pub(super) fn row_count(&self) -> usize {
        match &self.body {
            Body::Str { lines, .. } => lines.len(),
            Body::Hash { rows, .. } => rows.len(),
            Body::List { rows } | Body::Set { rows, .. } => rows.len(),
            Body::Zset { rows } => rows.len(),
            Body::Stream { rows, .. } => rows.len(),
            _ => 0,
        }
    }

    pub(super) fn edit_row(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if !self.guard(cx) {
            return;
        }
        let key = self.key.as_bytes().to_vec();
        match &self.body {
            Body::Hash { rows, .. } => {
                let Some((f, v)) = rows.get(ix).cloned() else {
                    return;
                };
                let Ok(value) = String::from_utf8(v) else {
                    return crate::shell::toast::show(t!("redis.binary_readonly").to_string(), cx);
                };
                let ok = Self::weak_ok(cx, move |this, vals, cx| {
                    this.write(
                        vec![vec![
                            b"HSET".to_vec(),
                            key.clone(),
                            f.clone(),
                            vals[0].clone().into_bytes(),
                        ]],
                        cx,
                    )
                });
                prompt(
                    window,
                    cx,
                    t!("redis.edit_value").into_owned(),
                    vec![Field::text(
                        String::from_utf8_lossy(&rows[ix].0).into_owned(),
                        value,
                    )],
                    t!("redis.save").into_owned(),
                    ok,
                );
            }
            Body::List { rows } => {
                let Some(v) = rows.get(ix).cloned() else {
                    return;
                };
                let Ok(value) = String::from_utf8(v) else {
                    return crate::shell::toast::show(t!("redis.binary_readonly").to_string(), cx);
                };
                let index = (self.page * PAGE + ix as u64).to_string().into_bytes();
                let ok = Self::weak_ok(cx, move |this, vals, cx| {
                    this.write(
                        vec![vec![
                            b"LSET".to_vec(),
                            key.clone(),
                            index.clone(),
                            vals[0].clone().into_bytes(),
                        ]],
                        cx,
                    )
                });
                prompt(
                    window,
                    cx,
                    t!("redis.edit_value").into_owned(),
                    vec![Field::text(
                        format!("[{}]", self.page * PAGE + ix as u64),
                        value,
                    )],
                    t!("redis.save").into_owned(),
                    ok,
                );
            }
            Body::Zset { rows } => {
                let Some((m, s)) = rows.get(ix).cloned() else {
                    return;
                };
                let ok = Self::weak_ok(cx, move |this, vals, cx| {
                    if vals[0].trim().parse::<f64>().is_ok() {
                        this.write(
                            vec![vec![
                                b"ZADD".to_vec(),
                                key.clone(),
                                vals[0].trim().as_bytes().to_vec(),
                                m.clone(),
                            ]],
                            cx,
                        );
                    } else {
                        crate::shell::toast::show(t!("redis.score_invalid").to_string(), cx);
                    }
                });
                prompt(
                    window,
                    cx,
                    t!("redis.edit_score").into_owned(),
                    vec![Field::line(t!("redis.score").into_owned(), s.to_string())],
                    t!("redis.save").into_owned(),
                    ok,
                );
            }
            _ => {}
        }
    }

    // ---- in-place cell edit -------------------------------------------------------------

    /// The bytes of one cell, when that cell can be edited.
    fn cell_bytes(&self, ix: usize, col: u8) -> Option<Vec<u8>> {
        match (&self.body, col) {
            (Body::Hash { rows, .. }, 0) => rows.get(ix).map(|r| r.0.clone()),
            (Body::Hash { rows, .. }, 1) => rows.get(ix).map(|r| r.1.clone()),
            (Body::List { rows }, 1) => rows.get(ix).cloned(),
            (Body::Set { rows, .. }, 1) => rows.get(ix).cloned(),
            (Body::Zset { rows }, 0) => rows.get(ix).map(|r| r.1.to_string().into_bytes()),
            (Body::Zset { rows }, 1) => rows.get(ix).map(|r| r.0.clone()),
            _ => None,
        }
    }

    /// The edit that turns cell (`ix`, `col`) into `new`.
    fn cell_edit(&self, ix: usize, col: u8, new: &str) -> Option<core_edit::CellEdit> {
        use core_edit::CellEdit as E;
        let nb = new.as_bytes().to_vec();
        Some(match (&self.body, col) {
            (Body::Hash { rows, .. }, 1) => E::HashValue {
                field: rows.get(ix)?.0.clone(),
                value: nb,
            },
            (Body::Hash { rows, .. }, 0) if !new.is_empty() => {
                let (old, value) = rows.get(ix)?.clone();
                E::HashField {
                    old,
                    new: nb,
                    value,
                }
            }
            (Body::List { rows }, 1) if ix < rows.len() => E::ListElem {
                index: self.page * PAGE + ix as u64,
                value: nb,
            },
            (Body::Set { rows, .. }, 1) => E::SetMember {
                old: rows.get(ix)?.clone(),
                new: nb,
            },
            (Body::Zset { rows }, 0) => E::ZsetScore {
                member: rows.get(ix)?.0.clone(),
                score: new.to_string(),
            },
            (Body::Zset { rows }, 1) => {
                let (old, score) = rows.get(ix)?.clone();
                E::ZsetMember {
                    old,
                    new: nb,
                    score,
                }
            }
            _ => return None,
        })
    }

    /// Double-click or F2: the cell turns into a text field.
    pub(super) fn start_cell(
        &mut self,
        ix: usize,
        col: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sel = Some((ix, col));
        cx.notify();
        if self
            .cell
            .as_ref()
            .is_some_and(|c| c.ix == ix && c.col == col)
        {
            return;
        }
        let Some(bytes) = self.cell_bytes(ix, col) else {
            return;
        };
        if !self.guard(cx) {
            return;
        }
        let Ok(text) = String::from_utf8(bytes) else {
            return crate::shell::toast::show(t!("redis.binary_readonly").to_string(), cx);
        };
        if text.contains(['\n', '\r']) {
            // A one-line field would flatten it: the dialog edits it whole.
            return if col == 1 && matches!(self.body, Body::Hash { .. } | Body::List { .. }) {
                self.edit_row(ix, window, cx)
            } else {
                crate::shell::toast::show(t!("redis.binary_readonly").to_string(), cx)
            };
        }
        let input = cx.new(|cx| {
            let mut s = InputState::new(window, cx);
            s.set_value(text.clone(), window, cx);
            s
        });
        let sub = cx.subscribe_in(
            &input,
            window,
            |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::PressEnter { .. } => this.commit_cell(window, cx),
                InputEvent::Blur => this.cancel_cell(cx),
                _ => {}
            },
        );
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.cell = Some(CellEditor {
            ix,
            col,
            input,
            orig: text,
            _sub: sub,
        });
        cx.notify();
    }

    pub(super) fn cancel_cell(&mut self, cx: &mut Context<Self>) {
        if self.cell.take().is_some() {
            cx.notify();
        }
    }

    /// Enter: sends the edit and reloads. A bad score keeps the field open.
    pub(super) fn commit_cell(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((ix, col, new, orig)) = self.cell.as_ref().map(|c| {
            (
                c.ix,
                c.col,
                c.input.read(cx).value().to_string(),
                c.orig.clone(),
            )
        }) else {
            return;
        };
        let plan = match self.cell_edit(ix, col, &new) {
            Some(e) if new != orig => core_edit::plan_edit(self.key.as_bytes(), &e),
            _ => Ok(core_edit::EditPlan {
                cmds: vec![],
                atomic: false,
            }),
        };
        let Ok(plan) = plan else {
            return crate::shell::toast::show(t!("redis.score_invalid").to_string(), cx);
        };
        self.cell = None;
        self.focus.focus(window, cx);
        self.write_plan(plan, cx);
        cx.notify();
    }

    pub(super) fn delete_row(&mut self, ix: usize, cx: &mut Context<Self>) {
        let key = self.key.as_bytes().to_vec();
        let cmds = match &self.body {
            Body::Hash { rows, .. } => rows
                .get(ix)
                .map(|(f, _)| vec![vec![b"HDEL".to_vec(), key, f.clone()]]),
            Body::Set { rows, .. } => rows
                .get(ix)
                .map(|m| vec![vec![b"SREM".to_vec(), key, m.clone()]]),
            Body::Zset { rows } => rows
                .get(ix)
                .map(|(m, _)| vec![vec![b"ZREM".to_vec(), key, m.clone()]]),
            // LREM removes by value: mark the element at the index, then remove the mark.
            Body::List { rows } if ix < rows.len() => {
                let index = (self.page * PAGE + ix as u64).to_string().into_bytes();
                let mark = format!("__wb_del_{}__", self.gen_).into_bytes();
                Some(vec![
                    vec![b"LSET".to_vec(), key.clone(), index, mark.clone()],
                    vec![b"LREM".to_vec(), key, b"1".to_vec(), mark],
                ])
            }
            _ => None,
        };
        if let Some(c) = cmds {
            self.write(c, cx);
        }
    }
}
