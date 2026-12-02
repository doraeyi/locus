//! Production protection, the app side: which Production connections are
//! unlocked (in memory only), the gate every SQL-sending path goes through,
//! the unlock / blocked / confirm dialogs, the header chip and the bar.
//! The decisions themselves are `locus_core::connection::guard` (pure, unit-tested); the log is
//! `locus_core::connection::audit`.
mod dialogs;
mod gate;
#[cfg(test)]
pub(crate) use gate::TEST_AUDIT;
mod render;

use crate::shell::scale::*;
use crate::shell::seg::{SegItem, seg_fill};
use crate::shell::*;
use gpui_kit::component::Disableable as _;
use locus_core::connection::audit;
use locus_core::connection::guard::{self, Decision, UnlockMode, WriteInfo};
use locus_core::connection::store::{DbKind, Env};
use locus_core::query::types::{Classified, classify, classify_script};
use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Instant;

/// What to do once the gate lets a run through.
pub(crate) type Cont = Rc<dyn Fn(&mut Locus, &mut Window, &mut Context<Locus>)>;

/// One attempt to send SQL on a connection.
#[derive(Clone)]
pub(crate) struct Gated {
    pub tab: Option<Entity<QueryTab>>,
    pub conn: SavedConnection,
    pub classified: Vec<Classified>,
    /// The SQL as the dialogs and the audit log show it.
    pub preview: String,
    pub go: Cont,
}

struct Unlock {
    mode: UnlockMode,
    until: Option<Instant>,
    /// "Next run only": the write was sent; lock again when that run ends.
    spent: bool,
}

#[derive(Default)]
pub(crate) struct ProdState {
    unlocked: HashMap<String, Unlock>,
    ticker: Option<Task<()>>,
    ticker_alive: bool,
    /// The MCP confirmation shown now (its request id).
    pub(crate) mcp_open: Option<u64>,
}

fn alpha(mut c: Hsla, a: f32) -> Hsla {
    c.a = a;
    c
}

fn engine_label(kind: DbKind) -> &'static str {
    locus_core::connection::engine::spec(kind).label
}

fn env_str(env: Env) -> &'static str {
    match env {
        Env::Local => "local",
        Env::Dev => "dev",
        Env::Staging => "staging",
        Env::Team => "team",
        Env::Prod => "prod",
    }
}

/// "DELETE" or "DELETE, UPDATE".
fn keywords_text(i: &WriteInfo) -> String {
    i.keywords.join(", ")
}
