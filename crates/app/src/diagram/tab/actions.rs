use super::*;

impl QueryTab {
    // ---- header operations ----------------------------------------------------

    pub fn diagram_set_depth(&mut self, depth: Depth, cx: &mut Context<Self>) {
        let (Some(v), Scope::Centre { table, .. }) =
            (self.dgm.view.clone(), self.diagram_scope(cx))
        else {
            return;
        };
        v.update(cx, |v, cx| v.set_scope(Scope::Centre { table, depth }, cx));
        self.load_diagram_details(v, cx);
        self.changed(cx);
    }

    pub fn diagram_show_whole(&mut self, cx: &mut Context<Self>) {
        let Some(v) = self.dgm.view.clone() else {
            return;
        };
        v.update(cx, |v, cx| v.set_scope(Scope::All, cx));
        self.load_diagram_details(v, cx);
        self.changed(cx);
    }

    pub fn diagram_zoom(&mut self, dir: i8, cx: &mut Context<Self>) {
        let Some(v) = self.dgm.view.clone() else {
            return;
        };
        v.update(cx, |v, cx| {
            if dir > 0 {
                v.zoom_in(cx)
            } else {
                v.zoom_out(cx)
            }
        });
    }

    pub fn diagram_auto_arrange(&mut self, cx: &mut Context<Self>) {
        let Some(v) = self.dgm.view.clone() else {
            return;
        };
        v.update(cx, |v, cx| v.auto_arrange(cx));
    }

    pub fn diagram_density(&self, cx: &App) -> Option<Density> {
        self.dgm.view.as_ref().map(|v| v.read(cx).density())
    }

    pub fn diagram_set_density(&mut self, d: Density, cx: &mut Context<Self>) {
        let Some(v) = self.dgm.view.clone() else {
            return;
        };
        v.update(cx, |v, cx| v.set_density(d, cx));
    }

    pub fn diagram_edge_style(&self, cx: &App) -> Option<EdgeStyle> {
        self.dgm.view.as_ref().map(|v| v.read(cx).edge_style())
    }

    pub fn diagram_set_edge_style(&mut self, s: EdgeStyle, cx: &mut Context<Self>) {
        let Some(v) = self.dgm.view.clone() else {
            return;
        };
        v.update(cx, |v, cx| v.set_edge_style(s, cx));
    }

    pub fn diagram_minimap(&self, cx: &App) -> bool {
        self.dgm.view.as_ref().is_some_and(|v| v.read(cx).minimap())
    }

    pub fn diagram_toggle_minimap(&mut self, cx: &mut Context<Self>) {
        let Some(v) = self.dgm.view.clone() else {
            return;
        };
        v.update(cx, |v, cx| {
            let on = !v.minimap();
            v.set_minimap(on, cx)
        });
    }

    /// Ctrl+F on a diagram tab: the table search.
    pub fn diagram_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(v) = self.dgm.view.clone() {
            v.update(cx, |v, cx| v.open_search(window, cx));
        }
    }

    /// Esc on a diagram tab: close the search, else clear the selection.
    pub fn diagram_escape(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match self.dgm.view.clone() {
            Some(v) => v.update(cx, |v, cx| v.escape(window, cx)),
            None => false,
        }
    }

    pub fn diagram_hide(&mut self, key: &str, cx: &mut Context<Self>) {
        let Some(v) = self.dgm.view.clone() else {
            return;
        };
        v.update(cx, |v, cx| v.hide_table(key, cx));
        self.changed(cx);
    }

    pub fn diagram_has_hidden(&self, cx: &App) -> bool {
        self.dgm
            .view
            .as_ref()
            .is_some_and(|v| !v.read(cx).hidden_tables().is_empty())
    }

    pub fn diagram_show_hidden(&mut self, cx: &mut Context<Self>) {
        let Some(v) = self.dgm.view.clone() else {
            return;
        };
        v.update(cx, |v, cx| v.show_hidden_tables(cx));
        self.changed(cx);
    }

    /// Header "JOIN path": the shortest FK path between the selected tables
    /// into a query editor; a chooser when several are as short.
    pub fn diagram_join_path(&mut self, cx: &mut Context<Self>) {
        let Some(v) = self.dgm.view.clone() else {
            return;
        };
        let quote = {
            let me = &*self;
            move |s: &str| me.quote(s)
        };
        let r = v.update(cx, |v, cx| v.join_path(quote, cx));
        let msg = match r {
            er_diagram::JoinPathResult::NeedTables => t!("erv3.join_need_two"),
            er_diagram::JoinPathResult::NoPath => t!("erv3.join_no_path"),
            _ => return,
        };
        crate::shell::toast::show(msg.to_string(), cx);
    }

    pub fn diagram_insights(&self, cx: &App) -> Option<(bool, bool, usize)> {
        let v = self.dgm.view.as_ref()?.read(cx);
        Some((v.show_inferred(), v.color_groups(), v.unindexed_fk_count()))
    }

    pub fn diagram_toggle_inferred(&mut self, cx: &mut Context<Self>) {
        if let Some(v) = self.dgm.view.clone() {
            v.update(cx, |v, cx| {
                let on = !v.show_inferred();
                v.set_show_inferred(on, cx)
            });
        }
    }

    pub fn diagram_toggle_groups(&mut self, cx: &mut Context<Self>) {
        if let Some(v) = self.dgm.view.clone() {
            v.update(cx, |v, cx| {
                let on = !v.color_groups();
                v.set_color_groups(on, cx)
            });
        }
    }

    /// Save the diagram (the selected tables when some are) as PNG or SVG,
    /// in the current theme. Rendering runs off the UI thread.
    pub fn export_diagram_image(&mut self, png: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(v) = self.dgm.view.clone() else {
            return;
        };
        let svg = v.update(cx, |v, cx| v.export_svg(true, cx));
        let dir = locus_paths::documents_dir();
        let schema = self
            .diagram
            .as_ref()
            .map(|d| d.1.clone())
            .unwrap_or_default();
        let name = format!("{}.{}", clean(&schema), if png { "png" } else { "svg" });
        let rx = cx.prompt_for_new_path(&dir, Some(&name));
        cx.spawn_in(window, async move |_, cx| {
            let Ok(Ok(Some(path))) = rx.await else {
                return;
            };
            let res = cx
                .background_executor()
                .spawn(async move {
                    let bytes = if png {
                        er_diagram::svg_to_png(&svg, 2.0)?
                    } else {
                        svg.into_bytes()
                    };
                    locus_settings::write_atomic(&path, &bytes).map_err(|e| e.to_string())?;
                    Ok::<_, String>(path)
                })
                .await;
            let _ = cx.update(|_, cx| {
                let msg = match res {
                    Ok(p) => t!("erv3.image_saved", path = p.display().to_string()),
                    Err(e) => t!("erv3.image_failed", msg = e),
                };
                crate::shell::toast::show(msg.to_string(), cx);
            });
        })
        .detach();
    }

    pub fn copy_mermaid(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(v) = &self.dgm.view else { return };
        let text = v.read(cx).mermaid();
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        crate::shell::toast::show(t!("erv3.copied_mermaid").to_string(), cx);
    }

    /// CREATE TABLE text of the tables on the canvas, one catalog call each.
    pub fn copy_ddl(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(v), Some(driver), Some((_, schema))) = (
            self.dgm.view.clone(),
            self.dgm.driver.clone(),
            self.diagram.clone(),
        ) else {
            return;
        };
        let keys = v.read(cx).visible_tables();
        let n = keys.len();
        cx.spawn_in(window, async move |this, cx| {
            use locus_core::connection::db::Driver as _;
            let mut out = Vec::new();
            let mut err = None;
            if let Some(cat) = driver.catalog() {
                for k in &keys {
                    match cat.ddl(&schema, DbObjectKind::Table, bare(k)).await {
                        Ok(s) => out.push(s.trim_end().trim_end_matches(';').to_string() + ";"),
                        Err(e) => {
                            err = Some(e.message);
                            break;
                        }
                    }
                }
            }
            let _ = this.update_in(cx, |_, _window, cx| match err {
                Some(msg) => {
                    crate::shell::toast::show(t!("objects.ddl_error", msg = msg).to_string(), cx)
                }
                None => {
                    cx.write_to_clipboard(ClipboardItem::new_string(out.join("\n\n")));
                    crate::shell::toast::show(
                        t!("erv3.copied_ddl", n = n.to_string()).to_string(),
                        cx,
                    );
                }
            });
        })
        .detach();
    }
}
impl QueryTab {
    /// Header "Fit": fit the whole diagram into the view (may go below the open-time floor).
    pub fn diagram_fit(&mut self, cx: &mut Context<Self>) {
        let Some(v) = self.dgm.view.clone() else {
            return;
        };
        v.update(cx, |v, cx| v.fit_to_view(cx));
    }
}
