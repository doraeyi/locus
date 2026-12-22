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

pub(super) fn row_sel(r: &Row) -> Option<Sel> {
    match r {
        Row::Object {
            conn, schema, obj, ..
        } => Some(Sel {
            conn: conn.clone(),
            schema: schema.clone(),
            name: obj.name.clone(),
            kind: db_kind(obj.kind),
            parent: None,
        }),
        Row::Entry {
            conn,
            schema,
            kind,
            entry,
        } => Some(Sel {
            conn: conn.clone(),
            schema: schema.clone(),
            name: entry.name.clone(),
            kind: *kind,
            parent: entry.parent.clone(),
        }),
        _ => None,
    }
}

impl Sel {
    /// The kind as F2 knows it: only tables and views are renamed.
    fn table_kind(&self) -> Option<ObjectKind> {
        match self.kind {
            DbObjectKind::Table => Some(ObjectKind::Table),
            DbObjectKind::View => Some(ObjectKind::View),
            _ => None,
        }
    }

    pub(super) fn ddl_event(&self) -> ObjectsEvent {
        ObjectsEvent::ShowDdl {
            conn_id: self.conn.clone(),
            schema: self.schema.clone(),
            kind: self.kind,
            name: self.name.clone(),
        }
    }

    pub(super) fn source_event(&self) -> ObjectsEvent {
        ObjectsEvent::OpenSource {
            conn_id: self.conn.clone(),
            schema: self.schema.clone(),
            kind: self.kind,
            name: self.name.clone(),
        }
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

    /// Enter or a double click: the rows of a table or view, the source or DDL of the rest.
    pub(super) fn open_row(&mut self, ix: usize, cx: &mut Context<Self>) {
        match self.rows.get(ix).map(|(_, r)| r) {
            Some(Row::Object { .. }) => self.open_table(ix, cx),
            Some(r @ Row::Entry { .. }) => {
                if let Some(sel) = row_sel(r) {
                    cx.emit(if self.has_source(&sel.conn, sel.kind) {
                        sel.source_event()
                    } else {
                        sel.ddl_event()
                    });
                }
            }
            _ => {}
        }
    }

    /// A click on an object's row: selects it and takes the keyboard.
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

    /// Up / Down: the previous / next object row.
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
        self.selected
            .as_ref()
            .is_some_and(|s| s.table_kind().is_some())
            && self.selected_ix().is_some()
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
        let Some(kind) = sel.table_kind() else {
            return false;
        };
        if !self.can_rename(&sel.conn, kind) {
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
        let Some(kind) = e.sel.table_kind() else {
            return;
        };
        let req = RenameReq {
            conn_id: e.sel.conn.clone(),
            schema: e.sel.schema.clone(),
            kind,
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
            kind: db_kind(req.kind),
            parent: None,
        });
        self.reveal = true;
        self.show_renamed(req);
        self.reload(Some(&req.conn_id), Some(&req.schema), cx);
        self.focus.focus(window, cx);
    }

    /// The rows on screen take the new name at once, while the schema is read again.
    fn show_renamed(&mut self, req: &RenameReq) {
        let (c, s) = (req.conn_id.clone(), req.schema.clone());
        if let Some(Load::Loaded(v)) = self.objects.get_mut(&(c.clone(), s.clone()))
            && let Some(o) = v.iter_mut().find(|o| o.name == req.old)
        {
            o.name = req.new.clone();
        }
        let lk = (c.clone(), s.clone(), db_kind(req.kind));
        if let Some(Load::Loaded(v)) = self.lists.get_mut(&lk)
            && let Some(e) = v.iter_mut().find(|e| e.name == req.old)
        {
            e.name = req.new.clone();
        }
        if let Some(cols) = self
            .columns
            .remove(&(c.clone(), s.clone(), req.old.clone()))
        {
            self.columns.insert((c, s, req.new.clone()), cols);
        }
    }
}
