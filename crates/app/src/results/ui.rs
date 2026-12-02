//! The result area of a query tab: the strip (Data / Query Plan / Messages /
//! Statistics), the row filter, "Copy as", the Query Plan and Statistics
//! panes, and the Explain run. State lives in `ResultsUi` inside `QueryTab`.

use crate::query::tab::{MsgKind, QueryTab};
use crate::shell::scale::*;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::component::table::{TableSelection, TableState};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use locus_core::connection::db::{
    Cell, DbError, Driver, ErrorKind, Outcome, QueryEvent, QueryOptions,
};
use locus_core::connection::pool::Slot;
use locus_core::connection::store::SavedConnection;
use locus_core::query::plan::{self, Basis, Engine, Plan};
use locus_core::query::status::Phase;
use locus_core::util::copyfmt::{self, Dialect, Format};
use locus_core::util::fmt;
use rust_i18n::t;
use std::sync::Arc;
use std::time::{Duration, Instant};

mod panes;
mod strip;

/// A pane of the strip that is not simply "the result set in front".
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Special {
    /// Data with no result set (a write, or nothing returned).
    Data,
    Plan,
    Stats,
}

pub enum PlanState {
    Idle,
    Running {
        analyze: bool,
    },
    Done {
        plan: Plan,
        sql: String,
        elapsed: Duration,
    },
    Failed {
        msg: String,
    },
}

/// Times measured while the last run went on (relative to when the query started).
#[derive(Default)]
pub struct Timing {
    pub exec_start: Option<Instant>,
    pub first_row: Option<Duration>,
    pub end: Option<Duration>,
}

pub struct ResultsUi {
    pub special: Option<Special>,
    pub plan: PlanState,
    plan_task: Option<Task<()>>,
    pub filter_input: Entity<InputState>,
    debounce: Option<Task<()>>,
    /// Width of the strip as last painted (drives the icon-only / menu breakpoints).
    pub strip_w: std::rc::Rc<std::cell::Cell<f32>>,
    /// Width of the area the result tabs share, as last painted.
    pub tabs_w: std::rc::Rc<std::cell::Cell<f32>>,
    scan: Option<Task<()>>,
    pub timing: Timing,
    _sub: Subscription,
}

impl ResultsUi {
    pub fn new(window: &mut Window, cx: &mut Context<QueryTab>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("filter.placeholder").to_string())
        });
        let sub = cx.subscribe(&input, |this: &mut QueryTab, _, ev: &InputEvent, cx| {
            if let InputEvent::Change = ev {
                this.filter_changed(cx);
            }
        });
        Self {
            special: None,
            plan: PlanState::Idle,
            plan_task: None,
            filter_input: input,
            debounce: None,
            strip_w: std::rc::Rc::new(std::cell::Cell::new(800.0)),
            tabs_w: std::rc::Rc::new(std::cell::Cell::new(400.0)),
            scan: None,
            timing: Timing::default(),
            _sub: sub,
        }
    }
}

fn cell_text(c: Cell<'_>) -> Option<String> {
    match c {
        Cell::Null => None,
        Cell::Text(s) => Some(s.to_string()),
        Cell::Bytes(b) => Some(String::from_utf8_lossy(b).into_owned()),
    }
}

pub(crate) fn dialect_of(d: Option<&Arc<locus_core::connection::driver::DriverHandle>>) -> Dialect {
    d.map(|d| dialect_for(d.engine_kind()))
        .unwrap_or(Dialect::Mysql)
}

fn dialect_for(kind: locus_core::connection::store::DbKind) -> Dialect {
    locus_core::connection::engine::spec(kind).copy_dialect
}

#[cfg(test)]
mod tests {
    #[test]
    fn sql_server_uses_its_copy_dialect() {
        assert_eq!(
            super::dialect_for(locus_core::connection::store::DbKind::SqlServer),
            locus_core::util::copyfmt::Dialect::SqlServer
        );
    }
}

/// Which pane the strip shows.
#[derive(Clone, Copy)]
pub enum Pane {
    Data(usize),
    NoData,
    Messages,
    Plan,
    Stats,
}

impl QueryTab {
    pub fn pane(&self) -> Pane {
        match self.ui.special {
            Some(Special::Plan) => Pane::Plan,
            Some(Special::Stats) => Pane::Stats,
            Some(Special::Data) => Pane::NoData,
            None if self.out.active < self.out.results.len() => Pane::Data(self.out.active),
            None => Pane::Messages,
        }
    }

    /// Fresh run: clear the filter and the timing, show the data again.
    pub fn ui_on_run(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.ui.special = None;
        self.ui.timing = Timing::default();
        self.ui.scan = None;
        self.ui.debounce = None;
        self.ui
            .filter_input
            .update(cx, |s, cx| s.set_value("", window, cx));
    }

    pub fn show_result(&mut self, i: usize, cx: &mut Context<Self>) {
        self.ui.special = None;
        let changed = self.out.active != i;
        self.out.active = i;
        if changed && !self.ui.filter_input.read(cx).value().is_empty() {
            self.apply_filter(cx);
        }
        cx.notify();
    }

    pub fn show_special(&mut self, s: Special, cx: &mut Context<Self>) {
        self.ui.special = Some(s);
        cx.notify();
    }

    // ---- row filter ----------------------------------------------------------

    fn filter_changed(&mut self, cx: &mut Context<Self>) {
        self.ui.debounce = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            let _ = this.update(cx, |this, cx| this.apply_filter(cx));
        }));
    }

    /// Applies the input's text to the result in front (and clears the others).
    pub fn apply_filter(&mut self, cx: &mut Context<Self>) {
        let text = self.ui.filter_input.read(cx).value().to_string();
        for (i, r) in self.out.results.iter().enumerate() {
            let text = if i == self.out.active {
                text.as_str()
            } else {
                ""
            };
            r.table.update(cx, |t, cx| {
                if t.delegate().filter_text != text {
                    t.delegate_mut().set_filter(text);
                    t.clear_selection(cx);
                }
                cx.notify();
            });
        }
        self.pg.page = 0;
        self.apply_page(cx);
        self.ui.scan = None;
        self.kick_filter(cx);
        cx.notify();
    }

    /// Reads rows through the filter in short slices on the UI thread (about
    /// 3 ms each), so typing and scrolling stay smooth on 100,000 rows. Called
    /// again whenever new rows arrive.
    pub fn kick_filter(&mut self, cx: &mut Context<Self>) {
        let Some(table) = self.current_table().cloned() else {
            return;
        };
        if !table.read(cx).delegate().filter_active() || self.ui.scan.is_some() {
            return;
        }
        let weak = table.downgrade();
        self.ui.scan = Some(cx.spawn(async move |this, cx| {
            loop {
                let step = weak.update(cx, |t, cx| {
                    let done = t.delegate_mut().filter_step(Duration::from_millis(3));
                    cx.notify();
                    done
                });
                let Ok(done) = step else { break };
                let _ = this.update(cx, |this, cx| {
                    if done {
                        this.ui.scan = None;
                    }
                    cx.notify();
                });
                if done {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_millis(1))
                    .await;
            }
        }));
    }

    pub fn filter_scanning(&self) -> bool {
        self.ui.scan.is_some()
    }

    // ---- copy as ---------------------------------------------------------------

    pub fn copy_as(&mut self, fmt_: Format, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(table) = self.current_table().cloned() else {
            crate::shell::toast::show(t!("copy.nothing").to_string(), cx);
            return;
        };
        let (text, shown, total, label) = {
            let t = table.read(cx);
            let g = t.delegate();
            let n = g.rs.columns().len();
            let range = g
                .range_bounds()
                .filter(|(rs, cs)| rs.start() != rs.end() || cs.start() != cs.end());
            let (rows, cols): (Option<Vec<usize>>, std::ops::Range<usize>) =
                match (range, t.selection()) {
                    (Some((rs, cs)), _) => (Some(rs.collect()), *cs.start()..*cs.end() + 1),
                    (None, TableSelection::Cell(r, _) | TableSelection::Row(r)) => {
                        (Some(vec![r]), 0..n)
                    }
                    (None, TableSelection::Column(c)) => (None, c..c + 1),
                    (None, TableSelection::None) => (None, 0..n),
                };
            let (data, cut) = g.copy_table(rows.as_deref(), cols, copyfmt::COPY_CAP);
            let total = rows.as_ref().map(|r| r.len()).unwrap_or(g.matched());
            let name = g.origin_table().unwrap_or_else(|| "table".into());
            let driver = self.driver.clone();
            let quote = |s: &str| match &driver {
                Some(d) => d.quote_identifier(s),
                None => format!("`{}`", s.replace('`', "``")),
            };
            let text = copyfmt::render(fmt_, &data, &name, dialect_of(driver.as_ref()), &quote);
            let label = match fmt_ {
                Format::Csv => "CSV",
                Format::Json => "JSON",
                Format::Insert => "INSERT",
                Format::Markdown => "Markdown",
                Format::Tsv => "TSV",
                Format::JsonLines => "JSON Lines",
                Format::Html => "HTML",
            };
            (
                text,
                data.rows.len(),
                if cut { total } else { data.rows.len() },
                label,
            )
        };
        if shown == 0 {
            crate::shell::toast::show(t!("copy.nothing").to_string(), cx);
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        let msg = if shown < total {
            t!(
                "copy.done_capped",
                n = fmt::count(shown as u64),
                total = fmt::count(total as u64),
                fmt = label,
                cap = fmt::count(copyfmt::COPY_CAP as u64)
            )
            .into_owned()
        } else {
            t!("copy.done", rows = fmt::rows(shown as u64), fmt = label).into_owned()
        };
        crate::shell::toast::show(msg, cx);
    }

    // ---- explain ---------------------------------------------------------------

    /// Runs the plan statement for `stmt` on the tab's connection and shows it
    /// in the Query Plan pane. The caller has already passed the Production gate
    /// when `analyze` (it executes the statement).
    pub fn run_explain(
        &mut self,
        stmt: String,
        analyze: bool,
        show: bool,
        engine: Engine,
        conn: SavedConnection,
        password: Result<String, DbError>,
        slot: Slot,
        ro: Arc<std::sync::atomic::AtomicBool>,
        rt: tokio::runtime::Handle,
        cx: &mut Context<Self>,
    ) {
        if show {
            self.ui.special = Some(Special::Plan);
        }
        let password = match password {
            Ok(p) => p,
            Err(e) => {
                self.ui.plan = PlanState::Failed { msg: e.message };
                cx.notify();
                return;
            }
        };
        self.ui.plan = PlanState::Running { analyze };
        let variants = plan::explain_sql(engine, &stmt, analyze);
        self.ui.plan_task = Some(cx.spawn(async move |this, cx| {
            let t0 = Instant::now();
            let driver = {
                let mut g = slot.lock().await;
                match g.as_ref() {
                    Some(d) => d.clone(),
                    None => {
                        match locus_core::connection::driver::DriverHandle::connect(
                            &rt, &conn, password, ro,
                        )
                        .await
                        {
                            Ok(d) => {
                                let d = Arc::new(d);
                                *g = Some(d.clone());
                                d
                            }
                            Err(e) => {
                                drop(g);
                                let _ = this.update(cx, |this, cx| {
                                    this.ui.plan = PlanState::Failed { msg: e.message };
                                    this.ui.plan_task = None;
                                    cx.notify();
                                });
                                return;
                            }
                        }
                    }
                }
            };
            let mut found: Option<Plan> = None;
            let mut last: Option<String> = None;
            let n = variants.len();
            for (i, sql) in variants.into_iter().enumerate() {
                let mut h = driver.query(sql, QueryOptions::default());
                let mut ans = plan::Answer::default();
                let mut outcome = None;
                while let Some(ev) = h.next().await {
                    match ev {
                        QueryEvent::Columns(c) => {
                            ans.columns = c.iter().map(|c| c.name.clone()).collect()
                        }
                        QueryEvent::Batch(b) => {
                            for r in 0..b.rows() {
                                ans.rows.push(
                                    (0..b.columns()).map(|c| cell_text(b.cell(r, c))).collect(),
                                );
                            }
                        }
                        QueryEvent::Finished(o) => {
                            outcome = Some(o);
                            break;
                        }
                        _ => {}
                    }
                }
                match outcome {
                    Some(Outcome::Done { .. }) => match plan::parse(engine, analyze, &ans) {
                        Ok(p) => {
                            found = Some(p);
                            break;
                        }
                        Err(m) => {
                            last = Some(m);
                            // EXPLAIN ANALYZE already ran the statement: never run it twice.
                            if analyze {
                                break;
                            }
                        }
                    },
                    Some(Outcome::Failed(e)) => {
                        let syntax = e.code == Some(1064);
                        last = Some(match e.code {
                            Some(c) => format!("[{c}] {}", e.message),
                            None => e.message,
                        });
                        // Only a syntax error (the server does not know that form) tries the next form.
                        if !(syntax && i + 1 < n) {
                            break;
                        }
                    }
                    _ => {
                        last = Some(t!("state.cancelled").into_owned());
                        break;
                    }
                }
            }
            let elapsed = t0.elapsed();
            let _ = this.update(cx, |this, cx| {
                this.ui.plan = match found {
                    Some(plan) => PlanState::Done {
                        plan,
                        sql: stmt,
                        elapsed,
                    },
                    None => PlanState::Failed {
                        msg: last.unwrap_or_else(|| ErrorKind::Internal.to_string_lossy()),
                    },
                };
                this.ui.plan_task = None;
                cx.notify();
            });
        }));
        cx.notify();
    }
}

trait KindText {
    fn to_string_lossy(self) -> String;
}

impl KindText for ErrorKind {
    fn to_string_lossy(self) -> String {
        locus_core::query::status::error_title(self)
    }
}

/// Footer text of the Data pane: range, filter counts, page state.
pub fn data_range_text(
    a: u64,
    b: u64,
    total: u64,
    fetched: u64,
    filtered: bool,
    scanning: bool,
) -> String {
    let mut s = if filtered {
        t!(
            "filter.range",
            a = fmt::count(a),
            b = fmt::count(b),
            total = fmt::count(total),
            all = fmt::count(fetched)
        )
        .into_owned()
    } else {
        t!(
            "pager.range",
            a = fmt::count(a),
            b = fmt::count(b),
            total = fmt::count(total)
        )
        .into_owned()
    };
    if scanning {
        s.push_str(&t!("filter.scanning"));
    }
    s
}

#[allow(dead_code)]
fn _types(_: &TableState<crate::results::grid::ResultGrid>, _: Phase) {}
