//! F4: opens the object whose name the editor's cursor is on.
use super::*;
use locus_core::query::types::locate::{self, Located};

impl Locus {
    pub(crate) fn open_object_at_cursor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.active_tab(cx);
        let (id, name) = {
            let t = tab.read(cx);
            let s = t.editor.read(cx).state.read(cx);
            (t.conn_id.clone(), locate::name_at(&s.value(), s.cursor()))
        };
        let toast = |msg: std::borrow::Cow<'_, str>, cx: &mut App| {
            crate::shell::toast::show(msg.into_owned(), cx)
        };
        let Some(conn) = id.and_then(|id| self.conns.iter().find(|c| c.id == id).cloned()) else {
            return toast(t!("error.no_connection"), cx);
        };
        if conn.kind != DbKind::Oracle {
            return toast(t!("locate.oracle_only"), cx);
        }
        let Some(name) = name else {
            return toast(t!("locate.no_name"), cx);
        };
        let password = match self.store.password(&conn.id) {
            Ok(p) => p.unwrap_or_default(),
            Err(e) => return toast(t!("error.credential", msg = e.to_string()), cx),
        };
        let slot = self.pool.slot(&conn.id);
        let ro = self.pool.ro_flag(&conn.id);
        let rt = self.pool.rt().clone();
        let shown = name.parts.join(".");
        cx.spawn_in(window, async move |this, cx| {
            let found = async {
                let driver =
                    crate::connections::ops::open_slot(&slot, &rt, &conn, password, ro).await?;
                let run: locus_core::query::types::Fetch = Arc::new(move |s| {
                    let driver = driver.clone();
                    Box::pin(async move { fetch(&*driver, s).await })
                });
                locate::oracle(run, name).await
            }
            .await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.sync_objects(cx);
                match found {
                    Ok(Some(o)) => this.open_located(conn.id.clone(), o, window, cx),
                    Ok(None) => toast(t!("locate.not_found", name = shown), cx),
                    Err(e) => toast(t!("locate.error", name = shown, msg = e.message), cx),
                }
            });
        })
        .detach();
    }

    /// A table opens its structure, everything else its source or DDL.
    fn open_located(
        &mut self,
        conn_id: String,
        o: Located,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if o.kind == DbObjectKind::Table {
            self.open_structure(conn_id, o.schema, o.name, window, cx)
        } else {
            self.open_source(conn_id, o.schema, o.kind, o.name, window, cx)
        }
    }
}
