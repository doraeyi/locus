//! The two parts of a Source tab (Spec / Body): unsaved edits per part, what
//! `spaces.json` keeps of them, and loading a restored tab once its connection
//! is open.
use super::*;
use locus_core::workspace::spaces::{HiddenPart, SourceData, SourcePart};

/// Equal apart from the line-end style.
fn same_text(a: &str, b: &str) -> bool {
    a == b || a.replace("\r\n", "\n") == b.replace("\r\n", "\n")
}

fn other(p: Part) -> Part {
    match p {
        Part::Spec => Part::Body,
        Part::Body => Part::Spec,
    }
}

impl Source {
    pub(super) fn new(r: SourceRef, part: Part, owner: WeakEntity<Locus>) -> Self {
        Source {
            r,
            part,
            hidden: HashMap::new(),
            opened: HashMap::new(),
            saved: HashMap::new(),
            status: HashMap::new(),
            errors: Vec::new(),
            busy: false,
            note: None,
            loaded: false,
            owner,
        }
    }

    /// Takes the server's source of every part; unsaved edits are dropped. The
    /// caller puts the part shown into the editor.
    pub(super) fn set_server(&mut self, o: Opened) {
        self.hidden = o.parts.clone();
        self.hidden.remove(&self.part);
        self.saved = o.parts.clone();
        self.opened = o.parts;
        self.status = o.status;
        self.loaded = true;
    }

    /// The state of a tab from `spaces.json`, as far as the file knows it.
    pub(super) fn restored(
        r: SourceRef,
        data: &TabData,
        kept: Option<&SourceData>,
        owner: WeakEntity<Locus>,
    ) -> Self {
        let sql = &data.sql;
        let part = if routine::has_body(r.dialect, r.kind) {
            match kept.and_then(|k| k.part) {
                Some(SourcePart::Spec) => Part::Spec,
                Some(SourcePart::Body) => Part::Body,
                // Older files: the text says which part it is.
                None => routine::oracle_unit_part(r.kind, sql).unwrap_or(Part::Spec),
            }
        } else {
            Part::Spec
        };
        let two = parts_of(&r).len() > 1;
        let mut src = Source::new(r, part, owner);
        let Some(kept) = kept else {
            return src;
        };
        let base = kept
            .base
            .clone()
            .or_else(|| kept.clean.then(|| sql.clone()));
        if let Some(saved) = if kept.clean { Some(sql) } else { base.as_ref() } {
            src.saved.insert(part, saved.clone());
        }
        if let Some(b) = base {
            src.opened.insert(part, b);
        }
        if let Some(h) = kept.hidden.as_ref().filter(|_| two) {
            let p = other(part);
            src.hidden.insert(p, h.sql.clone());
            if let Some(b) = &h.base {
                src.saved.insert(p, b.clone());
                src.opened.insert(p, b.clone());
            }
        }
        src
    }

    fn is_dirty(&self, part: Part, text: &str) -> bool {
        self.saved.get(&part).is_none_or(|s| !same_text(s, text))
    }

    fn hidden_dirty(&self) -> bool {
        self.hidden.iter().any(|(p, text)| self.is_dirty(*p, text))
    }
}

impl QueryTab {
    /// What `spaces.json` keeps of a Source tab besides its text.
    pub(super) fn source_data(&self, src: &Source, cx: &App) -> SourceData {
        let text = self.editor_text(cx);
        let clean = !src.is_dirty(src.part, &text);
        SourceData {
            part: (parts_of(&src.r).len() > 1).then_some(match src.part {
                Part::Spec => SourcePart::Spec,
                Part::Body => SourcePart::Body,
            }),
            clean,
            base: src
                .opened
                .get(&src.part)
                .filter(|o| !clean || **o != text)
                .cloned(),
            hidden: src
                .hidden
                .iter()
                .find(|(p, text)| src.is_dirty(**p, text))
                .map(|(p, text)| HiddenPart {
                    sql: text.clone(),
                    base: src.opened.get(p).cloned(),
                }),
        }
    }

    /// Unsaved edits in the part shown or in the hidden one.
    pub(super) fn any_part_dirty(&self, cx: &App) -> bool {
        self.routine
            .as_ref()
            .is_some_and(|s| s.hidden_dirty() || s.is_dirty(s.part, &self.editor_text(cx)))
    }

    /// The text "Save" writes to a .sql file: the editor's. When the hidden part of a
    /// Source tab has unsaved edits, both parts as a SQL*Plus script, so closing with
    /// "Save" loses neither.
    pub(crate) fn file_text(&self, cx: &App) -> String {
        let shown = self.editor_text(cx);
        let Some(src) = self.routine.as_ref().filter(|s| s.hidden_dirty()) else {
            return shown;
        };
        [Part::Spec, Part::Body]
            .into_iter()
            .filter_map(|p| {
                if p == src.part {
                    Some(&shown)
                } else {
                    src.hidden.get(&p)
                }
            })
            .map(|text| routine::strip_client_syntax(text))
            .filter(|text| !text.is_empty())
            .map(|text| text + "\n/\n")
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Spec / Body switch: the hidden part keeps its unsaved text. A part a
    /// restored tab does not have yet is read from the server first.
    pub(crate) fn switch_part(&mut self, part: Part, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.editor_text(cx);
        let Some(src) = self.routine.as_mut() else {
            return;
        };
        if src.part == part {
            return;
        }
        let Some(text) = src.hidden.remove(&part) else {
            let (owner, tab) = (src.owner.clone(), cx.entity());
            window.defer(cx, move |window, cx| {
                let _ = owner.update(cx, |l, cx| l.load_source(tab, part, window, cx));
            });
            return;
        };
        src.hidden.insert(src.part, current);
        src.part = part;
        src.errors.clear();
        src.note = None;
        self.set_editor_text(text, window, cx);
        // The part now hidden is saved with the Space from here on.
        cx.emit(TabEvent::Changed);
        cx.notify();
    }

    /// Fills a restored tab with the server's source. Parts with unsaved edits keep
    /// their text and the baseline they started from, so a change made on the server
    /// since then is still found when they are compiled.
    fn apply_loaded(&mut self, o: Opened, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.editor_text(cx);
        let Some(src) = self.routine.as_mut() else {
            return;
        };
        let mut show = None;
        for (p, fresh) in o.parts {
            let text = if p == src.part {
                Some(&current)
            } else {
                src.hidden.get(&p)
            };
            let same = text.is_some_and(|t| same_text(t, &fresh));
            let replace = match text {
                None => true,
                // Gone from the server: the text here may be the only copy.
                Some(t) => !src.is_dirty(p, t) && !fresh.trim().is_empty(),
            };
            if !same && !replace {
                src.saved.entry(p).or_insert_with(|| fresh.clone());
                src.opened.entry(p).or_insert(fresh);
                continue;
            }
            if p != src.part {
                src.hidden.insert(p, fresh.clone());
            } else if !same {
                show = Some(fresh.clone());
            }
            src.saved.insert(p, fresh.clone());
            src.opened.insert(p, fresh);
        }
        src.status = o.status;
        src.loaded = true;
        if let Some(text) = show {
            self.set_editor_text(text, window, cx);
        }
        self.doc.modified = self.doc.modified && self.any_part_dirty(cx);
        cx.notify();
    }

    /// `part` was saved as `text`; `fresh` is the source the server has now.
    pub(super) fn after_save(
        &mut self,
        part: Part,
        text: String,
        fresh: HashMap<Part, String>,
        cx: &mut Context<Self>,
    ) {
        let Some(src) = self.routine.as_mut() else {
            return;
        };
        src.loaded |= parts_of(&src.r).iter().all(|p| fresh.contains_key(p));
        src.saved.insert(part, text.clone());
        for (p, f) in fresh {
            if p == part {
                src.opened.insert(p, f);
            } else if p != src.part && src.hidden.get(&p).is_none_or(|t| !src.is_dirty(p, t)) {
                src.hidden.insert(p, f.clone());
                src.saved.insert(p, f.clone());
                src.opened.insert(p, f);
            }
            // A part with unsaved edits keeps the baseline it started from.
        }
        if src.part == part {
            self.doc.baseline = text;
        }
        // The other part, or typing during the save, can still be unsaved.
        self.doc.modified = self.any_part_dirty(cx);
    }
}

impl Locus {
    /// Loads a restored tab as soon as its connection is open. The connection opens
    /// with the first run or a click in the tree; nothing announces it.
    pub(super) fn watch_source(
        &mut self,
        tab: &Entity<QueryTab>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab = tab.downgrade();
        cx.spawn_in(window, async move |this, cx| {
            loop {
                let Ok(Some(r)) = tab.read_with(cx, |t, _| {
                    let src = t.routine.as_ref().filter(|s| !s.loaded)?;
                    Some(src.r.clone())
                }) else {
                    return;
                };
                let Ok(driver) = this.read_with(cx, |l, _| l.pool.open_driver(&r.conn_id)) else {
                    return;
                };
                if let Some(driver) = driver {
                    let res = read_all(driver, r).await;
                    let done = tab.update_in(cx, |t, window, cx| t.take_loaded(res, window, cx));
                    if done.unwrap_or(true) {
                        return;
                    }
                }
                cx.background_executor().timer(Duration::from_secs(1)).await;
            }
        })
        .detach();
    }

    /// Loads a restored tab now and shows `part`.
    fn load_source(
        &mut self,
        tab: Entity<QueryTab>,
        part: Part,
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
            let _ = tab.update_in(cx, |t, window, cx| {
                t.take_loaded(res, window, cx);
                if t.routine
                    .as_ref()
                    .is_some_and(|s| s.hidden.contains_key(&part))
                {
                    t.switch_part(part, window, cx);
                }
            });
        })
        .detach();
    }
}

impl QueryTab {
    /// Applies the result of a load; false when it has to be tried again.
    pub(super) fn take_loaded(
        &mut self,
        res: Result<Opened, DbError>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(src) = self.routine.as_mut() else {
            return true;
        };
        if src.loaded {
            return true;
        }
        if src.busy {
            // A compile is running: what was read may be older than its result.
            return false;
        }
        match res {
            Ok(o) => self.apply_loaded(o, window, cx),
            Err(e) if e.kind == ErrorKind::Connect => return false,
            Err(e) => {
                let msg = t!("routines.open_error", msg = e.message).into_owned();
                src.note = Some((false, msg));
                cx.notify();
            }
        }
        true
    }
}
