//! Source tabs in the real window: restore, the two parts, compile state, layout.
use super::mysql_save::tests::rows;
use super::mysql_save::{Failed, Kept};
use super::ops::failure_text;
use super::{Opened, Source, SourceRef, badge_colors};
use crate::query::tab::QueryTab;
use crate::shell::ui_inspect::{
    assert_clean, assert_inset, assert_v_centers_aligned, bounds, dump_to_file, text_bounds,
};
use crate::shell::ui_tests::{frame, in_window, locus, sqlite};
use crate::shell::{Locus, Pool};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AnyWindowHandle, Entity, Hsla, Rgba, TestAppContext};
use locus_core::connection::db::{
    DbError, DbObjectKind, Driver, ErrorKind, Outcome, Param, QueryHandle, QueryOptions, finished,
};
use locus_core::connection::driver::DriverHandle;
use locus_core::connection::store::{DbKind, Env, SavedConnection};
use locus_core::query::types::{Dialect, Part};
use locus_core::workspace::spaces::{HiddenPart, SourceData, SourcePart, TabData};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
// The kit's `test` macro must not shadow Rust's.
use std::prelude::v1::test;

const SPEC: &str = "CREATE OR REPLACE PACKAGE \"A\".P AS\nEND;\n";
const BODY: &str = "CREATE OR REPLACE PACKAGE BODY \"A\".P AS\nEND;\n";

fn oracle() -> SavedConnection {
    let mut c = sqlite("o1", "ora", Env::Dev);
    c.kind = DbKind::Oracle;
    c
}

fn package() -> SourceRef {
    SourceRef {
        conn_id: "o1".into(),
        schema: "A".into(),
        kind: DbObjectKind::Package,
        name: "P".into(),
        dialect: Dialect::Oracle,
        mariadb: false,
    }
}

fn server(spec: &str, body: &str) -> Opened {
    Opened {
        parts: HashMap::from([(Part::Spec, spec.into()), (Part::Body, body.into())]),
        status: HashMap::from([(Part::Spec, "VALID".into()), (Part::Body, "INVALID".into())]),
    }
}

struct Fixture {
    window: AnyWindowHandle,
    view: Entity<Locus>,
    tab: Entity<QueryTab>,
}

/// The window with one Source tab made from `data`; `load` = read from the server already.
fn show(cx: &mut TestAppContext, data: impl FnOnce(&mut TabData), load: Option<Opened>) -> Fixture {
    let (window, view) = locus(cx, 1300., vec![oracle()], &["o1"], Some("o1"));
    let tab = in_window(cx, window, |window, cx| {
        view.update(cx, |l, cx| {
            let mut d = l.blank_tab(Some("o1".into()), cx);
            d.title = Some("P".into());
            data(&mut d);
            let tab = l.make_tab(&d, window, cx);
            if let Some(o) = load {
                let owner = cx.entity().downgrade();
                tab.update(cx, |t, _| {
                    let mut src = Source::new(package(), Part::Spec, owner);
                    src.set_server(o);
                    t.routine = Some(src);
                });
            }
            l.space_mut().add_tab(tab.clone(), cx);
            l.space_mut().show_alone(&d.id, cx);
            tab
        })
    });
    for _ in 0..3 {
        frame(cx, window);
    }
    Fixture { window, view, tab }
}

fn opened(cx: &mut TestAppContext) -> Fixture {
    show(cx, |d| d.sql = SPEC.into(), Some(server(SPEC, BODY)))
}

/// A tab restored from what `data` says about it.
fn restored(cx: &mut TestAppContext, data: TabData) -> Fixture {
    show(cx, |d| *d = data, None)
}

impl Fixture {
    fn update<R>(
        &self,
        cx: &mut TestAppContext,
        f: impl FnOnce(&mut QueryTab, &mut gpui_kit::Window, &mut gpui_kit::Context<QueryTab>) -> R,
    ) -> R {
        let r = in_window(cx, self.window, |w, cx| {
            self.tab.update(cx, |t, cx| f(t, w, cx))
        });
        frame(cx, self.window);
        r
    }

    /// Edits as the user does: the editor reports a change.
    fn type_text(&self, cx: &mut TestAppContext, text: &str) {
        let text = text.to_string();
        self.update(cx, |t, window, cx| {
            let state = t.editor.read(cx).state.clone();
            state.update(cx, |s, cx| s.replace_all(text, window, cx));
        });
    }

    fn switch(&self, cx: &mut TestAppContext, part: Part) {
        self.update(cx, |t, window, cx| t.switch_part(part, window, cx));
    }

    fn text(&self, cx: &mut TestAppContext) -> String {
        self.update(cx, |t, _, cx| t.editor_text(cx))
    }

    fn modified(&self, cx: &mut TestAppContext) -> bool {
        self.update(cx, |t, _, _| t.doc.modified)
    }

    /// Through the JSON of `spaces.json`.
    fn saved(&self, cx: &mut TestAppContext) -> TabData {
        let data = self.update(cx, |t, _, cx| t.data(cx));
        serde_json::from_str(&serde_json::to_string(&data).unwrap()).unwrap()
    }

    fn compiled(&self, cx: &mut TestAppContext, part: Part, text: &str, fresh: Opened) {
        let text = text.to_string();
        self.update(cx, |t, _, cx| t.after_save(part, text, fresh.parts, cx));
    }

    fn load(&self, cx: &mut TestAppContext, o: Opened) {
        self.update(cx, |t, window, cx| {
            assert!(t.take_loaded(Ok(o), window, cx))
        });
    }

    fn src<R>(&self, cx: &mut TestAppContext, f: impl FnOnce(&Source) -> R) -> R {
        self.update(cx, |t, _, _| f(t.routine.as_ref().expect("a Source tab")))
    }
}

// ---- reload ----------------------------------------------------------------------

#[gpui_kit::test]
fn reload_asks_before_it_drops_edits_of_either_part(cx: &mut TestAppContext) {
    let f = opened(cx);
    let asked = |cx: &mut TestAppContext| {
        in_window(cx, f.window, |w, cx| w.click("src-reload", cx));
        frame(cx, f.window);
        in_window(cx, f.window, |w, _| {
            let d = dump_to_file(w, "source-reload");
            std::fs::read_to_string(d)
                .unwrap()
                .contains("st-guard-discard")
        })
    };
    assert!(!asked(cx), "nothing to lose");
    // The edits are in the part that is not shown.
    f.type_text(cx, "CREATE OR REPLACE PACKAGE \"A\".P AS\n  x INT;\nEND;\n");
    f.switch(cx, Part::Body);
    assert!(asked(cx));
    in_window(cx, f.window, |w, _| assert_clean(w, "source-reload"));
    in_window(cx, f.window, |w, cx| w.click("st-guard-cancel", cx));
    frame(cx, f.window);
    f.switch(cx, Part::Spec);
    assert!(f.text(cx).contains("x INT"));
}

// ---- restart ---------------------------------------------------------------------

#[gpui_kit::test]
fn a_restored_package_shows_the_part_it_was_closed_with(cx: &mut TestAppContext) {
    let f = opened(cx);
    f.switch(cx, Part::Body);
    let data = f.saved(cx);
    assert!(!data.modified && data.sql == BODY);

    let f = restored(cx, data);
    assert_eq!(f.src(cx, |s| (s.part, s.loaded)), (Part::Body, false));
    // No connection: the other part is not there yet and is not shown as empty.
    f.switch(cx, Part::Spec);
    assert_eq!(f.src(cx, |s| s.part), Part::Body);
    assert_eq!(f.text(cx), BODY);
    // Read from the server later: both parts and the status; clean text follows the server.
    let newer = BODY.replace("END", "  x INT;\nEND");
    f.load(cx, server(SPEC, &newer));
    assert_eq!(f.text(cx), newer);
    assert_eq!(f.src(cx, |s| s.status[&Part::Body].clone()), "INVALID");
    f.switch(cx, Part::Spec);
    assert_eq!(f.text(cx), SPEC);
    assert!(!f.modified(cx));
}

#[gpui_kit::test]
fn unsaved_edits_of_both_parts_survive_a_restart(cx: &mut TestAppContext) {
    let f = opened(cx);
    let (spec, body) = (SPEC.replace("END", "a;END"), BODY.replace("END", "b;END"));
    f.type_text(cx, &spec);
    f.switch(cx, Part::Body);
    f.type_text(cx, &body);
    let data = f.saved(cx);

    let f = restored(cx, data);
    assert_eq!(f.text(cx), body);
    f.switch(cx, Part::Spec);
    assert_eq!(f.text(cx), spec);
    // Someone changed the body on the server meanwhile: the edits stay, and the
    // baseline is the text they started from, so the compile finds the conflict.
    f.load(cx, server(SPEC, "CREATE OR REPLACE PACKAGE BODY theirs"));
    assert_eq!(f.text(cx), spec);
    f.src(cx, |s| {
        assert_eq!(s.hidden[&Part::Body], body);
        assert_eq!(s.opened[&Part::Body], BODY);
        assert_eq!(s.opened[&Part::Spec], SPEC);
    });
    assert!(f.modified(cx));
}

#[gpui_kit::test]
fn an_older_file_tells_the_part_by_its_text(cx: &mut TestAppContext) {
    let mut data = opened(cx).saved(cx);
    data.sql = BODY.into();
    data.modified = true;
    data.obj.as_mut().unwrap().source = None;
    let f = restored(cx, data);
    assert_eq!(f.src(cx, |s| s.part), Part::Body);
    // The text was the server's after all: nothing is unsaved.
    f.load(cx, server(SPEC, BODY));
    assert_eq!(f.src(cx, |s| s.hidden[&Part::Spec].clone()), SPEC);
    assert!(!f.modified(cx));
}

#[gpui_kit::test]
fn text_of_a_dropped_object_is_kept(cx: &mut TestAppContext) {
    let data = opened(cx).saved(cx);
    let f = restored(cx, data);
    f.load(cx, server("", ""));
    assert_eq!(f.text(cx), SPEC);
}

#[gpui_kit::test]
fn what_the_file_keeps_of_a_source_tab(cx: &mut TestAppContext) {
    let f = opened(cx);
    let of = |d: TabData| d.obj.unwrap().source.unwrap();
    let clean = SourceData {
        part: Some(SourcePart::Spec),
        clean: true,
        ..Default::default()
    };
    assert_eq!(of(f.saved(cx)), clean);
    f.type_text(cx, "PACKAGE edited");
    f.switch(cx, Part::Body);
    assert_eq!(
        of(f.saved(cx)),
        SourceData {
            part: Some(SourcePart::Body),
            hidden: Some(HiddenPart {
                sql: "PACKAGE edited".into(),
                base: Some(SPEC.into()),
            }),
            ..clean
        }
    );
}

// ---- compiling one part ------------------------------------------------------------

#[gpui_kit::test]
fn compiling_one_part_keeps_the_other_ones_edits_unsaved(cx: &mut TestAppContext) {
    let f = opened(cx);
    let (spec, body) = (SPEC.replace("END", "a;END"), BODY.replace("END", "b;END"));
    f.type_text(cx, &spec);
    f.switch(cx, Part::Body);
    f.type_text(cx, &body);
    // The body compiles; the spec was changed by someone else at the same time.
    f.compiled(
        cx,
        Part::Body,
        &body,
        server("CREATE PACKAGE theirs", &body),
    );
    assert!(f.modified(cx), "the spec still has unsaved edits");
    f.src(cx, |s| {
        assert_eq!(s.hidden[&Part::Spec], spec);
        assert_eq!(
            s.opened[&Part::Spec],
            SPEC,
            "their change is still a conflict"
        );
    });
    // Closing asks.
    let id = f.tab.read_with(cx, |t, _| t.id.clone());
    in_window(cx, f.window, |w, cx| {
        f.view.update(cx, |l, cx| l.close_tab(&id, w, cx))
    });
    frame(cx, f.window);
    assert!(
        f.view
            .read_with(cx, |l, cx| l.space().tab(&id, cx).is_some())
    );
    // "Save" there writes both parts.
    let file = f.update(cx, |t, _, cx| t.file_text(cx));
    assert!(
        file.contains("a;END;\n/\n") && file.ends_with("b;END;\n/\n"),
        "{file}"
    );

    f.switch(cx, Part::Spec);
    f.compiled(cx, Part::Spec, &spec, server(&spec, &body));
    assert!(!f.modified(cx));
}

#[gpui_kit::test]
fn typing_during_a_compile_stays_unsaved(cx: &mut TestAppContext) {
    let f = opened(cx);
    f.type_text(cx, "PACKAGE later");
    f.compiled(cx, Part::Spec, "PACKAGE sent", server("PACKAGE sent", BODY));
    assert!(f.modified(cx));
}

/// An Oracle server with the package `A.P`; keeps the statements it was sent.
#[derive(Clone)]
struct OracleStub {
    /// `ALL_SOURCE` text of the spec and the body.
    source: Arc<Mutex<[&'static str; 2]>>,
    sent: Arc<Mutex<Vec<String>>>,
}

impl Driver for OracleStub {
    fn kind(&self) -> &'static str {
        "oracle"
    }
    fn quote_identifier(&self, name: &str) -> String {
        format!("\"{name}\"")
    }
    fn kill_session(&self, _: u64) -> QueryHandle {
        finished(Outcome::Done { rows: 0 })
    }
    fn query(&self, sql: String, _: QueryOptions) -> QueryHandle {
        if sql.starts_with("CREATE") {
            self.sent.lock().unwrap().push(sql);
        }
        finished(Outcome::Done { rows: 0 })
    }
    fn execute(&self, sql: String, params: Vec<Param>, _: QueryOptions) -> QueryHandle {
        if sql.contains("ALL_SOURCE") {
            let body = matches!(&params[2], Param::Text(t) if t.ends_with("BODY"));
            return rows(&[&[Some(self.source.lock().unwrap()[body as usize])]]);
        }
        if sql.contains("ALL_OBJECTS") {
            return rows(&[
                &[Some("PACKAGE"), Some("VALID"), None],
                &[Some("PACKAGE BODY"), Some("VALID"), None],
            ]);
        }
        rows(&[])
    }
}

impl Fixture {
    fn connect(&self, cx: &mut TestAppContext, d: OracleStub) {
        let d = Arc::new(DriverHandle::from_driver(DbKind::Oracle, d));
        self.view.update(cx, |l, _| {
            *l.pool.slot("o1").try_lock().unwrap() = Some(d);
            l.conns[0].user = "A".into();
        });
    }

    fn compile(&self, cx: &mut TestAppContext) {
        in_window(cx, self.window, |w, cx| {
            self.view
                .update(cx, |l, cx| l.compile_source(self.tab.clone(), w, cx))
        });
        frame(cx, self.window);
    }

    /// Clicks a button of the open dialog.
    fn click(&self, cx: &mut TestAppContext, id: &'static str) {
        in_window(cx, self.window, |w, cx| w.click(id, cx));
        frame(cx, self.window);
    }
}

#[gpui_kit::test]
fn a_restored_tab_loads_when_its_connection_opens(cx: &mut TestAppContext) {
    let f = opened(cx);
    let spec = SPEC.replace("END", "a;END");
    f.type_text(cx, &spec);
    let data = f.saved(cx);
    let stub = OracleStub {
        source: Arc::new(Mutex::new([
            "PACKAGE P AS\nEND;",
            "PACKAGE BODY P AS\nEND;",
        ])),
        sent: Default::default(),
    };

    // By itself, within a second.
    let f = restored(cx, data.clone());
    f.connect(cx, stub.clone());
    cx.executor().advance_clock(Duration::from_secs(1));
    frame(cx, f.window);
    f.src(cx, |s| {
        assert!(s.loaded && s.status[&Part::Spec] == "VALID");
        assert_eq!(s.hidden[&Part::Body], BODY);
    });
    assert_eq!(f.text(cx), spec);
    assert!(f.modified(cx));

    // At once when the other part is asked for; compiling sends the edits.
    let f = restored(cx, data.clone());
    f.connect(cx, stub.clone());
    f.switch(cx, Part::Body);
    assert_eq!(f.text(cx), BODY);
    f.switch(cx, Part::Spec);
    f.compile(cx);
    f.click(cx, "confirm-run");
    assert_eq!(*stub.sent.lock().unwrap(), [spec.trim_end()]);
    assert!(!f.modified(cx));

    // Changed on the server while the app was closed: compiling asks first.
    stub.source.lock().unwrap()[0] = "PACKAGE P AS theirs END;";
    let f = restored(cx, data);
    f.connect(cx, stub.clone());
    f.compile(cx);
    f.click(cx, "cf-cancel");
    assert_eq!(stub.sent.lock().unwrap().len(), 1);
}

// ---- failed saves ------------------------------------------------------------------

#[gpui_kit::test]
fn a_lost_original_stays_in_its_own_tab(cx: &mut TestAppContext) {
    let f = opened(cx);
    let before = f.view.read_with(cx, |l, _| l.space().tabs.len());
    in_window(cx, f.window, |w, cx| {
        f.view.update(cx, |l, cx| {
            l.keep_lost_original(&f.tab, "CREATE original".into(), w, cx)
        })
    });
    f.view.read_with(cx, |l, cx| {
        let tabs = &l.space().tabs;
        assert_eq!(tabs.len(), before + 1);
        let kept = tabs
            .iter()
            .map(|t| t.read(cx).data(cx))
            .find(|d| d.sql == "CREATE original")
            .expect("the original is a tab");
        assert!(kept.modified && kept.title.unwrap().contains('P'));
    });
}

#[test]
fn failure_texts_say_what_happened_to_the_object() {
    let text = |kept| {
        failure_text(
            &package(),
            &Failed {
                err: DbError::new(ErrorKind::Query, "bad syntax"),
                kept,
            },
        )
    };
    let lost = text(Kept::Lost {
        text: String::new(),
        why: "server gone".into(),
    });
    assert!(lost.contains("A.P") && lost.contains("server gone") && lost.contains("bad syntax"));
    let all = [
        lost,
        text(Kept::Untouched),
        text(Kept::Unreadable),
        text(Kept::NotRestorable),
        text(Kept::Restored),
    ];
    for (i, a) in all.iter().enumerate() {
        assert!(
            a.contains("bad syntax") && !a.contains("%{") && !a.contains("routines."),
            "{a}"
        );
        assert!(!all[i + 1..].contains(a));
    }
}

// ---- toolbar -----------------------------------------------------------------------

fn luminance(c: Rgba) -> f32 {
    let lin = |v: f32| {
        if v <= 0.03928 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

fn contrast(text: Hsla, bg: Hsla, under: Hsla) -> f32 {
    let (a, b) = (luminance(text.into()), luminance(under.blend(bg).into()));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

#[gpui_kit::test]
fn ui_inspect_source_bar_and_status_badge(cx: &mut TestAppContext) {
    let f = opened(cx);
    for (part, label) in [
        (Part::Spec, rust_i18n::t!("routines.valid")),
        (Part::Body, rust_i18n::t!("routines.invalid")),
    ] {
        f.switch(cx, part);
        in_window(cx, f.window, |w, _| {
            dump_to_file(w, "sweep-source-tab");
            assert_clean(w, "sweep-source-tab");
            let (badge, text) = (bounds(w, "src-status"), text_bounds(w, &label));
            assert_inset(badge, text, 1., "badge label");
            assert_v_centers_aligned(
                &[
                    ("bar", bounds(w, "src-bar")),
                    ("badge", badge),
                    ("spec", bounds(w, "src-spec")),
                    ("compile", bounds(w, "src-compile")),
                ],
                0.5,
            );
        });
    }
    // The failure text under the editor.
    f.update(cx, |t, _, cx| {
        t.routine.as_mut().unwrap().note = Some((false, "Not saved: ".repeat(60)));
        cx.notify();
    });
    in_window(cx, f.window, |w, _| {
        assert_clean(w, "source-message");
        assert!(f32::from(bounds(w, "src-message").size.height) > 40.);
    });
}

#[gpui_kit::test]
fn status_badge_is_readable_in_both_themes(cx: &mut TestAppContext) {
    use gpui_kit::component::{Theme, ThemeMode};
    let f = opened(cx);
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        in_window(cx, f.window, |w, cx| {
            Theme::change(mode, Some(w), cx);
            let t = crate::shell::theme::tokens(cx);
            for bad in [false, true] {
                let (bg, fg) = badge_colors(t, bad);
                for under in [t.main, t.ed, t.panel] {
                    let c = contrast(fg, bg, under);
                    assert!(c >= 4.5, "dark {}, bad {bad}: {c:.2}", t.dark);
                }
            }
        });
    }
}

// ---- F4 ----------------------------------------------------------------------------

/// Types `text` (`|` = the cursor) in a query tab of `conn`, presses F4 and waits for
/// a tab (`Ok`) or a toast (`Err`).
fn press_f4(
    cx: &mut TestAppContext,
    window: AnyWindowHandle,
    view: &Entity<Locus>,
    text: &str,
    wait: Duration,
) -> Result<(), String> {
    let cursor = text.find('|').unwrap();
    let text = text.replacen('|', "", 1);
    let before = in_window(cx, window, |w, cx| {
        view.update(cx, |l, cx| {
            let mut d = l.blank_tab(Some("o1".into()), cx);
            d.sql = text;
            let tab = l.make_tab(&d, w, cx);
            l.space_mut().add_tab(tab.clone(), cx);
            l.space_mut().show_alone(&d.id, cx);
            let state = tab.read(cx).editor.read(cx).state.clone();
            state.update(cx, |s, cx| {
                s.set_selected_range(cursor..cursor, cx);
                s.focus(w, cx);
            });
            l.space().tabs.len()
        })
    });
    frame(cx, window);
    cx.simulate_keystrokes(window, "f4");
    let end = std::time::Instant::now() + wait;
    loop {
        cx.run_until_parked();
        if view.read_with(cx, |l, _| l.space().tabs.len()) > before {
            frame(cx, window);
            return Ok(());
        }
        let said = view.read_with(cx, |l, cx| l.toasts.read(cx).newest().map(String::from));
        if let Some(said) = said {
            return Err(said);
        }
        assert!(std::time::Instant::now() < end, "nothing happened");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[gpui_kit::test]
fn f4_without_a_name_or_on_another_engine_opens_nothing(cx: &mut TestAppContext) {
    for (kind, text, says) in [
        (DbKind::Oracle, "SELECT 1 + | 2", "locate.no_name"),
        (DbKind::Postgres, "emp_pkg|", "locate.oracle_only"),
    ] {
        let mut conn = oracle();
        conn.kind = kind;
        let (window, view) = locus(cx, 1300., vec![conn], &["o1"], Some("o1"));
        cx.update(|cx| cx.bind_keys(crate::shell::keymap::defaults(cx)));
        let said = press_f4(cx, window, &view, text, Duration::from_secs(1));
        assert_eq!(said, Err(rust_i18n::t!(says).into_owned()), "{text}");
    }
}

/// `ORACLE_TEST_HOST` / `_PORT` / `_SERVICE` / `_USER` / `_PASSWORD`; skipped without them.
/// Reads only what every server has.
#[gpui_kit::test]
fn f4_opens_the_object_under_the_cursor(cx: &mut TestAppContext) {
    let env = |n: &str| std::env::var(format!("ORACLE_TEST_{n}")).ok();
    let (Some(host), Some(password)) = (env("HOST"), env("PASSWORD")) else {
        return;
    };
    let mut conn = oracle();
    conn.host = host;
    conn.port = env("PORT").unwrap().parse().unwrap();
    conn.user = env("USER").unwrap();
    conn.database = env("SERVICE");
    conn.tls = locus_core::connection::store::Tls::Disabled;
    cx.executor().allow_parking();
    let (window, view) = locus(cx, 1300., vec![conn.clone()], &["o1"], Some("o1"));
    cx.update(|cx| cx.bind_keys(crate::shell::keymap::defaults(cx)));
    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    view.update(cx, |l, _| {
        l.pool = Pool::new(rt.handle().clone());
        l.store.set_password(&conn, Some(&password)).unwrap()
    });
    // Not connected yet: F4 connects. The public synonym leads to the package of SYS.
    let long = Duration::from_secs(20);
    let text = "BEGIN\n  dbms_output.put_|line('x');\nEND;";
    assert_eq!(press_f4(cx, window, &view, text, long), Ok(()));
    view.read_with(cx, |l, cx| {
        let tab = l.active_tab(cx).read(cx);
        let r = &tab.routine.as_ref().expect("a Source tab").r;
        assert_eq!(
            (r.schema.as_str(), r.kind, r.name.as_str()),
            ("SYS", DbObjectKind::Package, "DBMS_OUTPUT")
        );
        let source = tab.editor_text(cx).to_lowercase();
        assert!(source.contains("procedure put_line"), "{source}");
    });
    // A table opens its structure.
    assert_eq!(
        press_f4(cx, window, &view, "SELECT * FROM dual|", long),
        Ok(())
    );
    view.read_with(cx, |l, cx| {
        let tab = l.active_tab(cx).read(cx);
        let r = &tab.structure.as_ref().expect("a structure tab").r;
        assert_eq!((r.schema.as_str(), r.table.as_str()), ("SYS", "DUAL"));
    });
    let said = press_f4(cx, window, &view, "no_such_pkg_here|", long);
    assert!(said.is_err_and(|s| s.contains("NO_SUCH_PKG_HERE")));
}
