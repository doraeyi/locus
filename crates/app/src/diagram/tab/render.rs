use super::*;

impl QueryTab {
    // ---- drawing --------------------------------------------------------------------

    /// The canvas, with the table menu while it is open.
    pub(crate) fn render_diagram(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some((key, pos)) = self.dgm.menu_req.take() {
            self.open_table_menu(key, pos, window, cx);
        }
        if let Some(v) = &self.dgm.view {
            return div()
                .size_full()
                .relative()
                .child(v.clone())
                .children(self.dgm.menu.as_ref().map(|(m, pos, _)| {
                    deferred(anchored().position(*pos).snap_to_window().child(m.clone()))
                        .with_priority(1)
                }))
                .into_any_element();
        }
        let text = match (&self.dgm.error, self.dgm.loading) {
            (Some(e), _) => e.clone(),
            (None, true) => match &self.dgm.progress {
                Some(p) => format!("{}\n{p}", t!("diagram.loading")),
                None => t!("diagram.loading").into_owned(),
            },
            (None, false) => t!("diagram.connecting").into_owned(),
        };
        empty(text, cx)
    }

    /// Right click on a card: centre, open a query, show in the Schema panel, hide.
    fn open_table_menu(
        &mut self,
        key: String,
        pos: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let weak = cx.entity().downgrade();
        let item =
            |label: String, key: String, f: fn(&mut QueryTab, &str, &mut Context<QueryTab>)| {
                let weak = weak.clone();
                PopupMenuItem::new(label).on_click(move |_, _, cx| {
                    let _ = weak.update(cx, |t, cx| f(t, &key, cx));
                })
            };
        let menu = PopupMenu::build(window, cx, {
            let key = key.clone();
            move |m, _, _| {
                m.item(item(
                    t!("erv3.m_centre").into_owned(),
                    key.clone(),
                    |t, k, cx| {
                        if let Some((conn_id, schema)) = t.diagram.clone() {
                            cx.emit(TabEvent::DiagramCentre {
                                conn_id,
                                schema,
                                table: k.to_string(),
                            });
                        }
                    },
                ))
                .item(item(
                    t!("erv3.m_query").into_owned(),
                    key.clone(),
                    |t, k, cx| {
                        if let Some((conn, _)) = t.diagram.clone() {
                            let (s, n) = k.split_once('.').unwrap_or(("", k));
                            cx.emit(TabEvent::OpenTable {
                                conn_id: conn,
                                sql: format!("SELECT * FROM {}.{}", t.quote(s), t.quote(n)),
                            });
                        }
                    },
                ))
                .item(item(
                    t!("erv3.m_schema").into_owned(),
                    key.clone(),
                    |_, k, cx| {
                        cx.emit(TabEvent::DiagramShowInSchema {
                            table: bare(k).to_string(),
                        })
                    },
                ))
                .separator()
                .item(item(
                    t!("erv3.m_hide").into_owned(),
                    key.clone(),
                    |t, k, cx| t.diagram_hide(k, cx),
                ))
            }
        });
        let sub = cx.subscribe(&menu, |this: &mut QueryTab, _, _: &DismissEvent, cx| {
            this.dgm.menu = None;
            cx.notify();
        });
        menu.read(cx).focus_handle(cx).focus(window, cx);
        self.dgm.menu = Some((menu, pos, sub));
        cx.notify();
    }
}
