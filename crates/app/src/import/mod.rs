//! Import wizard: a CSV / TSV / spreadsheet file into an existing table or a
//! new one. Steps: file (format, preview) → mapping → options → run.
//! The logic (reading, conversion, SQL, the run itself) is
//! `locus_core::data_io::import`; this is the dialog around it. The write goes
//! through the Production gate (`Locus::gate`) before it starts.
use crate::shell::scale::*;
use crate::shell::seg::{SegItem, seg};
use crate::shell::*;
use gpui_kit::component::Disableable as _;
use locus_core::connection::db::Driver as _;
use locus_core::connection::driver::DriverHandle;
use locus_core::connection::store::DbKind;
use locus_core::data_io::import::infer::infer_columns;
use locus_core::data_io::import::source::{self, CsvOptions, Preview, SourceSpec};
use locus_core::data_io::import::{
    self, ColumnMap, ConvertOptions, DateFormat, ImportJob, ImportOptions, OnError, Progress,
    Report, TargetColumn, TxScope,
};
use parking_lot::Mutex;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};

mod render;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Step {
    File,
    Mapping,
    Options,
    Run,
}

type Shared = Arc<Mutex<Progress>>;

pub(crate) struct ImportWizard {
    wb: WeakEntity<Locus>,
    conn: SavedConnection,
    driver: Arc<DriverHandle>,
    engine: DbKind,
    schema: String,
    rt: tokio::runtime::Handle,
    step: Step,
    /// `Some`: import into this table; `None`: create a new one.
    existing: Option<String>,
    table_in: Entity<InputState>,
    target_cols: Vec<TargetColumn>,
    path: Option<PathBuf>,
    sheets: Vec<String>,
    sheet: Option<String>,
    csv: CsvOptions,
    pv: Option<Preview>,
    names: Vec<String>,
    err: Option<String>,
    map_to: Vec<Option<usize>>,
    new_name: Vec<Entity<InputState>>,
    new_type: Vec<Entity<InputState>>,
    new_skip: Vec<bool>,
    empty_null: bool,
    trim: bool,
    skip_errors: bool,
    per_batch: bool,
    clear_first: bool,
    save_errors: bool,
    confirm_clear: bool,
    date_in: Entity<InputState>,
    batch_in: Entity<InputState>,
    shared: Shared,
    cancel: Arc<AtomicBool>,
    running: bool,
    progress: Progress,
    report: Option<Report>,
}

impl Locus {
    /// Opens the wizard. `table`: import into it; `None`: into a new table of `schema`.
    pub(crate) fn open_import(
        &mut self,
        conn_id: String,
        schema: String,
        table: Option<String>,
        file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(conn) = self.conns.iter().find(|c| c.id == conn_id).cloned() else {
            return;
        };
        if !locus_core::connection::engine::spec(conn.kind).is_sql {
            return;
        }
        let Some(driver) = self.pool.open_driver(&conn_id) else {
            crate::shell::toast::show(t!("error.no_connection").to_string(), cx);
            return;
        };
        let schema = if schema.is_empty() {
            self.default_schema(&conn_id).unwrap_or_default()
        } else {
            schema
        };
        let wb = cx.entity().downgrade();
        let rt = self.pool.rt().clone();
        let wiz = cx.new(|cx| ImportWizard::new(wb, conn, driver, schema, table, rt, window, cx));
        if let Some(f) = file {
            wiz.update(cx, |w, cx| w.set_file(f, window, cx));
        }
        window.open_pop_dialog(cx, move |dialog, _, _| {
            dialog
                .title(t!("imp.title").to_string())
                .w(px(W_DLG_L + 80.))
                .child(wiz.clone())
        });
    }
}

impl ImportWizard {
    #[allow(clippy::too_many_arguments)]
    fn new(
        wb: WeakEntity<Locus>,
        conn: SavedConnection,
        driver: Arc<DriverHandle>,
        schema: String,
        existing: Option<String>,
        rt: tokio::runtime::Handle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let engine = driver.engine_kind();
        let table_in = cx
            .new(|cx| InputState::new(window, cx).placeholder(t!("imp.new_table_ph").to_string()));
        let date_in =
            cx.new(|cx| InputState::new(window, cx).placeholder(t!("imp.date_ph").to_string()));
        let batch_in = cx.new(|cx| InputState::new(window, cx));
        batch_in.update(cx, |s, cx| s.set_value("1000".to_string(), window, cx));
        let mut me = Self {
            wb,
            conn,
            driver,
            engine,
            schema,
            rt,
            step: Step::File,
            existing,
            table_in,
            target_cols: Vec::new(),
            path: None,
            sheets: Vec::new(),
            sheet: None,
            csv: CsvOptions::default(),
            pv: None,
            names: Vec::new(),
            err: None,
            map_to: Vec::new(),
            new_name: Vec::new(),
            new_type: Vec::new(),
            new_skip: Vec::new(),
            empty_null: true,
            trim: true,
            skip_errors: false,
            per_batch: false,
            clear_first: false,
            save_errors: true,
            confirm_clear: false,
            date_in,
            batch_in,
            shared: Default::default(),
            cancel: Arc::new(AtomicBool::new(false)),
            running: false,
            progress: Progress::default(),
            report: None,
        };
        me.load_target(cx);
        me
    }

    /// Columns of the existing target table.
    fn load_target(&mut self, cx: &mut Context<Self>) {
        let Some(table) = self.existing.clone() else {
            return;
        };
        let (driver, schema) = (self.driver.clone(), self.schema.clone());
        cx.spawn(async move |this, cx| {
            let cols = match driver.catalog() {
                Some(c) => c.columns(&schema, &table).await.map_err(|e| e.message),
                None => Err("no catalog".to_string()),
            };
            let _ = this.update(cx, |w, cx| {
                match cols {
                    Ok(c) => {
                        w.target_cols = c
                            .into_iter()
                            .map(|c| TargetColumn {
                                name: c.name,
                                type_name: c.type_name,
                            })
                            .collect()
                    }
                    Err(e) => w.err = Some(e),
                }
                w.remap();
                cx.notify();
            });
        })
        .detach();
    }

    fn pick_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: None,
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(p) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |w, window, cx| w.set_file(p, window, cx));
        })
        .detach();
    }

    fn set_file(&mut self, p: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        self.err = None;
        self.sheets.clear();
        self.sheet = None;
        if source::is_spreadsheet(&p) {
            match source::sheet_names(&p) {
                Ok(s) => {
                    self.sheet = s.first().cloned();
                    self.sheets = s;
                }
                Err(e) => self.err = Some(e),
            }
        } else {
            match source::detect(&p) {
                Ok(d) => {
                    self.csv.encoding = d.encoding;
                    self.csv.delimiter = d.delimiter;
                }
                Err(e) => self.err = Some(e.to_string()),
            }
        }
        if self.existing.is_none() && self.table_in.read(cx).value().is_empty() {
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            let name: String = stem
                .chars()
                .map(|c| {
                    if c.is_alphanumeric() || c == '_' {
                        c
                    } else {
                        '_'
                    }
                })
                .collect();
            self.table_in
                .update(cx, |s, cx| s.set_value(name, window, cx));
        }
        self.path = Some(p);
        self.reload(window, cx);
    }

    fn spec(&self) -> Option<SourceSpec> {
        Some(SourceSpec {
            path: self.path.clone()?,
            sheet: self.sheet.clone(),
            csv: self.csv.clone(),
        })
    }

    fn convert_opts(&self, cx: &App) -> ConvertOptions {
        let f = self.date_in.read(cx).value().trim().to_string();
        ConvertOptions {
            empty_as_null: self.empty_null,
            trim: self.trim,
            date_format: if f.is_empty() {
                DateFormat::Auto
            } else {
                DateFormat::Custom(f)
            },
        }
    }

    /// Reads the preview again after the file, sheet or format changed.
    fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(spec) = self.spec() else { return };
        match source::preview(&spec, 100) {
            Ok(pv) => {
                self.err = None;
                self.names = source::column_names(&pv.header, pv.ncols);
                let types = infer_columns(&pv.rows, pv.ncols, &self.convert_opts(cx));
                self.new_name = self
                    .names
                    .iter()
                    .map(|n| cx.new(|cx| InputState::new(window, cx).default_value(n.clone())))
                    .collect();
                self.new_type = types
                    .iter()
                    .map(|t| t.sql(self.engine))
                    .map(|s| cx.new(|cx| InputState::new(window, cx).default_value(s)))
                    .collect();
                self.new_skip = vec![false; pv.ncols];
                self.pv = Some(pv);
                self.remap();
            }
            Err(e) => {
                self.err = Some(e);
                self.pv = None;
            }
        }
        cx.notify();
    }

    fn remap(&mut self) {
        if self.existing.is_some() {
            self.map_to =
                import::auto_map_sources(&self.names, self.csv.has_header, &self.target_cols);
        }
    }

    fn cycle_target(&mut self, i: usize) {
        let n = self.target_cols.len();
        let cur = self.map_to.get(i).copied().flatten();
        let used: Vec<usize> = self
            .map_to
            .iter()
            .enumerate()
            .filter(|(j, _)| *j != i)
            .filter_map(|(_, t)| *t)
            .collect();
        let mut next = cur.map(|c| c + 1).unwrap_or(0);
        while next < n && used.contains(&next) {
            next += 1;
        }
        if let Some(slot) = self.map_to.get_mut(i) {
            *slot = (next < n).then_some(next);
        }
    }

    fn table_name(&self, cx: &App) -> String {
        match &self.existing {
            Some(t) => t.clone(),
            None => self.table_in.read(cx).value().trim().to_string(),
        }
    }

    fn mapping(&self, cx: &App) -> (Option<Vec<import::sqlgen::NewColumn>>, Vec<ColumnMap>) {
        if self.existing.is_some() {
            let maps = self
                .map_to
                .iter()
                .enumerate()
                .filter_map(|(i, t)| {
                    let c = self.target_cols.get((*t)?)?;
                    Some(ColumnMap {
                        source: i,
                        target: c.name.clone(),
                        kind: import::kind_of(self.engine, &c.type_name),
                    })
                })
                .collect();
            (None, maps)
        } else {
            let names: Vec<String> = self
                .new_name
                .iter()
                .map(|n| n.read(cx).value().trim().to_string())
                .collect();
            let types: Vec<String> = self
                .new_type
                .iter()
                .map(|n| n.read(cx).value().trim().to_string())
                .collect();
            let (cols, maps) = import::plan_new_table(&names, &types, &self.new_skip, self.engine);
            (Some(cols), maps)
        }
    }

    fn job(&self, cx: &App) -> Option<ImportJob> {
        let source = self.spec()?;
        let (create, maps) = self.mapping(cx);
        let log = self.save_errors.then(|| {
            let p = &source.path;
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            p.with_file_name(format!("{stem}.import-errors.csv"))
        });
        let batch = self
            .batch_in
            .read(cx)
            .value()
            .trim()
            .parse::<usize>()
            .unwrap_or(1000)
            .clamp(1, 100_000);
        let (schema, table) = if self.existing.is_some() {
            (
                (!self.schema.is_empty()).then(|| self.schema.clone()),
                self.table_name(cx),
            )
        } else {
            import::split_target(
                (!self.schema.is_empty()).then_some(self.schema.as_str()),
                &self.table_name(cx),
            )
        };
        Some(ImportJob {
            source,
            engine: self.engine,
            schema,
            table,
            create,
            maps,
            options: ImportOptions {
                convert: self.convert_opts(cx),
                on_error: if self.skip_errors {
                    OnError::Skip
                } else {
                    OnError::Stop
                },
                clear_first: self.clear_first && self.existing.is_some(),
                batch_size: batch,
                scope: if self.per_batch {
                    TxScope::PerBatch
                } else {
                    TxScope::Single
                },
                error_log: log,
            },
        })
    }

    fn problem(&self, cx: &App) -> Option<String> {
        if self.table_name(cx).is_empty() {
            return Some(t!("imp.err_table").to_string());
        }
        let (create, maps) = self.mapping(cx);
        if maps.is_empty() {
            return Some(t!("imp.err_no_map").to_string());
        }
        if let Some(c) = create {
            let mut seen = std::collections::HashSet::new();
            for col in &c {
                if col.name.is_empty()
                    || col.sql_type.is_empty()
                    || !seen.insert(col.name.to_lowercase())
                {
                    return Some(t!("imp.err_cols").to_string());
                }
            }
        }
        None
    }

    /// Import pressed: confirm clearing, then the Production gate, then run.
    fn request(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(p) = self.problem(cx) {
            self.err = Some(p);
            return cx.notify();
        }
        if self.clear_first && self.existing.is_some() && !self.confirm_clear {
            self.confirm_clear = true;
            return cx.notify();
        }
        let Some(job) = self.job(cx) else { return };
        let q = import::sqlgen::qualified(self.engine, job.schema.as_deref(), &job.table);
        let mut sql = String::new();
        if job.create.is_some() {
            sql.push_str(&format!("CREATE TABLE {q} (...);\n"));
        }
        if job.options.clear_first {
            sql.push_str(&format!("DELETE FROM {q};\n"));
        }
        sql.push_str(&format!(
            "INSERT INTO {q} (...) VALUES (...) /* {} */",
            job.source.path.display()
        ));
        let classified = Locus::classify_run(&sql);
        let wiz = cx.entity();
        let go: crate::prod::Cont =
            Rc::new(move |_, window, cx| wiz.update(cx, |w, cx| w.begin(window, cx)));
        let g = crate::prod::Gated {
            tab: None,
            conn: self.conn.clone(),
            classified,
            preview: sql,
            go,
        };
        let _ = self.wb.update(cx, |wb, cx| wb.gate(g, window, cx));
    }

    fn begin(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(job) = self.job(cx) else { return };
        self.step = Step::Run;
        self.running = true;
        self.report = None;
        self.err = None;
        self.cancel.store(false, Ordering::Relaxed);
        *self.shared.lock() = Progress::default();
        let (driver, cancel, shared) = (
            self.driver.clone(),
            self.cancel.clone(),
            self.shared.clone(),
        );
        let sink = shared.clone();
        let handle = self.rt.spawn(async move {
            import::run(driver, job, cancel, move |p| *sink.lock() = p).await
        });
        cx.spawn_in(window, async move |this, cx| {
            let mut handle = handle;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(250))
                    .await;
                let snap = shared.lock().clone();
                let done = handle.is_finished();
                if this
                    .update(cx, |w, cx| {
                        w.progress = snap;
                        cx.notify();
                    })
                    .is_err()
                {
                    return;
                }
                if done {
                    break;
                }
            }
            let rep = (&mut handle).await.unwrap_or_else(|e| Report {
                fatal: Some(e.to_string()),
                ..Report::default()
            });
            let _ = this.update_in(cx, |w, _, cx| {
                w.running = false;
                w.report = Some(rep);
                cx.notify();
            });
        })
        .detach();
    }
}
