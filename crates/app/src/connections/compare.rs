//! "Compare structure" from the object tree: reads the columns of two schemas
//! (each may be on its own connection), compares them with
//! `locus_core::connection::schema_diff` and shows the report in a dialog.
//! Read-only: it only runs the catalog reads the ER diagram uses.
use crate::shell::scale::*;
use crate::shell::*;
use locus_core::connection::schema_diff::{self, Line, LineKind};
use locus_core::connection::store::SavedConnection;

const LOG: locus_log::Logger = locus_log::scoped!("catalog");

/// What reading one side needs, taken on the UI thread.
struct Side {
    conn: SavedConnection,
    schema: String,
    password: String,
    slot: locus_core::connection::pool::Slot,
    ro: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

/// The open driver of the side's connection, connecting first when none is.
async fn driver_of(
    s: &Side,
    rt: &tokio::runtime::Handle,
) -> Result<Arc<locus_core::connection::driver::DriverHandle>, DbError> {
    let mut g = s.slot.lock().await;
    if let Some(d) = g.as_ref() {
        return Ok(d.clone());
    }
    let d = locus_core::connection::driver::DriverHandle::connect(
        rt,
        &s.conn,
        s.password.clone(),
        s.ro.clone(),
    )
    .await?;
    let d = Arc::new(d);
    *g = Some(d.clone());
    Ok(d)
}

/// The side's tables with their columns, and whether the read was cut short.
async fn read_side(
    s: &Side,
    rt: &tokio::runtime::Handle,
) -> Result<locus_core::connection::db::SchemaColumns, String> {
    use locus_core::connection::db::Driver as _;
    let fail = |e: DbError| {
        locus_log::warn!(
            LOG => "compare read failed conn={} kind={:?} code={:?}",
            s.conn.id,
            e.kind,
            e.code
        );
        t!(
            "schema_compare.failed",
            conn = s.conn.name.clone(),
            msg = format!(
                "{}: {}",
                locus_core::query::status::error_title(e.kind),
                e.message
            )
        )
        .into_owned()
    };
    let d = driver_of(s, rt).await.map_err(fail)?;
    let Some(cat) = d.catalog() else {
        return Err(t!(
            "schema_compare.failed",
            conn = s.conn.name.clone(),
            msg = t!("objects.not_available").into_owned()
        )
        .into_owned());
    };
    locus_core::connection::db::read_schema_columns(cat, &s.schema)
        .await
        .map_err(fail)
}

impl Locus {
    fn compare_side(&mut self, (id, schema): (String, String)) -> Option<Side> {
        let conn = self.conns.iter().find(|c| c.id == id).cloned()?;
        let password = self.store.password(&id).ok().flatten().unwrap_or_default();
        Some(Side {
            conn,
            schema,
            password,
            slot: self.pool.slot(&id),
            ro: self.pool.ro_flag(&id),
        })
    }

    /// "Compare structure with …": reads both schemas side by side, then opens the report.
    pub(crate) fn compare_schemas(
        &mut self,
        a: (String, String),
        b: (String, String),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(sa), Some(sb)) = (self.compare_side(a), self.compare_side(b)) else {
            crate::shell::toast::show(t!("error.no_connection").to_string(), cx);
            return;
        };
        crate::shell::toast::show(t!("schema_compare.reading").to_string(), cx);
        let rt = self.pool.rt().clone();
        let heads = [
            t!(
                "schema_compare.side_a",
                conn = sa.conn.name,
                schema = sa.schema
            )
            .into_owned(),
            t!(
                "schema_compare.side_b",
                conn = sb.conn.name,
                schema = sb.schema
            )
            .into_owned(),
        ];
        // The tokio runtime drives the sockets; the UI executor only awaits the join handle.
        let task = rt.clone().spawn(async move {
            let (ra, rb) = tokio::join!(read_side(&sa, &rt), read_side(&sb, &rt));
            let (ca, cb) = (ra?, rb?);
            let diff = schema_diff::compare(&ca.tables, &cb.tables);
            Ok::<_, String>(diff.report(ca.truncated || cb.truncated))
        });
        cx.spawn_in(window, async move |this, cx| {
            let res = task.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = this.update_in(cx, |_, window, cx| match res {
                Ok(lines) => open_report(heads, lines, window, cx),
                Err(msg) => crate::shell::toast::show(msg, cx),
            });
        })
        .detach();
    }
}

fn line_color(kind: LineKind, t: &crate::shell::theme::Tokens) -> Hsla {
    match kind {
        LineKind::Heading | LineKind::Table => t.tx,
        LineKind::OnlyA => t.red_text,
        LineKind::OnlyB => t.grn_text,
        LineKind::Changed => t.yel_text,
        LineKind::Note => t.tx3,
    }
}

fn open_report(heads: [String; 2], lines: Vec<Line>, window: &mut Window, cx: &mut App) {
    let text = format!(
        "{}\n{}\n\n{}",
        heads[0],
        heads[1],
        schema_diff::report_text(&lines)
    );
    window.open_pop_dialog(cx, move |dialog, _, cx| {
        let t = crate::shell::theme::tokens(cx);
        let text = text.clone();
        let sides = v_flex()
            .gap(px(2.))
            .text_size(text_rem(TX_BASE))
            .text_color(t.tx2)
            .children(heads.iter().map(|h| div().child(h.clone())));
        let report = v_flex()
            .id("schema-compare")
            .max_h(px(420.))
            .overflow_y_scroll()
            .px(px(S5))
            .py(px(S4))
            .rounded(px(R_MD))
            .border_1()
            .border_color(t.ln)
            .bg(t.hv)
            .text_size(crate::shell::scale::text_rem(crate::shell::scale::TX_MONO))
            .children(lines.iter().map(|l| {
                let row = div()
                    .pl(px(16. * l.indent as f32))
                    .text_color(line_color(l.kind, t))
                    .whitespace_normal()
                    .child(l.text.clone());
                match l.kind {
                    LineKind::Heading => row.mt(px(S4)).font_weight(FontWeight::SEMIBOLD),
                    LineKind::Table => row.font_weight(FontWeight::MEDIUM),
                    _ => row,
                }
            }));
        let buttons = h_flex()
            .gap(px(S4))
            .items_center()
            .child(div().flex_1())
            .child(
                btn::secondary("cmp-copy")
                    .icon(crate::shell::icons::icon("copy"))
                    .label(t!("schema_compare.copy").to_string())
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                        crate::shell::toast::show(t!("schema_compare.copied").to_string(), cx);
                    }),
            )
            .child(
                btn::primary("cmp-close")
                    .label(t!("schema_compare.close").to_string())
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            );
        dialog
            .title(t!("schema_compare.title").to_string())
            .w(px(W_DLG_L))
            .child(
                v_flex()
                    .gap(px(S5))
                    .child(sides)
                    .child(report)
                    .child(buttons),
            )
    });
}
