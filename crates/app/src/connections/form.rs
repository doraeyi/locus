//! Add / edit a saved connection. A wide form: database engines on the left;
//! a pasted URL that fills the fields; General / TLS / Appearance pages on the
//! right; Test connection on the left of the footer, Cancel / Save on the
//! right. The form is an entity shown inside a component `Dialog` and reports
//! what happened through `ConnFormEvent`.

mod render;
mod views;

use crate::shell::scale::*;
use crate::shell::seg::{SegItem, seg_fill_panel};
use gpui_kit::component::StyledExt as _;
use gpui_kit::component::color_picker::{ColorPicker, ColorPickerEvent, ColorPickerState};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::radio::{Radio, RadioGroup};
use gpui_kit::component::{ActiveTheme as _, Icon, IconName, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use locus_core::connection::engine::{self, DatabaseField};
use locus_core::connection::store::{DbKind, SavedConnection, Tls, new_id, parse_url};
use rust_i18n::t;
use std::rc::Rc;

pub enum ConnFormEvent {
    /// Saved connection plus a new password (`None` = keep the stored one).
    Saved(SavedConnection, Option<String>),
    #[allow(dead_code)]
    Deleted(String),
    Cancelled,
    /// Add a connection that already exists (another Space) to this Space.
    UseExisting(String),
    /// Test these settings (password `None` = use the stored one).
    Test(SavedConnection, Option<String>),
}

enum TestState {
    Running,
    Ok(String),
    Failed(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    General,
    Ssh,
    Tls,
    Appearance,
    /// MCP access of this connection.
    Mcp,
}

/// Accent palette for connections (#rrggbb).
pub const CONN_COLORS: &[&str] = &[
    "#3b82f6", "#06b6d4", "#14b8a6", "#10b981", "#84cc16", "#f59e0b", "#f97316", "#ef4444",
    "#ec4899", "#a855f7", "#8b5cf6", "#64748b",
];

/// Icons a connection can use instead of its initials (component icon set).
pub const CONN_ICONS: &[(&str, IconName)] = &[
    ("drive", IconName::HardDrive),
    ("folder", IconName::Folder),
    ("globe", IconName::Globe),
    ("network", IconName::Network),
    ("building", IconName::Building2),
    ("cpu", IconName::Cpu),
    ("inbox", IconName::Inbox),
    ("dashboard", IconName::LayoutDashboard),
    ("terminal", IconName::SquareTerminal),
    ("book", IconName::BookOpen),
    ("bot", IconName::Bot),
    ("user", IconName::User),
    ("star", IconName::Star),
    ("heart", IconName::Heart),
    ("bell", IconName::Bell),
    ("calendar", IconName::Calendar),
    ("map", IconName::Map),
    ("palette", IconName::Palette),
    ("moon", IconName::Moon),
    ("sun", IconName::Sun),
    ("search", IconName::Search),
    ("settings", IconName::Settings),
    ("file", IconName::FileText),
    ("memory", IconName::MemoryStick),
];

/// Database engine logos a connection can use too (`assets/db/`): the key `connections.json`
/// stores is the logo's name, next to the [`CONN_ICONS`] keys.
pub const CONN_DB_ICONS: &[&str] = &["mysql", "mariadb", "postgresql", "sqlite", "redis"];

pub fn conn_icon(name: &Option<String>) -> Option<Icon> {
    let n = name.as_deref()?;
    if let Some(db) = CONN_DB_ICONS.iter().find(|k| **k == n) {
        return Some(crate::shell::icons::db_logo_icon(db));
    }
    CONN_ICONS
        .iter()
        .find(|(k, _)| *k == n)
        .map(|(_, i)| Icon::new(i.clone()))
}

/// `#rrggbb` -> colour.
pub fn parse_hex(s: &str) -> Option<Hsla> {
    let h = s.trim().strip_prefix('#')?;
    if h.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(h, 16).ok()?;
    Some(Hsla::from(rgb(v)))
}

pub fn to_hex(c: Hsla) -> String {
    let r = Rgba::from(c);
    let b = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", b(r.r), b(r.g), b(r.b))
}

pub struct ConnForm {
    editing: Option<SavedConnection>,
    has_password: bool,
    url: Entity<InputState>,
    name: Entity<InputState>,
    host: Entity<InputState>,
    port: Entity<InputState>,
    user: Entity<InputState>,
    password: Entity<InputState>,
    database: Entity<InputState>,
    icon_search: Entity<InputState>,
    /// Connections of other Spaces that this one can reuse (new-connection dialog only).
    pub existing: Vec<SavedConnection>,
    picker: Entity<ColorPickerState>,
    tls: Tls,
    allow_legacy_certs: bool,
    kind: DbKind,
    env: locus_core::connection::store::Env,
    /// MCP access; `None` = the default of `env`.
    mcp: Option<locus_core::connection::store::McpAccess>,
    read_only: bool,
    color: Option<String>,
    icon: Option<String>,
    page: Page,
    error: Option<String>,
    url_note: Option<String>,
    rt: tokio::runtime::Handle,
    test: Option<TestState>,
    _test_task: Option<Task<()>>,
    pub(super) ssh: super::ssh::SshForm,
    /// Set when the test stopped at an unknown SSH host key: (host, port) to trust.
    trust: Option<(String, u16)>,
    _subs: Vec<Subscription>,
}

impl EventEmitter<ConnFormEvent> for ConnForm {}

impl ConnForm {
    pub fn new(
        editing: Option<SavedConnection>,
        has_password: bool,
        rt: tokio::runtime::Handle,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let e = editing.as_ref();
        let kind = e.map(|c| c.kind).unwrap_or_default();
        let mut input = |v: String| cx.new(|cx| InputState::new(window, cx).default_value(v));
        let name = input(e.map(|c| c.name.clone()).unwrap_or_default());
        let host = input(
            e.map(|c| c.host.clone())
                .unwrap_or_else(|| "127.0.0.1".into()),
        );
        let port = input(
            e.map(|c| c.port.to_string())
                .unwrap_or_else(|| kind.default_port().to_string()),
        );
        let user = input(e.map(|c| c.user.clone()).unwrap_or_default());
        let database = input(e.and_then(|c| c.database.clone()).unwrap_or_default());
        let password = cx.new(|cx| InputState::new(window, cx).masked(true));
        let url = cx.new(|cx| {
            InputState::new(window, cx).placeholder(t!("conn.url_placeholder").to_string())
        });
        let icon_search = cx
            .new(|cx| InputState::new(window, cx).placeholder(t!("conn.icon_search").to_string()));
        let color = e.and_then(|c| c.color.clone());
        let picker = cx.new(|cx| {
            let s = ColorPickerState::new(window, cx);
            match color.as_deref().and_then(parse_hex) {
                Some(c) => s.default_value(c),
                None => s,
            }
        });
        let mut subs = Vec::new();
        subs.push(cx.subscribe_in(
            &url,
            window,
            |this: &mut Self, url, ev: &InputEvent, window, cx| {
                if let InputEvent::Change = ev {
                    let text = url.read(cx).value().to_string();
                    this.apply_url(&text, window, cx);
                }
            },
        ));
        subs.push(
            cx.subscribe(&picker, |this: &mut Self, _, ev: &ColorPickerEvent, cx| {
                let ColorPickerEvent::Change(c) = ev;
                if let Some(c) = c {
                    this.color = Some(to_hex(*c));
                    cx.notify();
                }
            }),
        );
        subs.push(
            cx.subscribe(&icon_search, |_: &mut Self, _, _: &InputEvent, cx| {
                cx.notify()
            }),
        );
        for inp in [&name, &host, &port, &user] {
            subs.push(cx.subscribe(inp, |_: &mut Self, _, _: &InputEvent, cx| cx.notify()));
        }
        Self {
            tls: e.map(|c| c.tls).unwrap_or_default(),
            allow_legacy_certs: e.is_some_and(|c| c.allow_legacy_certs),
            icon: e.and_then(|c| c.icon.clone()),
            editing: editing.clone(),
            has_password,
            url,
            name,
            host,
            port,
            user,
            password,
            database,
            icon_search,
            existing: Vec::new(),
            picker,
            kind,
            env: e.map(|c| c.env).unwrap_or_default(),
            mcp: e.and_then(|c| c.mcp),
            read_only: e.is_some_and(|c| c.read_only),
            color,
            page: Page::General,
            error: None,
            url_note: None,
            rt,
            test: None,
            _test_task: None,
            ssh: super::ssh::SshForm::new(editing.as_ref(), window, cx),
            trust: None,
            _subs: subs,
        }
    }

    pub fn is_edit(&self) -> bool {
        self.editing.is_some()
    }

    pub fn first_focus(&self, cx: &App) -> FocusHandle {
        self.name.read(cx).focus_handle(cx)
    }

    /// A pasted URL fills engine, host, port, user, password and database.
    pub fn apply_url(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if text.trim().is_empty() {
            self.url_note = None;
            cx.notify();
            return;
        }
        let Some((c, pw)) = parse_url(text) else {
            self.url_note = Some(t!("conn.url_invalid").into_owned());
            cx.notify();
            return;
        };
        self.set_kind(c.kind, window, cx);
        let set =
            |s: &Entity<InputState>, v: String, window: &mut Window, cx: &mut Context<Self>| {
                s.update(cx, |s, cx| s.set_value(v, window, cx))
            };
        if engine::spec(c.kind).uses_file_path {
            // Only the file path: host, user and password stay untouched.
            set(
                &self.database,
                c.database.clone().unwrap_or_default(),
                window,
                cx,
            );
            if self.name.read(cx).value().trim().is_empty() {
                set(&self.name, c.name.clone(), window, cx);
            }
            self.url_note = Some(t!("conn.url_filled").into_owned());
            cx.notify();
            return;
        }
        set(&self.host, c.host.clone(), window, cx);
        set(&self.port, c.port.to_string(), window, cx);
        set(&self.user, c.user.clone(), window, cx);
        set(
            &self.database,
            c.database.clone().unwrap_or_default(),
            window,
            cx,
        );
        if !pw.is_empty() {
            set(&self.password, pw, window, cx);
        }
        if self.name.read(cx).value().trim().is_empty() {
            let n = match &c.database {
                Some(db) => format!("{} · {}", c.host, db),
                None => c.host.clone(),
            };
            set(&self.name, n, window, cx);
        }
        self.url_note = Some(t!("conn.url_filled").into_owned());
        cx.notify();
    }

    pub fn set_kind(&mut self, new: DbKind, window: &mut Window, cx: &mut Context<Self>) {
        if new == self.kind {
            return;
        }
        // Keep a port the user typed; replace the previous engine's default.
        let cur = self.port.read(cx).value().to_string();
        if cur.is_empty() || cur == self.kind.default_port().to_string() {
            self.port.update(cx, |s, cx| {
                s.set_value(new.default_port().to_string(), window, cx)
            });
        }
        let spec = engine::spec(new);
        if !spec.enables_tls_on_selection {
            self.tls = Tls::Disabled;
        }
        if !spec.supports_ssh && self.page == Page::Ssh {
            self.page = Page::General;
        }
        if !spec.supports_tls && self.page == Page::Tls {
            self.page = Page::General;
        }
        if !spec.supports_mcp && self.page == Page::Mcp {
            self.page = Page::General;
        }
        self.kind = new;
        cx.notify();
    }

    /// Native file picker for an existing database file.
    fn browse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(t!("sqlite.browse_prompt").to_string().into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = rx.await else {
                return;
            };
            let Some(p) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| this.set_file(&p, window, cx));
        })
        .detach();
    }

    /// Native save dialog, then an empty database file is created there.
    fn new_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = locus_paths::documents_dir();
        let rx = cx.prompt_for_new_path(&dir, Some("database.db"));
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(p))) = rx.await else { return };
            let _ = this.update_in(cx, |this, window, cx| {
                match locus_core::connection::driver::create_sqlite_file(&p) {
                    Ok(()) => this.set_file(&p, window, cx),
                    Err(e) => {
                        this.set_error(t!("sqlite.err_create", msg = e.message).into_owned(), cx)
                    }
                }
            });
        })
        .detach();
    }

    fn set_file(&mut self, p: &std::path::Path, window: &mut Window, cx: &mut Context<Self>) {
        let path = p.to_string_lossy().into_owned();
        self.database
            .update(cx, |s, cx| s.set_value(path, window, cx));
        if self.name.read(cx).value().trim().is_empty() {
            let n = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            self.name.update(cx, |s, cx| s.set_value(n, window, cx));
        }
        self.error = None;
        cx.notify();
    }

    pub(crate) fn save(&mut self, cx: &mut Context<Self>) {
        if let Some((c, pw)) = self.collect(cx) {
            cx.emit(ConnFormEvent::Saved(c, pw));
        }
    }

    fn test(&mut self, cx: &mut Context<Self>) {
        if let Some((c, pw)) = self.collect(cx) {
            cx.emit(ConnFormEvent::Test(c, pw));
        }
    }

    /// Connects with `c`, runs `SELECT VERSION()`, and shows the result.
    pub fn run_test(
        &mut self,
        c: SavedConnection,
        password: Result<String, String>,
        cx: &mut Context<Self>,
    ) {
        let password = match password {
            Ok(p) => p,
            Err(e) => {
                self.test = Some(TestState::Failed(e));
                cx.notify();
                return;
            }
        };
        self.test = Some(TestState::Running);
        self.trust = None;
        let ssh_target = c.ssh.as_ref().map(|s| (s.host.clone(), s.port));
        let rt = self.rt.clone();
        if engine::spec(c.kind).database_field == DatabaseField::RedisIndex {
            let (rt2, cfg) = (
                rt.clone(),
                locus_core::redis::redis::config(&c, password.clone()),
            );
            self._test_task = Some(cx.spawn(async move |this, cx| {
                let t0 = std::time::Instant::now();
                let res = crate::redis::test_connection(rt2, cfg).await;
                let ms = t0.elapsed();
                let _ = this.update(cx, |f, cx| {
                    f.test = Some(match res {
                        Ok(v) => TestState::Ok(
                            t!(
                                "conn.test_ok",
                                version = format!("Redis {v}"),
                                time = locus_core::util::fmt::duration(ms)
                            )
                            .into_owned(),
                        ),
                        Err(e) => TestState::Failed(e),
                    });
                    cx.notify();
                });
            }));
            cx.notify();
            return;
        }
        let t0 = std::time::Instant::now();
        let fut = locus_core::connection::driver::DriverHandle::connect(
            &rt,
            &c,
            password,
            Default::default(),
        );
        self._test_task = Some(cx.spawn(async move |this, cx| {
            let res = match fut.await {
                Err(e) => Err(e),
                Ok(d) => {
                    use locus_core::connection::db::Driver as _;
                    let version_sql = engine::spec(c.kind).version_query;
                    let mut h = d.query(version_sql.into(), Default::default());
                    let mut version = String::new();
                    let mut err = None;
                    while let Some(ev) = h.next().await {
                        match ev {
                            locus_core::connection::db::QueryEvent::Batch(b) if b.rows() > 0 => {
                                if let locus_core::connection::db::Cell::Text(v) = b.cell(0, 0) {
                                    // @@VERSION is several lines; the first one names the release.
                                    version =
                                        v.lines().next().unwrap_or_default().trim().to_string();
                                }
                            }
                            locus_core::connection::db::QueryEvent::Finished(
                                locus_core::connection::db::Outcome::Failed(e),
                            ) => err = Some(e),
                            _ => {}
                        }
                    }
                    // Keep the driver alive until the query is done, then close it.
                    drop(d);
                    match err {
                        Some(e) => Err(e),
                        None => Ok(version),
                    }
                }
            };
            let ms = t0.elapsed();
            let _ = this.update(cx, |f, cx| {
                f.test = Some(match res {
                    Ok(v) => TestState::Ok(
                        t!(
                            "conn.test_ok",
                            version = v,
                            time = locus_core::util::fmt::duration(ms)
                        )
                        .into_owned(),
                    ),
                    Err(e) => {
                        if e.code == Some(locus_core::connection::tunnel::CODE_HOST_UNKNOWN) {
                            f.trust = ssh_target.clone();
                        }
                        let detail = match e.code {
                            Some(code) if code > -9000 => format!("[{code}] {}", e.message),
                            _ => e.message.clone(),
                        };
                        TestState::Failed(format!(
                            "{}: {detail}",
                            locus_core::query::status::error_title(e.kind)
                        ))
                    }
                });
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn collect(&mut self, cx: &mut Context<Self>) -> Option<(SavedConnection, Option<String>)> {
        let v = |s: &Entity<InputState>, cx: &App| s.read(cx).value().trim().to_string();
        let name = v(&self.name, cx);
        let host = v(&self.host, cx);
        let user = v(&self.user, cx);
        let db = v(&self.database, cx);
        let port: Option<u16> = v(&self.port, cx).parse().ok().filter(|p| *p > 0);
        let spec = engine::spec(self.kind);
        let file_path = spec.uses_file_path;
        self.error = if name.is_empty() {
            Some(t!("conn.err_name").into_owned())
        } else if file_path && db.is_empty() {
            Some(t!("sqlite.err_file").into_owned())
        } else if spec.database_field == DatabaseField::RedisIndex
            && !db.is_empty()
            && db.parse::<u8>().map_or(true, |d| d > 15)
        {
            Some(t!("redis.err_db").into_owned())
        } else if file_path {
            None
        } else if spec.uses_host_port && host.is_empty() {
            Some(t!("conn.err_host").into_owned())
        } else if spec.uses_host_port && port.is_none() {
            Some(t!("conn.err_port").into_owned())
        } else if spec.requires_user && user.is_empty() {
            Some(t!("conn.err_user").into_owned())
        } else {
            None
        };
        if self.error.is_some() {
            self.page = Page::General;
            cx.notify();
            return None;
        }
        let ssh = if !spec.supports_ssh {
            None
        } else {
            match self.ssh.collect(cx) {
                Ok(s) => s,
                Err(e) => {
                    self.error = Some(e);
                    self.page = Page::Ssh;
                    cx.notify();
                    return None;
                }
            }
        };
        let pw = self.password.read(cx).value().to_string();
        // A SQLite file has no password: nothing is typed, nothing is stored.
        let password = if !spec.has_password || (pw.is_empty() && self.has_password) {
            None
        } else {
            Some(pw)
        };
        let c = SavedConnection {
            id: self
                .editing
                .as_ref()
                .map(|c| c.id.clone())
                .unwrap_or_else(new_id),
            name,
            host: if spec.uses_file_path {
                String::new()
            } else {
                host
            },
            port: if spec.uses_file_path {
                0
            } else {
                port.unwrap_or_default()
            },
            user: if spec.has_user { user } else { String::new() },
            database: if spec.database_field == DatabaseField::RedisIndex {
                Some(if db.is_empty() { "0".into() } else { db })
            } else {
                (!db.is_empty()).then_some(db)
            },
            tls: self.tls,
            allow_legacy_certs: engine::spec(self.kind).supports_legacy_certificates
                && self.allow_legacy_certs,
            kind: self.kind,
            color: self.color.clone(),
            icon: self.icon.clone(),
            env: self.env,
            read_only: spec.uses_file_path && self.read_only,
            ssh,
            mcp: self.mcp,
        };
        cx.notify();
        Some((c, password))
    }

    pub fn set_error(&mut self, msg: String, cx: &mut Context<Self>) {
        self.error = Some(msg);
        cx.notify();
    }
}

pub(super) fn conn_input(state: &Entity<InputState>, id: &'static str, cx: &App) -> Input {
    let t = crate::shell::theme::tokens(cx);
    Input::new(state)
        .id(id)
        .h(px(H_CONTROL))
        .px(px(S4))
        .bg(t.hv)
        .border_1()
        .border_color(t.ln2)
        .rounded(px(R_SM))
}

pub(super) fn field(cx: &App, label: String, input: impl IntoElement) -> Div {
    v_flex()
        .gap(px(5.))
        .min_w_0()
        .child(
            div()
                .text_size(px(TX_SM))
                .text_color(crate::shell::theme::tokens(cx).tx2)
                .child(label),
        )
        .child(input)
}

/// Badge for a connection: its icon or initials on its accent colour.
pub fn badge(name: &str, color: Hsla, icon: Option<Icon>, size: f32) -> Div {
    let initial: String = name
        .chars()
        .find(|c| !c.is_whitespace())
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default();
    div()
        .flex_none()
        .size(px(size))
        .rounded(px(R_SM))
        .flex()
        .items_center()
        .justify_center()
        .text_xs()
        .font_semibold()
        .text_color(gpui_kit::white())
        .bg(color)
        .child(match icon {
            Some(i) => i.small().text_color(gpui_kit::white()).into_any_element(),
            None => initial.into_any_element(),
        })
}
