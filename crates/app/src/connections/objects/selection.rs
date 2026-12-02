use super::*;

impl ObjectTree {
    pub fn set_filter(&mut self, q: &str, cx: &mut Context<Self>) {
        let q = q.trim().to_lowercase();
        if q != self.filter {
            self.filter = q;
            self.search_server(cx);
            self.rebuild();
            cx.notify();
        }
    }

    pub fn schema_list(&self, conn: &str) -> SchemaList {
        match self.schemas.get(conn) {
            None => SchemaList::NotLoaded,
            Some(Load::Loading) => SchemaList::Loading,
            Some(Load::Loaded(_)) => SchemaList::Loaded,
            Some(Load::Failed(_)) => SchemaList::Failed,
        }
    }
}

fn row_sel(r: &Row) -> Option<Sel> {
    match r {
        Row::Object {
            conn, schema, obj, ..
        } => Some(Sel {
            conn: conn.clone(),
            schema: schema.clone(),
            name: obj.name.clone(),
            kind: obj.kind,
        }),
        _ => None,
    }
}

impl ObjectTree {
    /// Whether the connection's engine renames this kind of object with one statement.
    pub(super) fn can_rename(&self, conn: &str, kind: ObjectKind) -> bool {
        self.driver(conn).is_some_and(|d| {
            locus_core::query::rename::can_rename(crate::results::ui::dialect_of(Some(&d)), kind)
        })
    }

    pub(super) fn selected_ix(&self) -> Option<usize> {
        let sel = self.selected.as_ref()?;
        self.rows
            .iter()
            .position(|(_, r)| row_sel(r).as_ref() == Some(sel))
    }

    /// A click on a table or view row: selects it and takes the keyboard.
    /// Returns false when the click landed in the row's own rename field.
    pub(super) fn select_row(
        &mut self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let sel = self.rows.get(ix).and_then(|(_, r)| row_sel(r));
        if self
            .edit
            .as_ref()
            .is_some_and(|e| Some(&e.sel) == sel.as_ref())
        {
            return false;
        }
        self.drop_edit(window, cx);
        self.selected = sel;
        self.focus.focus(window, cx);
        cx.notify();
        true
    }

    /// Up / Down: the previous / next table or view row.
    pub(super) fn move_selection(&mut self, down: bool, cx: &mut Context<Self>) {
        let cur = self.selected_ix();
        let ix = if down {
            let from = cur.map_or(0, |i| i + 1);
            (from..self.rows.len()).find(|i| row_sel(&self.rows[*i].1).is_some())
        } else {
            let to = cur.unwrap_or(self.rows.len());
            (0..to).rev().find(|i| row_sel(&self.rows[*i].1).is_some())
        };
        if let Some(ix) = ix {
            self.selected = row_sel(&self.rows[ix].1);
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    /// Whether a table or view is selected (and still listed).
    pub fn has_selection(&self) -> bool {
        self.selected_ix().is_some()
    }

    /// F2 / "Rename…": the selected row's name becomes a text field with the whole name
    /// selected. Returns false when there is nothing to rename.
    pub fn begin_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.edit.is_some() {
            return true;
        }
        let Some(ix) = self.selected_ix() else {
            return false;
        };
        let Some(sel) = self.selected.clone() else {
            return false;
        };
        if !self.can_rename(&sel.conn, sel.kind) {
            crate::shell::toast::show(t!("rename.unsupported").to_string(), cx);
            return true;
        }
        let input = cx.new(|cx| InputState::new(window, cx).default_value(sel.name.clone()));
        let sub = cx.subscribe_in(
            &input,
            window,
            |this, _, ev: &InputEvent, window, cx| match ev {
                InputEvent::PressEnter { .. } => this.commit_rename(window, cx),
                InputEvent::Blur => this.blur_rename(window, cx),
                _ => {}
            },
        );
        input.update(cx, |s, cx| {
            s.focus(window, cx);
            s.select_all(window, cx);
        });
        self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        self.edit = Some(RenameEdit {
            sel,
            input,
            running: false,
            _sub: sub,
        });
        cx.notify();
        true
    }

    /// Enter: an empty or unchanged name just closes the field; otherwise the shell runs it.
    fn commit_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(e) = self.edit.as_ref() else { return };
        if e.running {
            return;
        }
        let typed = e.input.read(cx).value().to_string();
        let Some(new) = locus_core::query::rename::new_name(&e.sel.name, &typed) else {
            return self.drop_edit(window, cx);
        };
        let req = RenameReq {
            conn_id: e.sel.conn.clone(),
            schema: e.sel.schema.clone(),
            kind: e.sel.kind,
            old: e.sel.name.clone(),
            new,
        };
        cx.emit(ObjectsEvent::Rename(req));
    }

    /// The field lost the keyboard: leaving it cancels the rename. A dialog (the Production
    /// confirmation) takes the focus on purpose, and the field gets it back when the dialog
    /// closes, so the decision waits a moment and looks again.
    fn blur_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.edit.as_ref().map(|e| e.input.entity_id()) else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(150))
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                let Some(e) = this.edit.as_ref() else { return };
                if e.input.entity_id() == id
                    && !e.running
                    && !window.has_active_dialog(cx)
                    && !e.input.read(cx).focus_handle(cx).is_focused(window)
                {
                    this.drop_edit(window, cx);
                }
            });
        })
        .detach();
    }

    /// Esc (through the shell): closes the field. False when none was open.
    pub fn cancel_rename(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.edit.is_none() {
            return false;
        }
        self.drop_edit(window, cx);
        true
    }

    /// Closes the field without a rename; the keyboard goes back to the tree.
    fn drop_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.edit.take().is_some() {
            self.focus.focus(window, cx);
            cx.notify();
        }
    }

    /// The statement was handed to the server: the field stays until the answer.
    pub fn rename_running(&mut self, cx: &mut Context<Self>) {
        if let Some(e) = self.edit.as_mut() {
            e.running = true;
            cx.notify();
        }
    }

    /// The rename failed (the shell shows the error): the field is editable again, text kept.
    pub fn rename_failed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(e) = self.edit.as_mut() {
            e.running = false;
            e.input.update(cx, |s, cx| s.focus(window, cx));
            cx.notify();
        }
    }

    /// The rename went through: the field closes, the schema's node is read again and the
    /// renamed row stays selected.
    pub fn rename_succeeded(
        &mut self,
        req: &RenameReq,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let was_open = self
            .expanded
            .remove(&key(&[&req.conn_id, &req.schema, &req.old]));
        if was_open {
            self.expanded
                .insert(key(&[&req.conn_id, &req.schema, &req.new]));
        }
        self.edit = None;
        self.selected = Some(Sel {
            conn: req.conn_id.clone(),
            schema: req.schema.clone(),
            name: req.new.clone(),
            kind: req.kind,
        });
        self.reveal = true;
        self.refresh_schema(&req.conn_id, &req.schema, cx);
        self.focus.focus(window, cx);
    }

    /// Reads one schema's objects again (its open folders and columns), nothing else.
    fn refresh_schema(&mut self, conn: &str, schema: &str, cx: &mut Context<Self>) {
        crate::diagram::meta::invalidate(conn, Some(schema));
        self.objects.remove(&(conn.to_string(), schema.to_string()));
        self.columns.retain(|k, _| !(k.0 == conn && k.1 == schema));
        self.lists.retain(|k, _| !(k.0 == conn && k.1 == schema));
        self.pages.retain(|k, _| !(k.0 == conn && k.1 == schema));
        self.found.retain(|k, _| !(k.0 == conn && k.1 == schema));
        let open: Vec<String> = self
            .expanded
            .iter()
            .filter(|k| {
                let mut p = k.split('\u{1f}');
                p.next() == Some(conn) && p.next() == Some(schema)
            })
            .cloned()
            .collect();
        for k in open {
            let p: Vec<&str> = k.split('\u{1f}').collect();
            match p.len() {
                2 => {
                    if !self.paged(conn) {
                        self.load_objects(conn, schema, cx);
                    }
                }
                3 if p[2].starts_with('#') => {
                    if let Some(kind) = self
                        .kinds(conn)
                        .into_iter()
                        .find(|kind| folder_key(conn, schema, *kind) == k)
                    {
                        if !self.is_table_list(conn, kind) {
                            self.load_list(conn, schema, kind, cx);
                        } else if !self
                            .objects
                            .contains_key(&(conn.to_string(), schema.to_string()))
                        {
                            self.load_objects(conn, schema, cx);
                        }
                    }
                }
                3 => self.load_columns(conn, schema, p[2], cx),
                _ => {}
            }
        }
        self.rebuild();
        cx.notify();
    }
}
