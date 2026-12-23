//! What the last run produced: result tabs, Messages and row counters.

use crate::query::tab::{Message, ResultTab};

/// Printed texts shown per run; "Copy all" gives the rest.
const SHOWN_NOTICES: usize = 1000;
/// Printed texts kept per run, and their bytes: a loop can print without end.
const MAX_NOTICES: usize = 100_000;
const MAX_NOTICE_BYTES: usize = 16 * 1024 * 1024;
/// Bytes kept of one printed text (Oracle's longest line is 32,767).
const MAX_NOTICE_LEN: usize = 32 * 1024;

#[derive(Default)]
pub struct RunOutput {
    pub results: Vec<ResultTab>,
    pub messages: Vec<Message>,
    /// `@echo` lines of the run, shown first in Messages.
    pub echoes: Vec<String>,
    /// What the server printed, each with the index of the message it is shown under.
    pub notices: Vec<(usize, String)>,
    pub(crate) notice_bytes: usize,
    /// Printed texts over [`MAX_NOTICES`] or [`MAX_NOTICE_BYTES`], only counted.
    pub notices_dropped: usize,
    /// Index into `results`; `results.len()` = the Messages tab.
    pub active: usize,
    pub(crate) rows_total: u64,
    pub(crate) truncated: Option<u64>,
}

impl RunOutput {
    /// `open`: a result set is still streaming, so its message is not in the list yet.
    /// `before`: the text belongs to the statement after that one.
    pub(crate) fn push_notice(&mut self, mut text: String, before: bool, open: bool) {
        if self.notices.len() >= MAX_NOTICES || self.notice_bytes >= MAX_NOTICE_BYTES {
            self.notices_dropped += 1;
            return;
        }
        if text.len() > MAX_NOTICE_LEN {
            text.truncate(text.floor_char_boundary(MAX_NOTICE_LEN));
            text.push('…');
        }
        self.notice_bytes += text.len();
        let next = self.messages.len() + usize::from(open);
        let at = if before { next } else { next.saturating_sub(1) };
        self.notices.push((at, text));
    }

    /// The printed lines of message `i`, or `None`. The last message also takes those of
    /// a statement that never got its own.
    pub(crate) fn notice_text(&self, i: usize) -> Option<String> {
        let last = i + 1 == self.messages.len();
        let lines: Vec<&str> = self
            .notices
            .iter()
            .take(SHOWN_NOTICES)
            .filter(|(at, _)| *at == i || (last && *at > i))
            .map(|(_, t)| t.as_str())
            .collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    /// Printed texts Messages does not show.
    pub(crate) fn notices_hidden(&self) -> usize {
        self.notices.len().saturating_sub(SHOWN_NOTICES) + self.notices_dropped
    }

    /// Everything printed that was kept, in order.
    pub(crate) fn all_notices(&self) -> String {
        let lines: Vec<&str> = self.notices.iter().map(|(_, t)| t.as_str()).collect();
        lines.join("\n")
    }
}
