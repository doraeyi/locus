//! Key tab: one key, by type. Strings (text / JSON / hex), hashes, lists,
//! sets, sorted sets and streams, each paged: a big key is never loaded whole.
//! Writes go through the Production lock (`Ctx::locked`).
use super::*;
use locus_core::redis::redis::{self as core, ValueView};
use locus_core::redis::redis_edit as core_edit;
use locus_core::redis::types::{KeyMeta, StreamEntry};

/// Rows per page of lists and sorted sets; hash / set / stream scans use it as the batch size.
const PAGE: u64 = 100;
/// Most rows kept for cursor-scanned types.
const MAX_ROWS: usize = 5_000;
/// Largest string fetched for display.
const STR_MAX: usize = 256 * 1024;
const ROW: f32 = 28.;

/// [`ROW`], more for a grid font that needs it.
fn row_h(cx: &App) -> f32 {
    (crate::shell::theme::grid_size(cx) * 1.5 + 6.)
        .round()
        .max(ROW)
}
const MAX_LINES: usize = 4_000;

#[derive(Clone, Copy, PartialEq, Eq)]
enum StrMode {
    Auto,
    Raw,
    Hex,
}

enum Payload {
    Nothing,
    Str(Vec<u8>),
    Hash(u64, Vec<(Vec<u8>, Vec<u8>)>),
    List(Vec<Vec<u8>>),
    Set(u64, Vec<Vec<u8>>),
    Zset(Vec<(Vec<u8>, f64)>),
    Stream(Vec<StreamEntry>),
}

enum Body {
    Loading,
    Missing,
    Str {
        raw: Vec<u8>,
        lines: Vec<SharedString>,
    },
    Hash {
        rows: Vec<(Vec<u8>, Vec<u8>)>,
        cursor: u64,
        done: bool,
    },
    List {
        rows: Vec<Vec<u8>>,
    },
    Set {
        rows: Vec<Vec<u8>>,
        cursor: u64,
        done: bool,
    },
    Zset {
        rows: Vec<(Vec<u8>, f64)>,
    },
    Stream {
        rows: Vec<StreamEntry>,
        done: bool,
    },
    Other,
}

/// The cell being edited in place (hash / list / zset / set rows).
struct CellEditor {
    ix: usize,
    /// 0 = first column (hash field, zset score), 1 = second (value, member).
    col: u8,
    input: Entity<InputState>,
    orig: String,
    _sub: Subscription,
}

/// The inline editor of a string value: the text as loaded (`base`) decides Save / Revert.
struct StrEditor {
    state: Entity<TextareaState>,
    base: String,
    _sub: Subscription,
}

pub struct KeyView {
    ctx: Ctx,
    key: String,
    meta: Option<KeyMeta>,
    body: Body,
    mode: StrMode,
    page: u64,
    mem: Option<u64>,
    structural: bool,
    deleted: bool,
    error: Option<String>,
    scroll: UniformListScrollHandle,
    focus: FocusHandle,
    gen_: u64,
    task: Option<Task<()>>,
    cell: Option<CellEditor>,
    /// The cell F2 edits: (row, column).
    sel: Option<(usize, u8)>,
    text: Option<StrEditor>,
}

impl EventEmitter<RedisEvent> for KeyView {}

fn lines_of(text: &str) -> Vec<SharedString> {
    text.lines()
        .take(MAX_LINES)
        .map(|l| {
            SharedString::from(if l.chars().count() > 4000 {
                l.chars().take(4000).collect::<String>()
            } else {
                l.to_string()
            })
        })
        .collect()
}

impl KeyView {
    pub fn new(ctx: Ctx, key: String, cx: &mut Context<Self>) -> Self {
        let mut me = Self {
            ctx,
            key,
            mem: None,
            structural: false,
            deleted: false,
            meta: None,
            body: Body::Loading,
            mode: StrMode::Auto,
            page: 0,
            error: None,
            scroll: UniformListScrollHandle::new(),
            focus: cx.focus_handle(),
            gen_: 0,
            task: None,
            cell: None,
            sel: None,
            text: None,
        };
        me.load(cx);
        me
    }

    /// The text of a string value in a display mode.
    fn str_text(raw: &[u8], mode: StrMode) -> String {
        match mode {
            StrMode::Auto => match core::value_view(raw) {
                ValueView::Text(s) | ValueView::Json(s) | ValueView::Hex(s) => s,
            },
            StrMode::Raw => String::from_utf8_lossy(raw).into_owned(),
            StrMode::Hex => core::hex_dump(raw),
        }
    }

    fn set_str(raw: Vec<u8>, mode: StrMode) -> Body {
        Body::Str {
            lines: lines_of(&Self::str_text(&raw, mode)),
            raw,
        }
    }

    /// True while the string editor holds text that is not saved.
    pub fn is_dirty(&self, cx: &App) -> bool {
        self.text
            .as_ref()
            .is_some_and(|e| e.state.read(cx).value().as_ref() != e.base)
    }

    pub fn key_name(&self) -> &str {
        &self.key
    }

    /// The string editor exists while the loaded value is whole, valid UTF-8 and not in Hex mode.
    fn str_editable(&self) -> bool {
        let Body::Str { raw, .. } = &self.body else {
            return false;
        };
        let is_json = self.meta.as_ref().is_some_and(|m| m.ty == "ReJSON-RL");
        let total = self.meta.as_ref().map_or(0, |m| m.len);
        let whole = is_json || raw.len() as u64 == total;
        self.mode != StrMode::Hex && whole && std::str::from_utf8(raw).is_ok()
    }

    /// Creates the editor of a string value on first render after a load (it needs a window).
    fn ensure_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.text.is_some() || !self.str_editable() {
            return;
        }
        let Body::Str { raw, .. } = &self.body else {
            return;
        };
        let shown = Self::str_text(raw, self.mode);
        let state = cx.new(|cx| TextareaState::new(window, cx).default_value(shown));
        // What the field reports is the baseline (it may normalise line endings).
        let base = state.read(cx).value().to_string();
        let sub = cx.subscribe(&state, |_, _, ev: &InputEvent, cx| {
            if let InputEvent::Change = ev {
                cx.notify();
            }
        });
        self.text = Some(StrEditor {
            state,
            base,
            _sub: sub,
        });
    }

    fn revert_string(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(e) = &self.text {
            let base = e.base.clone();
            e.state.update(cx, |s, cx| s.set_value(base, window, cx));
            cx.notify();
        }
    }

    fn save_string(&mut self, cx: &mut Context<Self>) {
        let Some(e) = &self.text else { return };
        let value = e.state.read(cx).value().to_string();
        if value == e.base || !self.guard(cx) {
            return;
        }
        let key = self.key.clone().into_bytes();
        if self.meta.as_ref().is_some_and(|m| m.ty == "ReJSON-RL") {
            if serde_json::from_str::<serde_json::Value>(&value).is_err() {
                crate::shell::toast::show(t!("redis.json_invalid").to_string(), cx);
                return;
            }
            let cmd = vec![b"JSON.SET".to_vec(), key, b"$".to_vec(), value.into_bytes()];
            return self.write(vec![cmd], cx);
        }
        let ttl = self.meta.as_ref().and_then(|m| m.ttl_ms);
        let version = health(&self.ctx.conn_id).and_then(|h| h.version);
        let keepttl = locus_core::redis::redis_edit::supports_keepttl(version.as_deref());
        let plan =
            locus_core::redis::redis_edit::plan_set_string(&key, value.as_bytes(), ttl, keepttl);
        self.write_plan(plan, cx);
    }

    /// Reads meta and the current page of the value in one round of commands.
    pub fn load(&mut self, cx: &mut Context<Self>) {
        self.gen_ += 1;
        let (g, key, page) = (self.gen_, self.key.clone(), self.page);
        self.error = None;
        self.task = Some(run(
            cx,
            &self.ctx,
            move |d| async move {
                let meta = d.key_meta(&key).await?;
                let mem = d.memory_usage(&key).await;
                let payload = match meta.ty.as_str() {
                    "string" => Payload::Str(d.get_prefix(&key, STR_MAX).await?),
                    "hash" => {
                        let (c, r) = d.hscan(&key, 0, PAGE as usize).await?;
                        Payload::Hash(c, r)
                    }
                    "list" => Payload::List(d.lrange(&key, page * PAGE, PAGE).await?),
                    "set" => {
                        let (c, r) = d.sscan(&key, 0, PAGE as usize).await?;
                        Payload::Set(c, r)
                    }
                    "zset" => Payload::Zset(d.zrange(&key, page * PAGE, PAGE).await?),
                    "stream" => Payload::Stream(d.xrange(&key, "-", PAGE).await?),
                    // RedisJSON module type: JSON.GET returns `[value]` for the `$` path.
                    "ReJSON-RL" => Payload::Str(unwrap_json(
                        &d.cmd(&["JSON.GET", key.as_str(), "$"]).await?.bytes(),
                    )),
                    _ => Payload::Nothing,
                };
                Ok((meta, mem, payload))
            },
            move |this: &mut Self, r, cx| {
                if this.gen_ != g {
                    return;
                }
                match r {
                    Ok((meta, mem, p)) => {
                        let mode = this.mode;
                        this.mem = mem;
                        this.body = match (meta.ty.as_str(), p) {
                            ("none", _) => Body::Missing,
                            (_, Payload::Str(raw)) => Self::set_str(raw, mode),
                            (_, Payload::Hash(c, rows)) => Body::Hash {
                                rows,
                                cursor: c,
                                done: c == 0,
                            },
                            (_, Payload::List(rows)) => Body::List { rows },
                            (_, Payload::Set(c, rows)) => Body::Set {
                                rows,
                                cursor: c,
                                done: c == 0,
                            },
                            (_, Payload::Zset(rows)) => Body::Zset { rows },
                            (_, Payload::Stream(rows)) => Body::Stream {
                                done: (rows.len() as u64) < PAGE,
                                rows,
                            },
                            _ => Body::Other,
                        };
                        this.meta = Some(meta);
                        this.text = None;
                        this.cell = None;
                    }
                    Err(e) => {
                        this.body = Body::Other;
                        this.error = Some(e);
                    }
                }
                cx.notify();
            },
        ));
        cx.notify();
    }

    /// The refresh button: reloading would drop an unsaved string.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.is_dirty(cx) {
            return crate::shell::toast::show(t!("redis2.unsaved_first").to_string(), cx);
        }
        self.load(cx);
    }

    /// Next batch of a cursor-scanned type (hash, set) or stream range.
    fn load_more(&mut self, cx: &mut Context<Self>) {
        let (g, key) = (self.gen_, self.key.clone());
        match &self.body {
            Body::Hash {
                cursor,
                done: false,
                ..
            } => {
                let c = *cursor;
                self.task = Some(run(
                    cx,
                    &self.ctx,
                    move |d| async move { d.hscan(&key, c, PAGE as usize).await },
                    move |this: &mut Self, r, cx| {
                        if this.gen_ == g {
                            match (r, &mut this.body) {
                                (Ok((c, more)), Body::Hash { rows, cursor, done }) => {
                                    rows.extend(more);
                                    (*cursor, *done) = (c, c == 0 || rows.len() >= MAX_ROWS);
                                }
                                (Err(e), _) => this.error = Some(e),
                                _ => {}
                            }
                            cx.notify();
                        }
                    },
                ));
            }
            Body::Set {
                cursor,
                done: false,
                ..
            } => {
                let c = *cursor;
                self.task = Some(run(
                    cx,
                    &self.ctx,
                    move |d| async move { d.sscan(&key, c, PAGE as usize).await },
                    move |this: &mut Self, r, cx| {
                        if this.gen_ == g {
                            match (r, &mut this.body) {
                                (Ok((c, more)), Body::Set { rows, cursor, done }) => {
                                    rows.extend(more);
                                    (*cursor, *done) = (c, c == 0 || rows.len() >= MAX_ROWS);
                                }
                                (Err(e), _) => this.error = Some(e),
                                _ => {}
                            }
                            cx.notify();
                        }
                    },
                ));
            }
            Body::Stream { rows, done: false } => {
                let from = rows
                    .last()
                    .map(|e| format!("({}", e.id))
                    .unwrap_or_else(|| "-".into());
                self.task = Some(run(
                    cx,
                    &self.ctx,
                    move |d| async move { d.xrange(&key, &from, PAGE).await },
                    move |this: &mut Self, r, cx| {
                        if this.gen_ == g {
                            match (r, &mut this.body) {
                                (Ok(more), Body::Stream { rows, done }) => {
                                    *done = (more.len() as u64) < PAGE
                                        || rows.len() + more.len() >= MAX_ROWS;
                                    rows.extend(more);
                                }
                                (Err(e), _) => this.error = Some(e),
                                _ => {}
                            }
                            cx.notify();
                        }
                    },
                ));
            }
            _ => {}
        }
    }

    fn goto_page(&mut self, page: u64, cx: &mut Context<Self>) {
        self.page = page;
        self.load(cx);
    }

    /// The grid's value viewer (JSON tree, hex) for the loaded string.
    fn open_viewer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Body::Str { raw, .. } = &self.body else {
            return;
        };
        let text = String::from_utf8_lossy(raw).into_owned();
        let bytes = std::str::from_utf8(raw).is_err().then(|| raw.clone());
        crate::viewer::open(
            crate::viewer::ViewerInput {
                title: self.key.clone(),
                is_null: false,
                bytes,
                text,
                type_name: String::new(),
            },
            window,
            cx,
        );
    }

    fn set_mode(&mut self, mode: StrMode, cx: &mut Context<Self>) {
        if mode != self.mode && self.is_dirty(cx) {
            return crate::shell::toast::show(t!("redis2.unsaved_first").to_string(), cx);
        }
        self.mode = mode;
        self.text = None;
        if let Body::Str { raw, .. } = &self.body {
            self.body = Self::set_str(raw.clone(), mode);
        }
        cx.notify();
    }
}

mod ops;
mod render;

fn unwrap_json(reply: &[u8]) -> Vec<u8> {
    let pretty =
        |v: &serde_json::Value| serde_json::to_string_pretty(v).map(String::into_bytes).ok();
    match serde_json::from_slice::<serde_json::Value>(reply) {
        Ok(serde_json::Value::Array(mut a)) if a.len() == 1 => pretty(&a.remove(0)),
        Ok(v) => pretty(&v),
        Err(_) => None,
    }
    .unwrap_or_else(|| reply.to_vec())
}
