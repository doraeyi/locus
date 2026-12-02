use super::*;

impl QueryTab {
    // ---- loading ------------------------------------------------------------------

    /// Shows the diagram of the schema in the saved scope. The schema's
    /// tables, columns and keys come from the session cache or, once, from
    /// the server (a few statements for the whole schema); then the model is
    /// built off the UI thread. The task is dropped by a reload and when the
    /// tab closes, which also cancels the statements still running; a read
    /// that takes longer than [`LOAD_TIMEOUT`] ends with a message.
    pub fn load_diagram(
        &mut self,
        driver: Arc<locus_core::connection::driver::DriverHandle>,
        persist: bool,
        cx: &mut Context<Self>,
    ) {
        let Some((conn, schema)) = self.diagram.clone() else {
            return;
        };
        let state = self.dgm.state.clone();
        let tab_id = self.id.clone();
        self.dgm.driver = Some(driver.clone());
        self.dgm.persist = persist;
        self.dgm.error = None;
        self.dgm.loading = true;
        self.dgm.progress = None;
        cx.notify();
        self.dgm.timeout = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(LOAD_TIMEOUT).await;
            let _ = this.update(cx, |t, cx| {
                if t.dgm.loading {
                    locus_log::warn!(
                        LOG => "diagram load timed out limit_secs={}",
                        LOAD_TIMEOUT.as_secs()
                    );
                    // Dropping the task cancels what it still waits for.
                    t.dgm.task = None;
                    t.dgm.loading = false;
                    t.dgm.progress = None;
                    t.dgm.error = Some(
                        t!("diagram.timeout", secs = LOAD_TIMEOUT.as_secs().to_string())
                            .into_owned(),
                    );
                    cx.notify();
                }
            });
        }));
        let task = cx.spawn(async move |this, cx| {
            let t0 = std::time::Instant::now();
            let res: Result<(er_diagram::DiagramModel, bool), locus_core::connection::db::DbError> =
                async {
                    let meta = match meta::cached(&conn, &schema) {
                        Some(m) => m,
                        None => {
                            let generation = meta::generation();
                            let _ = this.update(cx, |t, cx| {
                                t.dgm.progress = Some(t!("diagram.step_read").into_owned());
                                cx.notify();
                            });
                            let (cols, fks) = meta::read(driver.clone(), schema.clone()).await?;
                            let n = cols.tables.len();
                            let _ = this.update(cx, |t, cx| {
                                t.dgm.progress =
                                    Some(t!("diagram.step_build", n = n.to_string()).into_owned());
                                cx.notify();
                            });
                            let s = schema.clone();
                            let m = cx
                                .background_executor()
                                .spawn(async move {
                                    Arc::new(meta::build(&s, &cols.tables, &fks, cols.truncated))
                                })
                                .await;
                            meta::store(&conn, &schema, m.clone(), generation);
                            m
                        }
                    };
                    let truncated = meta.truncated;
                    let model = cx
                        .background_executor()
                        .spawn(async move { meta.model.clone() })
                        .await;
                    Ok((model, truncated))
                }
                .await;
            let loaded = t0.elapsed();
            let (whole, own) = if persist {
                let own = (state.scope != Scope::All)
                    .then(|| read_layout(tab_layout_path(&tab_id)))
                    .flatten();
                (read_layout(layout_path(&conn, &schema)), own)
            } else {
                (None, None)
            };
            let _ = this.update(cx, |t, cx| {
                t.dgm.loading = false;
                t.dgm.progress = None;
                t.dgm.timeout = None;
                match res {
                    Err(e) => t.dgm.error = Some(format!("{}: {}", error_title(e.kind), e.message)),
                    Ok((model, truncated)) => {
                        let view = cx.new(|cx| {
                            let mut v = ErDiagram::new(model, diagram_labels(), whole, cx);
                            v.set_centre_label(t!("erv3.centre_tag").to_string(), cx);
                            v.set_floating_toolbar(false);
                            v.set_scope(state.scope.clone(), cx);
                            if let Some(own) = &own {
                                v.set_layout(own, cx);
                            }
                            for h in &state.hidden {
                                v.hide_table(h, cx);
                            }
                            v.set_density(state.density, cx);
                            v.set_collapsed_cards(&state.collapsed, cx);
                            v.set_edge_style(state.edge_style, cx);
                            v.set_show_inferred(!state.hide_inferred, cx);
                            v.set_color_groups(state.color_groups, cx);
                            v.set_minimap(read_prefs().minimap, cx);
                            v
                        });
                        t.load_diagram_details(view.clone(), cx);
                        t.dgm.sub = Some(cx.subscribe(
                            &view,
                            move |t: &mut QueryTab, view, ev: &ErDiagramEvent, cx| {
                                t.on_diagram_event(view, ev, persist, cx)
                            },
                        ));
                        t.dgm.view = Some(view);
                        locus_log::debug!(
                            LOG => "diagram loaded schema={} model_ms={} view_ms={}",
                            schema,
                            loaded.as_millis(),
                            (t0.elapsed() - loaded).as_millis()
                        );
                        if truncated {
                            crate::shell::toast::show(t!("diagram.truncated").to_string(), cx);
                        }
                        cx.emit(TabEvent::DiagramChanged);
                    }
                }
                cx.notify();
            });
        });
        self.dgm.task = Some(task);
    }

    /// Header "Reload": forgets what was read of this schema and reads it
    /// again, keeping the scope and the hidden tables.
    pub fn reload_diagram(&mut self, cx: &mut Context<Self>) {
        let (Some(driver), Some((conn, schema))) = (self.dgm.driver.clone(), self.diagram.clone())
        else {
            return;
        };
        self.dgm.state = self.diagram_state_now(cx);
        meta::invalidate(&conn, Some(&schema));
        self.dgm.view = None;
        self.dgm.sub = None;
        self.dgm.details = None;
        self.dgm.menu = None;
        let persist = self.dgm.persist;
        self.load_diagram(driver, persist, cx);
    }

    /// Indexes, defaults and comments of the tables on the canvas (one
    /// structure call each, in the background, a batch at a time): 1:1 marks,
    /// "keys only" cards. Only the visible tables, and only when there are
    /// few: a schema of thousands of tables would queue thousands of calls.
    /// Tables whose structure fails just keep their plain columns.
    pub(super) fn load_diagram_details(&mut self, view: Entity<ErDiagram>, cx: &mut Context<Self>) {
        use locus_core::connection::db::Driver as _;
        let (Some(driver), Some((_, schema))) = (self.dgm.driver.clone(), self.diagram.clone())
        else {
            return;
        };
        if driver.catalog().is_none() {
            return;
        }
        let keys = details_wanted(view.read(cx).visible_tables());
        let view = view.downgrade();
        self.dgm.details = Some(cx.spawn(async move |_, cx| {
            for chunk in keys.chunks(16) {
                let mut out = std::collections::HashMap::new();
                if let Some(cat) = driver.catalog() {
                    for k in chunk {
                        if let Ok(st) = cat.structure(&schema, bare(k), 500).await {
                            out.insert(k.clone(), table_detail(&st));
                        }
                    }
                }
                if view
                    .update(cx, |v, cx| v.set_table_details(out, cx))
                    .is_err()
                {
                    return;
                }
            }
        }));
    }

    fn on_diagram_event(
        &mut self,
        view: Entity<ErDiagram>,
        ev: &ErDiagramEvent,
        persist: bool,
        cx: &mut Context<Self>,
    ) {
        match ev {
            ErDiagramEvent::OpenTable(key) => {
                if let Some((conn, _)) = self.diagram.clone() {
                    let (s, n) = key.split_once('.').unwrap_or(("", key.as_str()));
                    cx.emit(TabEvent::OpenTable {
                        conn_id: conn,
                        sql: format!("SELECT * FROM {}.{}", self.quote(s), self.quote(n)),
                    });
                }
            }
            ErDiagramEvent::InsertSql(sql) => {
                if let Some((conn_id, _)) = self.diagram.clone() {
                    cx.emit(TabEvent::DiagramSql {
                        conn_id,
                        sql: sql.clone(),
                    });
                }
            }
            ErDiagramEvent::InsertSelect(key) => {
                if let Some((conn_id, _)) = self.diagram.clone() {
                    let (s, n) = key.split_once('.').unwrap_or(("", key.as_str()));
                    let sql = format!("SELECT * FROM {}.{}", self.quote(s), self.quote(n));
                    cx.emit(TabEvent::DiagramSql { conn_id, sql });
                }
            }
            ErDiagramEvent::OpenStructure(key) => {
                if let Some((conn_id, _)) = self.diagram.clone() {
                    let (schema, table) = key.split_once('.').unwrap_or(("", key.as_str()));
                    cx.emit(TabEvent::ShowStructure {
                        conn_id,
                        schema: schema.to_string(),
                        table: table.to_string(),
                    });
                }
            }
            ErDiagramEvent::RelationClicked(rel) => {
                let sql = er_diagram::join_clause_with(rel, |s| self.quote(s));
                cx.emit(TabEvent::DiagramJoin { sql });
            }
            ErDiagramEvent::TableContextMenu { table, position } => {
                self.dgm.menu_req = Some((table.clone(), *position));
                cx.notify();
            }
            ErDiagramEvent::ZoomChanged(_) => cx.emit(TabEvent::DiagramChanged),
            ErDiagramEvent::ViewOptionsChanged => {
                let minimap = view.read(cx).minimap();
                if read_prefs().minimap != minimap {
                    write_prefs(&DiagramPrefs { minimap });
                }
                self.changed(cx);
            }
            ErDiagramEvent::LayoutChanged if persist => {
                let Some((conn, schema)) = self.diagram.clone() else {
                    return;
                };
                let all = matches!(view.read(cx).scope(), Scope::All);
                let (layout, path) = if all {
                    (view.read(cx).layout(), layout_path(&conn, &schema))
                } else {
                    (view.read(cx).scope_layout(), tab_layout_path(&self.id))
                };
                // Saved off the UI thread, at most every half second.
                self.dgm.save = Some(cx.spawn(async move |_, cx| {
                    cx.background_executor()
                        .timer(Duration::from_millis(500))
                        .await;
                    let _ = cx
                        .background_executor()
                        .spawn(async move {
                            if let (Some(p), Ok(b)) = (path, serde_json::to_vec_pretty(&layout)) {
                                if let Some(dir) = p.parent() {
                                    let _ = std::fs::create_dir_all(dir);
                                }
                                if let Err(e) = locus_settings::write_atomic(&p, &b) {
                                    locus_log::warn!(LOG => "diagram layout save failed err={e}");
                                }
                            }
                        })
                        .await;
                }));
                cx.emit(TabEvent::Changed);
            }
            _ => {}
        }
    }
}
