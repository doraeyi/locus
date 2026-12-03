//! "Import connections from DBeaver" (palette): reads DBeaver's `data-sources.json`
//! through `locus_core::connection::dbeaver`, stores the passwords in Credential
//! Manager and adds the new connections to the active Space.
use crate::shell::*;
use locus_core::connection::dbeaver::{self, Found};
use std::path::PathBuf;

const LOG: locus_log::Logger = locus_log::scoped!("conn");

impl Locus {
    /// Reads DBeaver's default workspace folder, or asks for the folder when it
    /// is not there (another workspace, or a portable DBeaver).
    pub(crate) fn import_dbeaver(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(dir) = dbeaver::default_dir() {
            self.import_dbeaver_from(dir, cx);
            return;
        }
        crate::shell::toast::show(t!("conn.dbeaver_pick").to_string(), cx);
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(mut paths))) = rx.await else {
                return;
            };
            let Some(dir) = paths.pop() else { return };
            let _ = this.update(cx, |this, cx| this.import_dbeaver_from(dir, cx));
        })
        .detach();
    }

    fn import_dbeaver_from(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let found = cx
                .background_executor()
                .spawn(async move { dbeaver::read_dir(&dir) })
                .await;
            let _ = this.update(cx, |this, cx| this.finish_dbeaver_import(found, cx));
        })
        .detach();
    }

    fn finish_dbeaver_import(&mut self, found: std::io::Result<Found>, cx: &mut Context<Self>) {
        let found = match found {
            Ok(f) => f,
            Err(e) => {
                locus_log::warn!(LOG => "dbeaver import failed err={}", e);
                crate::shell::toast::show(
                    t!("conn.dbeaver_failed", msg = e.to_string()).to_string(),
                    cx,
                );
                return;
            }
        };
        if found.imported.is_empty() && found.unsupported.is_empty() {
            crate::shell::toast::show(t!("conn.dbeaver_none").to_string(), cx);
            return;
        }
        let mut list = self.conns.clone();
        let mut added: Vec<String> = Vec::new();
        let mut same = 0usize;
        for imp in found.imported {
            if dbeaver::already_saved(&list, &imp.conn) {
                same += 1;
                continue;
            }
            // A password that cannot be stored is left out: the connection is
            // still added, and the user types the password in its dialog.
            if let Err(e) = self.store.set_password(&imp.conn, imp.password.as_deref()) {
                locus_log::warn!(LOG => "dbeaver import: credential save failed conn={} err={}", imp.conn.id, e);
            }
            added.push(imp.conn.id.clone());
            list.push(imp.conn);
        }
        if !added.is_empty() {
            if let Err(e) = self.store.save_list(&list) {
                locus_log::warn!(LOG => "connections save failed err={}", e);
                crate::shell::toast::show(t!("error.save", msg = e.to_string()).to_string(), cx);
                return;
            }
            self.conns = list;
            self.sync_mcp_conns(cx);
            let si = self.active_space;
            for id in &added {
                if !self.spaces[si].connections.contains(id) {
                    self.spaces[si].connections.push(id.clone());
                }
            }
            for i in 0..self.spaces.len() {
                self.sync_space_conns(i, cx);
            }
            self.schedule_save(cx);
        }
        locus_log::info!(
            LOG => "dbeaver import added={} same={} unsupported={} credentials_unreadable={}",
            added.len(),
            same,
            found.unsupported.len(),
            found.credentials_unreadable
        );
        let mut msg = vec![t!("conn.dbeaver_done", count = added.len().to_string()).into_owned()];
        if same > 0 {
            msg.push(t!("conn.dbeaver_same", count = same.to_string()).into_owned());
        }
        if !found.unsupported.is_empty() {
            msg.push(
                t!(
                    "conn.dbeaver_unsupported",
                    names = found.unsupported.join(", ")
                )
                .into_owned(),
            );
        }
        if found.credentials_unreadable && !added.is_empty() {
            msg.push(t!("conn.dbeaver_no_creds").into_owned());
        }
        crate::shell::toast::show(msg.join(" "), cx);
        cx.notify();
    }
}
