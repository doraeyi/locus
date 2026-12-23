//! Connections of a Space: add / remove / move, connection dialog, delete, object-tree connect.
use crate::shell::scale::*;
use crate::shell::*;

const LOG: locus_log::Logger = locus_log::scoped!("conn");

impl Locus {
    // ---- connections ------------------------------------------------------

    pub(crate) fn move_conn_to_space(&mut self, conn: &str, to: usize, cx: &mut Context<Self>) {
        let from = self.active_space;
        if from == to {
            return;
        }
        self.spaces[from].connections.retain(|c| c != conn);
        if !self.spaces[to].connections.iter().any(|c| c == conn) {
            self.spaces[to].connections.push(conn.to_string());
        }
        self.sync_space_conns(from, cx);
        self.sync_space_conns(to, cx);
        self.schedule_save(cx);
        cx.notify();
    }

    pub(crate) fn add_conn_to_space(&mut self, conn: &str, cx: &mut Context<Self>) {
        let si = self.active_space;
        if !self.spaces[si].connections.iter().any(|c| c == conn) {
            self.spaces[si].connections.push(conn.to_string());
        }
        self.sync_space_conns(si, cx);
        self.schedule_save(cx);
        cx.notify();
    }

    pub(crate) fn remove_conn_from_space(&mut self, conn: &str, cx: &mut Context<Self>) {
        let si = self.active_space;
        let open: Vec<_> = self.spaces[si]
            .tabs
            .iter()
            .filter(|t| t.read(cx).tx.needs_prompt() && t.read(cx).conn_id.as_deref() == Some(conn))
            .cloned()
            .collect();
        if !open.is_empty() {
            let c = conn.to_string();
            let then: crate::prod::Cont =
                std::rc::Rc::new(move |wb, _, cx| wb.remove_conn_from_space(&c, cx));
            self.confirm_end_tx_later(open, then, cx);
            return;
        }
        self.spaces[si].connections.retain(|c| c != conn);
        self.sync_space_conns(si, cx);
        self.schedule_save(cx);
        cx.notify();
    }

    /// Whether the connection runs SQL (Redis does not: it has its own tabs).
    pub(crate) fn is_sql_conn(&self, id: &str) -> bool {
        self.conns
            .iter()
            .find(|c| c.id == id)
            .is_none_or(|c| locus_core::connection::engine::spec(c.kind).is_sql)
    }

    /// Clicking a connection in the sidebar, or picking one in the header. A query tab in front
    /// switches to it. A tab that belongs to its connection (Redis, structure, diagram, ...)
    /// stays as it is: a query tab of the picked connection comes to the front instead, a new
    /// one when none is open. Redis always opens its key browser.
    pub(crate) fn use_connection(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = self.active_tab(cx);
        let (own, same) = {
            let t = tab.read(cx);
            (
                t.owns_connection(),
                t.conn_id.as_deref() == Some(id.as_str()),
            )
        };
        if own && same {
            return;
        }
        if !self.is_sql_conn(&id) {
            return self.new_tab_on(Some(id), window, cx);
        }
        if !own {
            return self.set_tab_connection(tab, Some(id), window, cx);
        }
        let open = self.space().tabs.iter().rev().find_map(|t| {
            let t = t.read(cx);
            (!t.owns_connection() && t.conn_id.as_deref() == Some(id.as_str()))
                .then(|| t.id.clone())
        });
        match open {
            Some(tab_id) => self.show_tab(&tab_id, window, cx),
            None => self.new_tab_on(Some(id), window, cx),
        }
    }

    pub(crate) fn open_form(
        &mut self,
        editing: Option<SavedConnection>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let has_pw = editing
            .as_ref()
            .is_some_and(|c| self.store.has_password(&c.id));
        let rt = self.pool.rt().clone();
        let is_new = editing.is_none();
        let form = cx.new(|cx| ConnForm::new(editing, has_pw, rt, window, cx));
        if is_new {
            let here = this_space_conns(self);
            let others: Vec<SavedConnection> = self
                .conns
                .iter()
                .filter(|c| !here.contains(&c.id))
                .cloned()
                .collect();
            form.update(cx, |f, _| f.existing = others);
        }
        let sub = cx.subscribe_in(
            &form,
            window,
            |this, form, ev: &ConnFormEvent, window, cx| match ev {
                ConnFormEvent::Saved(c, pw) => {
                    if let Err(e) = this.store.set_password(c, pw.as_deref()) {
                        locus_log::warn!(LOG => "credential save failed conn={} err={}", c.id, e);
                        let msg = t!("error.credential", msg = e.to_string()).into_owned();
                        form.update(cx, |f, cx| f.set_error(msg, cx));
                        return;
                    }
                    let mut list = this.conns.clone();
                    let new = !list.iter().any(|x| x.id == c.id);
                    match list.iter_mut().find(|x| x.id == c.id) {
                        Some(x) => *x = c.clone(),
                        None => list.push(c.clone()),
                    }
                    if let Err(e) = this.store.save_list(&list) {
                        locus_log::warn!(LOG => "connections save failed err={}", e);
                        let msg = t!("error.save", msg = e.to_string()).into_owned();
                        form.update(cx, |f, cx| f.set_error(msg, cx));
                        return;
                    }
                    this.conns = list;
                    locus_log::info!(
                        LOG => "saved connection conn={} name={:?} engine={:?} new={}",
                        c.id,
                        c.name,
                        c.kind,
                        new
                    );
                    this.sync_mcp_conns(cx);
                    // Settings changed: the next Run opens a new connection.
                    this.pool.retire_with_reason(&c.id, "settings changed");
                    this.prod_conn_closed(&c.id, cx);
                    for t in this
                        .spaces
                        .iter()
                        .flat_map(|s| s.tabs.iter())
                        .cloned()
                        .collect::<Vec<_>>()
                    {
                        if t.read(cx).conn_id.as_deref() == Some(&c.id) {
                            t.update(cx, |t, cx| t.abandon(cx));
                        }
                    }
                    if new {
                        this.add_conn_to_space(&c.id, cx);
                        let tab = this.active_tab(cx);
                        if tab.read(cx).conn_id.is_none() {
                            this.set_tab_connection(tab, Some(c.id.clone()), window, cx);
                        }
                    }
                    for i in 0..this.spaces.len() {
                        this.sync_space_conns(i, cx);
                    }
                    this.form = None;
                    window.close_dialog(cx);
                    cx.notify();
                }
                ConnFormEvent::UseExisting(id) => {
                    this.add_conn_to_space(id, cx);
                    let tab = this.active_tab(cx);
                    if tab.read(cx).conn_id.is_none() {
                        this.set_tab_connection(tab, Some(id.clone()), window, cx);
                    }
                    this.form = None;
                    window.close_dialog(cx);
                    cx.notify();
                }
                ConnFormEvent::Cancelled => {
                    this.form = None;
                    window.close_dialog(cx);
                }
                ConnFormEvent::Test(c, pw) => {
                    // Password left empty while one is stored: test with the stored one.
                    let pw = match pw {
                        Some(p) => Ok(p.clone()),
                        None => this
                            .store
                            .password(&c.id)
                            .map(|p| p.unwrap_or_default())
                            .map_err(|e| e.to_string()),
                    };
                    form.update(cx, |f, cx| f.run_test(c.clone(), pw, cx));
                }
            },
        );
        self._subs.push(sub);
        self.form = Some(form.clone());
        let first = std::cell::Cell::new(true);
        window.open_pop_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                let h = form.read(cx).first_focus(cx);
                h.focus(window, cx);
            }
            let t = crate::shell::theme::tokens(cx);
            dialog
                .close_button(false)
                .p_0()
                .w(px(740.))
                .rounded(px(R_LG))
                .border_color(t.ln2)
                .overflow_hidden()
                .child(form.clone())
                // Enter saves (the form decides whether it can); the dialog stays open either way.
                .on_ok({
                    let form = form.clone();
                    move |_, _, cx| {
                        form.update(cx, |f, cx| f.save(cx));
                        false
                    }
                })
        });
    }

    /// Opens a connection for the object tree (no query runs).
    pub(crate) fn connect_for_tree(&mut self, id: String, cx: &mut Context<Self>) {
        let Some(conn) = self.conns.iter().find(|c| c.id == id).cloned() else {
            return;
        };
        if !locus_core::connection::engine::spec(conn.kind).is_sql {
            let msg = t!("redis.use_browser").into_owned();
            self.objects
                .update(cx, |o, cx| o.connect_failed(&id, msg, cx));
            return;
        }
        let password = match self.store.password(&id) {
            Ok(p) => p.unwrap_or_default(),
            Err(e) => {
                locus_log::warn!(LOG => "credential read failed conn={} err={}", id, e);
                let msg = t!("error.credential", msg = e.to_string()).into_owned();
                self.objects
                    .update(cx, |o, cx| o.connect_failed(&id, msg, cx));
                return;
            }
        };
        let slot = self.pool.slot(&id);
        let ro = self.pool.ro_flag(&id);
        let rt = self.pool.rt().clone();
        cx.spawn(async move |this, cx| {
            let res = open_slot(&slot, &rt, &conn, password, ro).await;
            let _ = this.update(cx, |this, cx| {
                match res {
                    Ok(_) => this.sync_objects(cx),
                    Err(e) => {
                        let msg = format!(
                            "{}: {}",
                            locus_core::query::status::error_title(e.kind),
                            e.message
                        );
                        this.objects
                            .update(cx, |o, cx| o.connect_failed(&id, msg, cx));
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Hands the object tree the active Space's connections and their open drivers.
    pub(crate) fn sync_objects(&self, cx: &mut App) {
        let list = self
            .space()
            .connections
            .iter()
            .filter_map(|id| self.conns.iter().find(|c| &c.id == id))
            .map(|c| (c.id.clone(), c.name.clone(), self.pool.open_driver(&c.id)))
            .collect();
        self.objects.update(cx, |o, cx| o.set_conns(list, cx));
        self.flush_pending_ddl(cx);
    }
}

// ---- delete connection -------------------------------------------------------

impl Locus {
    /// Removes a saved connection, its password, and its use in every Space and tab.
    pub(crate) fn delete_connection(&mut self, id: &str, cx: &mut Context<Self>) {
        locus_log::info!(LOG => "deleting connection conn={}", id);
        if let Err(e) = self.store.delete(id) {
            locus_log::warn!(LOG => "credential delete failed conn={} err={}", id, e);
            crate::shell::toast::show(
                t!("dataerr.cred_delete", msg = e.to_string()).to_string(),
                cx,
            );
        }
        let list: Vec<_> = self.conns.iter().filter(|c| c.id != id).cloned().collect();
        if let Err(e) = self.store.save_list(&list) {
            log_error(&t!("error.save", msg = e.to_string()));
            return;
        }
        self.conns = list;
        self.sync_mcp_conns(cx);
        self.pool.retire_with_reason(id, "deleted");
        self.prod_conn_closed(id, cx);
        for s in &mut self.spaces {
            s.connections.retain(|c| c != id);
        }
        for t in self
            .spaces
            .iter()
            .flat_map(|s| s.tabs.iter())
            .cloned()
            .collect::<Vec<_>>()
        {
            if t.read(cx).conn_id.as_deref() == Some(id) {
                t.update(cx, |t, cx| {
                    t.abandon(cx);
                    t.conn_id = None;
                });
            }
        }
        for i in 0..self.spaces.len() {
            self.sync_space_conns(i, cx);
        }
        self.schedule_save(cx);
        cx.notify();
    }

    pub(crate) fn confirm_delete_connection(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(name) = self
            .conns
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.name.clone())
        else {
            return;
        };
        let me = cx.entity().downgrade();
        window.open_pop_dialog(cx, move |dialog, _, _| {
            let me = me.clone();
            let id = id.clone();
            dialog
                .title(t!("conn.delete_title", name = name.clone()).to_string())
                .w(px(W_DLG_S))
                .child(
                    v_flex()
                        .gap_3()
                        .child(
                            div()
                                .text_size(crate::shell::scale::text_rem(
                                    crate::shell::scale::TX_SM,
                                ))
                                .whitespace_normal()
                                .child(t!("conn.delete_body").to_string()),
                        )
                        .child(
                            h_flex()
                                .gap(px(S4))
                                .items_center()
                                .child(div().flex_1())
                                .child(
                                    btn::secondary("del-conn-cancel")
                                        .label(t!("common.cancel").to_string())
                                        .on_click(|_, window, cx| window.close_dialog(cx)),
                                )
                                .child(
                                    btn::danger("del-conn-ok")
                                        .icon(trash_icon())
                                        .label(t!("conn.delete_confirm").to_string())
                                        .on_click(move |_, window, cx| {
                                            window.close_dialog(cx);
                                            let _ = me.update(cx, |this, cx| {
                                                this.delete_connection(&id, cx)
                                            });
                                        }),
                                ),
                        ),
                )
        });
    }
}

pub(crate) fn log_error(msg: &str) {
    locus_log::warn!(LOG => "{msg}");
}

/// Hues (degrees) given to connections without a chosen colour. Neighbours in the list are far
/// apart, and red is left out: it marks Production.
const AUTO_HUES: [f32; 8] = [210., 45., 150., 285., 180., 95., 320., 245.];

/// Automatic hue (degrees) of connection `id`. `conns` are all connections in list order with
/// their chosen hue. Each one without a choice takes the next free hue, so two connections look
/// alike only once every hue is in use; one added later does not recolour those before it.
fn auto_hue(id: &str, conns: &[(&str, Option<f32>)]) -> f32 {
    let near = |a: f32, b: f32| {
        let d = (a - b).abs() % 360.;
        d.min(360. - d) < 18.
    };
    let mut free: Vec<f32> = Vec::new();
    for (c, chosen) in conns {
        if chosen.is_some() {
            continue;
        }
        if free.is_empty() {
            free = AUTO_HUES.to_vec();
            free.retain(|h| !conns.iter().any(|(_, x)| x.is_some_and(|x| near(x, *h))));
            if free.is_empty() {
                free = AUTO_HUES.to_vec();
            }
        }
        let hue = free.remove(0);
        if *c == id {
            return hue;
        }
    }
    AUTO_HUES[0]
}

impl Locus {
    /// A connection's accent: its chosen colour, else an automatic one unlike the others'.
    pub(crate) fn conn_color(&self, id: &str, cx: &App) -> Hsla {
        let chosen = |c: &SavedConnection| {
            c.color
                .as_deref()
                .and_then(crate::connections::form::parse_hex)
        };
        if let Some(c) = self.conns.iter().find(|c| c.id == id).and_then(chosen) {
            return c;
        }
        let conns: Vec<_> = self
            .conns
            .iter()
            .map(|c| {
                // A grey has no hue to keep clear of.
                let hue = chosen(c).filter(|x| x.s > 0.1).map(|x| x.h * 360.);
                (c.id.as_str(), hue.or(chosen(c).map(|_| f32::INFINITY)))
            })
            .collect();
        let hue = auto_hue(id, &conns) / 360.;
        if crate::shell::theme::tokens(cx).dark {
            hsla(hue, 0.60, 0.62, 1.0)
        } else {
            hsla(hue, 0.65, 0.42, 1.0)
        }
    }
}

/// Ids of the connections the active Space already lists.
fn this_space_conns(wb: &Locus) -> Vec<String> {
    wb.spaces[wb.active_space].connections.clone()
}

/// The open driver of `slot`; connects first when there is none.
pub(crate) async fn open_slot(
    slot: &locus_core::connection::pool::Slot,
    rt: &tokio::runtime::Handle,
    conn: &SavedConnection,
    password: String,
    ro: Arc<std::sync::atomic::AtomicBool>,
) -> Result<Arc<locus_core::connection::driver::DriverHandle>, locus_core::connection::db::DbError>
{
    let mut open = slot.lock().await;
    if let Some(d) = open.as_ref() {
        return Ok(d.clone());
    }
    let d = locus_core::connection::driver::DriverHandle::connect(rt, conn, password, ro).await?;
    let d = Arc::new(d);
    *open = Some(d.clone());
    Ok(d)
}

#[cfg(test)]
mod color_tests {
    use super::{AUTO_HUES, auto_hue};

    #[test]
    fn connections_get_different_hues_until_they_run_out() {
        let ids: Vec<String> = (0..AUTO_HUES.len()).map(|i| i.to_string()).collect();
        let conns: Vec<_> = ids.iter().map(|i| (i.as_str(), None)).collect();
        let hues: Vec<f32> = ids.iter().map(|i| auto_hue(i, &conns)).collect();
        assert_eq!(hues, AUTO_HUES);
        // One more connection starts over and leaves the others as they were.
        let mut more = conns.clone();
        more.push(("x", None));
        assert_eq!(auto_hue("x", &more), AUTO_HUES[0]);
        assert_eq!(auto_hue("3", &more), hues[3]);
    }

    #[test]
    fn a_chosen_colour_is_not_given_to_another_connection() {
        let conns = [("a", None), ("b", Some(AUTO_HUES[0] + 5.))];
        assert_eq!(auto_hue("a", &conns), AUTO_HUES[1]);
        // A grey choice (no hue) takes none away.
        let conns = [("a", None), ("b", Some(f32::INFINITY))];
        assert_eq!(auto_hue("a", &conns), AUTO_HUES[0]);
    }
}
