//! UI integration tests of the shell's bars and controls: real views in headless
//! windows (`gpui_kit::test`), real clicks and typing, layout read back from the
//! frame. The shared fixtures (`open`, `locus`, `FallbackText`) are used by other
//! modules' tests too.
use super::*;
use crate::shell::seg::{SegItem, seg, seg_fill};
use gpui_kit::base::TestTextExt as _;
use gpui_kit::base::test_support::{TextSnapshot, texts};
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, DevicePixels, FontId, FontMetrics, FontRun, GlyphId, LineLayout,
    NoopTextSystem, PlatformTextSystem, RenderGlyphParams, TestAppContext, TestDispatcher,
    TextRenderingMode, WindowBounds, WindowOptions,
};
use locus_core::connection::store::{DbKind, Env};
use std::borrow::Cow;
use std::cell::Cell;
use std::rc::Rc;
// `super::*` brings GPUI's `test` macro; plain `#[test]` must stay Rust's.
use std::prelude::v1::test;

// ---- fixtures ------------------------------------------------------------------

/// Like DirectWrite on Windows: a line drawn with the CJK fallback font reports a
/// taller ascent and descent than a Latin-only line. GPUI's own test text system
/// gives every line the same metrics, which would hide the baseline bug.
pub(crate) struct FallbackText(NoopTextSystem);

impl FallbackText {
    pub(crate) fn new() -> Self {
        FallbackText(NoopTextSystem)
    }
}

fn has_wide(s: &str) -> bool {
    s.chars().any(|c| c as u32 >= 0x2E80)
}

impl PlatformTextSystem for FallbackText {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> anyhow::Result<()> {
        self.0.add_fonts(fonts)
    }
    fn all_font_names(&self) -> Vec<String> {
        self.0.all_font_names()
    }
    fn font_id(&self, descriptor: &Font) -> anyhow::Result<FontId> {
        self.0.font_id(descriptor)
    }
    fn font_metrics(&self, font_id: FontId) -> FontMetrics {
        self.0.font_metrics(font_id)
    }
    fn typographic_bounds(
        &self,
        font_id: FontId,
        glyph_id: GlyphId,
    ) -> anyhow::Result<Bounds<f32>> {
        self.0.typographic_bounds(font_id, glyph_id)
    }
    fn advance(&self, font_id: FontId, glyph_id: GlyphId) -> anyhow::Result<Size<f32>> {
        self.0.advance(font_id, glyph_id)
    }
    fn glyph_for_char(&self, font_id: FontId, ch: char) -> Option<GlyphId> {
        self.0.glyph_for_char(font_id, ch)
    }
    fn glyph_raster_bounds(
        &self,
        params: &RenderGlyphParams,
    ) -> anyhow::Result<Bounds<DevicePixels>> {
        self.0.glyph_raster_bounds(params)
    }
    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        raster_bounds: Bounds<DevicePixels>,
    ) -> anyhow::Result<(Size<DevicePixels>, Vec<u8>)> {
        self.0.rasterize_glyph(params, raster_bounds)
    }
    fn layout_line(&self, text: &str, font_size: Pixels, runs: &[FontRun]) -> LineLayout {
        let mut l = self.0.layout_line(text, font_size, runs);
        if has_wide(text) {
            // Microsoft JhengHei-like: about 2 px lower at 13 px than a Latin line.
            l.ascent = font_size * 1.36;
            l.descent = font_size * 0.30;
        }
        l
    }
    fn recommended_rendering_mode(&self, font_id: FontId, font_size: Pixels) -> TextRenderingMode {
        self.0.recommended_rendering_mode(font_id, font_size)
    }
}

/// Runs `f` with a test app whose text system is [`FallbackText`].
pub(crate) fn with_fallback_text(f: impl FnOnce(&mut TestAppContext)) {
    let dispatcher = TestDispatcher::new(0);
    let scheduler = dispatcher.scheduler().clone();
    let mut cx =
        TestAppContext::build_with_text_system(dispatcher, None, Arc::new(FallbackText::new()));
    f(&mut cx);
    cx.update(|cx| {
        cx.background_executor().forbid_parking();
        cx.quit();
    });
    scheduler.end_test();
}

/// Opens `build` in a `w` × `h` window at display scale 1 and renders a frame.
pub(crate) fn open<V: Render>(
    cx: &mut TestAppContext,
    w: f32,
    h: f32,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> (AnyWindowHandle, Entity<V>) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::ui::menu::init(cx);
        // Layout is measured as it is when the transitions are over.
        let settings = Settings {
            reduce_motion: true,
            ..Settings::default()
        };
        crate::settings::init(settings, cx);
    });
    let opts = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
            Default::default(),
            size(px(w), px(h)),
        ))),
        ..Default::default()
    };
    let (handle, view) = cx.update(|cx| gpui_kit::open_window(opts, cx, build).expect("window"));
    cx.simulate_window_scale_factor_change(handle, 1.0);
    cx.run_until_parked();
    frame(cx, handle);
    (handle, view)
}

/// Renders a frame (after an outside change) and runs queued work.
pub(crate) fn frame(cx: &mut TestAppContext, handle: AnyWindowHandle) {
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| window.render_frame(cx))
        .unwrap();
}

/// `f` with the window of `handle`.
pub(crate) fn in_window<R>(
    cx: &mut TestAppContext,
    handle: AnyWindowHandle,
    f: impl FnOnce(&mut Window, &mut App) -> R,
) -> R {
    cx.update_window(handle, |_, window, cx| f(window, cx))
        .unwrap()
}

/// The painted texts equal to `text`.
pub(crate) fn text_named(window: &Window, text: &str) -> Vec<TextSnapshot> {
    texts(window)
        .into_iter()
        .filter(|t| t.text() == text && t.visible())
        .collect()
}

/// A tokio runtime for the views that own a connection pool. Nothing drives it
/// (a current-thread runtime runs tasks only inside `block_on`), so no connection
/// is ever attempted and no driver thread wakes the test scheduler.
pub(crate) fn runtime() -> tokio::runtime::Handle {
    thread_local! {
        static RT: tokio::runtime::Runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("tokio runtime");
    }
    RT.with(|rt| rt.handle().clone())
}

/// A SQLite connection to a file that does not exist (nothing connects).
pub(crate) fn sqlite(id: &str, name: &str, env: Env) -> SavedConnection {
    SavedConnection {
        kind: DbKind::Sqlite,
        id: id.into(),
        name: name.into(),
        host: String::new(),
        port: 0,
        user: String::new(),
        database: Some("Z:/locus-ui-tests/none/demo.db".into()),
        tls: Default::default(),
        allow_legacy_certs: false,
        program: None,
        color: None,
        icon: None,
        env,
        read_only: false,
        ssh: None,
        mcp: None,
    }
}

/// The whole window (`Locus`) on an in-memory store: nothing is read from or
/// written to the data folder. `space` lists the connections of the Space; every
/// one of `conns` is known. The first tab uses `active`.
pub(crate) fn locus(
    cx: &mut TestAppContext,
    w: f32,
    conns: Vec<SavedConnection>,
    space: &[&str],
    active: Option<&str>,
) -> (AnyWindowHandle, Entity<Locus>) {
    let space: Vec<String> = space.iter().map(|s| s.to_string()).collect();
    let active = active.map(str::to_string);
    let (handle, view) = open(cx, w, 800., move |window, cx| {
        apply_theme(window, cx);
        cx.new(|cx| {
            let store = Store::Memory {
                passwords: Vec::new(),
                persist: false,
            };
            let mut l = Locus::new(store, runtime(), "SELECT 1;", window, cx);
            l.conns = conns;
            l.init_prod_locks();
            l.spaces[0].connections = space;
            l.sync_space_conns(0, cx);
            let tab = l.active_tab(cx);
            l.set_tab_connection(tab, active, window, cx);
            l
        })
    });
    frame(cx, handle);
    (handle, view)
}

fn assert_close(a: Pixels, b: Pixels, what: &str) {
    assert_within(a, b, 0.51, what);
}

/// Layout snaps to whole pixels: shares of a row can differ by one.
fn assert_within(a: Pixels, b: Pixels, tol: f32, what: &str) {
    assert!(
        (f32::from(a) - f32::from(b)).abs() <= tol,
        "{what}: {a:?} vs {b:?}"
    );
}

// ---- segmented control ---------------------------------------------------------

/// A row of segments over a shared `Cell`, as the dialogs build them: a click
/// sets the choice (it never toggles it off).
struct SegView {
    fill: bool,
    labels: Vec<&'static str>,
    choice: Rc<Cell<usize>>,
    width: f32,
}

impl Render for SegView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let items = self
            .labels
            .iter()
            .enumerate()
            .map(|(i, l)| {
                let c = self.choice.clone();
                SegItem::new(
                    format!("seg-{i}"),
                    *l,
                    self.choice.get() == i,
                    Rc::new(move |_, _, cx| {
                        c.set(i);
                        cx.refresh_windows();
                    }),
                )
            })
            .collect();
        let control = if self.fill {
            seg_fill(items, cx)
        } else {
            seg(items, cx)
        };
        // A dialog field (fill) or a toolbar row with room to spare (toolbar).
        let holder = if self.fill {
            v_flex().w(px(self.width)).child(control)
        } else {
            h_flex()
                .w(px(self.width))
                .child(control)
                .child(div().flex_1())
        };
        div().p(px(20.)).child(holder)
    }
}

fn seg_view(cx: &mut TestAppContext, fill: bool) -> (AnyWindowHandle, Rc<Cell<usize>>) {
    let choice = Rc::new(Cell::new(0));
    let c2 = choice.clone();
    let (h, _) = open(cx, 800., 300., move |_, cx| {
        cx.new(|_| SegView {
            fill,
            // Short, long and very long labels (the unlock durations).
            labels: vec![
                "15 分鐘",
                "僅下一次執行",
                "直到中斷連線為止 (until disconnect)",
            ],
            choice: c2,
            width: 600.,
        })
    });
    (h, choice)
}

#[gpui_kit::test]
fn seg_fill_splits_the_row_into_equal_segments(cx: &mut TestAppContext) {
    let (h, _) = seg_view(cx, true);
    in_window(cx, h, |window, _| {
        let b: Vec<_> = (0..3)
            .map(|i| window.find(format!("seg-{i}")).bounds())
            .collect();
        // Equal widths whatever the label length (zero flex basis).
        assert_within(b[0].size.width, b[1].size.width, 1.0, "segment 0 vs 1");
        assert_within(b[1].size.width, b[2].size.width, 1.0, "segment 1 vs 2");
        // Together they fill the 600 px field: 2 px track padding each side, 2 px gaps.
        let total: f32 = b.iter().map(|b| f32::from(b.size.width)).sum();
        assert!((total - (600. - 4. - 4.)).abs() < 1.0, "total {total}");
        // Side by side, never overlapping.
        assert!(b[0].right() <= b[1].left() && b[1].right() <= b[2].left());
    });
}

#[gpui_kit::test]
fn clicking_the_selected_segment_keeps_it_selected(cx: &mut TestAppContext) {
    let (h, choice) = seg_view(cx, true);
    in_window(cx, h, |window, cx| {
        assert_eq!(window.find("seg-0").selected(), Some(true));
        window.click("seg-0", cx);
        assert_eq!(choice.get(), 0);
        assert_eq!(window.find("seg-0").selected(), Some(true));
        assert_eq!(window.find("seg-1").selected(), Some(false));
        window.click("seg-2", cx);
        assert_eq!(choice.get(), 2);
        window.click("seg-2", cx);
        assert_eq!(choice.get(), 2);
        assert_eq!(window.find("seg-2").selected(), Some(true));
        assert_eq!(window.find("seg-0").selected(), Some(false));
    });
}

#[gpui_kit::test]
fn toolbar_seg_stays_sized_by_its_labels(cx: &mut TestAppContext) {
    let (h, _) = seg_view(cx, false);
    in_window(cx, h, |window, _| {
        let b: Vec<_> = (0..3)
            .map(|i| window.find(format!("seg-{i}")).bounds())
            .collect();
        // Longer label, wider segment.
        assert!(b[0].size.width < b[1].size.width, "{b:?}");
        assert!(b[1].size.width < b[2].size.width, "{b:?}");
        // The row ends with its last segment, well before the 600 px it was offered.
        let used = f32::from(b[2].right() - b[0].left());
        assert!(used < 560., "toolbar seg stretched to {used}");
        // Each segment is its label plus 12 px padding on both sides.
        for (i, l) in ["15 分鐘", "僅下一次執行"].iter().enumerate() {
            let label = text_named(window, l).remove(0).bounds();
            assert_close(label.left() - b[i].left(), px(12.), "left padding");
            assert_close(b[i].right() - label.right(), px(12.), "right padding");
        }
    });
}

// ---- bar_text: one baseline ----------------------------------------------------

/// Where GPUI draws the baseline of a one-line label: the line box top, plus
/// half the leading, plus the ascent, rounded to the device pixel (Windows has one
/// vertical glyph position per pixel).
fn painted_baseline(window: &Window, t: &TextSnapshot, size: f32, mono: bool, cx: &App) -> f32 {
    let family = if mono {
        crate::shell::theme::ui_mono(cx)
    } else {
        cx.theme().font_family.clone()
    };
    let run = TextRun {
        len: t.text().len(),
        font: font(family),
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    // `size` is the one at the default interface font (`scale::text_rem`).
    let size = px(size) * (f32::from(cx.theme().font_size) / scale::TX_BASE);
    let l = window
        .text_system()
        .layout_line(t.text(), size, &[run], None);
    let lh = f32::from(t.bounds().size.height);
    let (a, d) = (f32::from(l.ascent), f32::from(l.descent));
    let s = window.scale_factor();
    ((f32::from(t.bounds().top()) + (lh - a - d) / 2. + a) * s - 0.5).ceil() / s
}

/// A 28 px bar of labels: Latin, CJK only, mixed, a small chip text and a mono hint.
const BAR: [(&str, f32, bool); 6] = [
    ("Explain", scale::TX_BASE, false),
    ("手動", scale::TX_BASE, false),
    ("已連線 · 9 ms", scale::TX_BASE, false),
    ("Production · 唯讀", scale::TX_SM, false),
    ("關聯 · ac", scale::TX_MD, false),
    ("Ctrl+Enter", scale::TX_XS, true),
];

struct Bar {
    plain: bool,
}

impl Render for Bar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::shell::bartext::measure(window, cx);
        let mut row = h_flex().h(px(scale::H_CONTROL)).gap(px(8.)).items_center();
        for (text, size, mono) in BAR {
            row = row.child(if self.plain {
                // Before bar_text: text straight in the row.
                div()
                    .text_size(px(size))
                    .when(mono, |d| d.font_family(crate::shell::theme::ui_mono(cx)))
                    .child(text)
                    .test_text(text)
                    .into_any_element()
            } else if mono {
                bar_mono(text, size, cx).into_any_element()
            } else {
                bar_text(text, size, cx).into_any_element()
            });
        }
        div().p(px(10.)).child(row)
    }
}

fn baselines(cx: &mut TestAppContext, plain: bool, scale: f32) -> Vec<f32> {
    let (h, _) = open(cx, 800., 200., move |_, cx| cx.new(|_| Bar { plain }));
    cx.simulate_window_scale_factor_change(h, scale);
    frame(cx, h);
    in_window(cx, h, |window, cx| {
        BAR.iter()
            .map(|(text, size, mono)| {
                let t = text_named(window, text).remove(0);
                painted_baseline(window, &t, *size, *mono, cx)
            })
            .collect()
    })
}

#[test]
fn bar_labels_share_one_baseline_with_cjk_metrics() {
    for scale in [1.0, 1.5, 2.0] {
        with_fallback_text(|cx| {
            let b = baselines(cx, false, scale);
            assert!(
                b.iter().all(|y| (y - b[0]).abs() < 0.01),
                "scale {scale}: baselines {b:?} for {:?}",
                BAR.map(|l| l.0)
            );
        });
    }
}

#[test]
fn plain_labels_drift_apart_with_cjk_metrics() {
    // The fixture reproduces the bug bar_text fixes: without it, a CJK label's
    // baseline is pixels away from a Latin one in the same row.
    with_fallback_text(|cx| {
        let b = baselines(cx, true, 1.0);
        let spread =
            b.iter().copied().fold(f32::MIN, f32::max) - b.iter().copied().fold(f32::MAX, f32::min);
        assert!(spread >= 1.0, "baselines {b:?}");
    });
}

// ---- SQL editor header ---------------------------------------------------------

fn prod_header(cx: &mut TestAppContext, w: f32) -> (AnyWindowHandle, Entity<Locus>) {
    locus(
        cx,
        w,
        vec![sqlite("p1", "示範 · blog", Env::Prod)],
        &["p1"],
        Some("p1"),
    )
}

#[gpui_kit::test]
fn header_controls_share_one_28_px_row(cx: &mut TestAppContext) {
    let (h, _) = prod_header(cx, 1500.);
    in_window(cx, h, |window, _| {
        let ids = [
            "conn-picker",
            "crumb-db",
            "mode-chip",
            "tx-mode",
            "conn-state",
            "run-split",
        ];
        let first = window.find(ids[0]).bounds();
        for id in ids {
            let b = window.find(id).bounds();
            assert_close(b.size.height, px(scale::H_CONTROL), id);
            // One centre line for the whole bar.
            assert_close(b.center().y, first.center().y, id);
        }
        if let Some(e) = window.try_find("explain") {
            assert_close(e.bounds().size.height, px(scale::H_CONTROL), "explain");
            assert_close(e.bounds().center().y, first.center().y, "explain");
        }
    });
}

#[test]
fn header_labels_share_one_baseline_with_cjk_metrics() {
    with_fallback_text(|cx| {
        let (h, _) = prod_header(cx, 1500.);
        in_window(cx, h, |window, cx| {
            let chip = t!("prod.chip_ro").into_owned();
            let labels = [
                ("示範 · blog", scale::TX_BASE, false),
                ("demo.db", scale::TX_BASE, false),
                ("SELECT 1;", scale::TX_BASE, false),
                (chip.as_str(), scale::TX_SM, false),
                (t!("txn.mode_auto").as_ref(), scale::TX_BASE, false),
                (t!("toolbar.run").as_ref(), scale::TX_BASE, false),
                ("Ctrl+Enter", scale::TX_XS, true),
            ]
            .map(|(s, z, m)| (s.to_string(), z, m));
            let mut found = Vec::new();
            for (text, size, mono) in &labels {
                if let Some(t) = text_named(window, text).first() {
                    found.push((text.clone(), painted_baseline(window, t, *size, *mono, cx)));
                }
            }
            assert!(found.len() >= 5, "labels found: {found:?}");
            let y0 = found[0].1;
            assert!(
                found.iter().all(|(_, y)| (y - y0).abs() < 0.01),
                "baselines: {found:?}"
            );
        });
    });
}

#[test]
fn stop_and_run_hints_share_baseline_across_scales() {
    for scale in [1.0, 1.5, 2.0] {
        with_fallback_text(|cx| {
            let (h, l) = prod_header(cx, 1500.);
            cx.simulate_window_scale_factor_change(h, scale);
            frame(cx, h);
            let run_offset = in_window(cx, h, |w, cx| {
                crate::shell::ui_inspect::assert_clean(w, &format!("run header @{scale}"));
                let run_lbl = text_named(w, t!("toolbar.run").as_ref()).remove(0);
                let run_hint = text_named(w, "Ctrl+Enter").remove(0);
                let b_lbl = painted_baseline(w, &run_lbl, scale::TX_BASE, false, cx);
                let b_hint = painted_baseline(w, &run_hint, scale::TX_XS, true, cx);
                assert!(
                    (b_hint - b_lbl).abs() < 0.01,
                    "scale={scale}: Ctrl+Enter ({b_hint}) vs Run ({b_lbl})"
                );
                let row = w.find("run").bounds();
                b_hint - f32::from(row.center().y)
            });

            cx.update(|cx| {
                let tab = l.read(cx).active_tab(cx);
                tab.update(cx, |t, cx| {
                    t.status.update(cx, |s, cx| {
                        s.set_phase(locus_core::query::status::Phase::Running, cx);
                    });
                });
                l.update(cx, |_, cx| cx.notify());
            });
            frame(cx, h);
            in_window(cx, h, |w, cx| {
                crate::shell::ui_inspect::assert_clean(w, &format!("stop header @{scale}"));
                let stop_lbl = text_named(w, t!("shell.stop").as_ref()).remove(0);
                let stop_hint = text_named(w, "Esc").remove(0);
                let b_lbl = painted_baseline(w, &stop_lbl, scale::TX_BASE, false, cx);
                let b_hint = painted_baseline(w, &stop_hint, scale::TX_XS, true, cx);
                assert!(
                    (b_hint - b_lbl).abs() < 0.01,
                    "scale={scale}: Esc ({b_hint}) vs Stop ({b_lbl})"
                );
                let stop_b = w.find("stop").bounds();
                let stop_offset = b_hint - f32::from(stop_b.center().y);
                assert!(
                    (stop_offset - run_offset).abs() < 0.5,
                    "scale={scale}: Stop Esc offset ({stop_offset}) vs Run Ctrl+Enter offset ({run_offset})"
                );
            });
        });
    }
}

#[gpui_kit::test]
fn tab_title_keeps_no_slot_for_the_unsaved_dot(cx: &mut TestAppContext) {
    // Wide enough for the whole title (the crumb title is the first to shrink).
    let (h, l) = prod_header(cx, 2400.);
    let saved = in_window(cx, h, |w, _| {
        let crumb = w.find("crumb-title").bounds();
        let title = text_named(w, "SELECT 1;").remove(0).bounds();
        // Nothing after the title: it ends where the crumb ends.
        assert_close(title.right(), crumb.right(), "title end");
        crumb.size.width
    });
    cx.update(|cx| {
        let tab = l.read(cx).active_tab(cx);
        tab.update(cx, |t, cx| {
            t.doc.modified = true;
            cx.notify();
        });
        l.update(cx, |_, cx| cx.notify());
    });
    frame(cx, h);
    let modified = in_window(cx, h, |w, _| w.find("crumb-title").bounds().size.width);
    // The dot (7 px) and its gap (6 px) appear only when there are unsaved changes.
    assert_close(modified - saved, px(7. + scale::S3), "dot slot");
}

#[gpui_kit::test]
fn database_picker_drops_its_label_without_leaving_a_gap(cx: &mut TestAppContext) {
    let (h, _) = prod_header(cx, 1500.);
    let (wide, label) = in_window(cx, h, |w, _| {
        let label = text_named(w, "demo.db");
        assert_eq!(label.len(), 1, "the database name shows when there is room");
        (
            w.find("crumb-db").bounds().size.width,
            label[0].bounds().size.width,
        )
    });
    // Below HEAD_TIGHT_W: icon and caret only.
    cx.simulate_window_resize(h, size(px(1000.), px(800.)));
    frame(cx, h);
    frame(cx, h);
    let tight = in_window(cx, h, |w, _| {
        assert!(
            text_named(w, "demo.db").is_empty(),
            "no database name when tight"
        );
        let b = w.find("crumb-db").bounds();
        assert_close(b.size.height, px(scale::H_CONTROL), "tight height");
        b.size.width
    });
    // Exactly the label and its 6 px default button gap went away: no empty slot is kept.
    assert_within(wide - tight, label + px(scale::S3), 1.0, "removed width");
}

#[gpui_kit::test]
fn tx_mode_button_switches_between_auto_and_manual(cx: &mut TestAppContext) {
    let (h, l) = prod_header(cx, 1500.);
    let manual =
        |cx: &mut TestAppContext| cx.update(|cx| l.read(cx).active_tab(cx).read(cx).tx.manual());
    let before = manual(cx);
    in_window(cx, h, |w, cx| {
        assert_close(
            w.find("tx-mode").bounds().size.height,
            px(scale::H_CONTROL),
            "tx-mode",
        );
        w.click("tx-mode", cx);
    });
    frame(cx, h);
    assert_ne!(manual(cx), before);
    let label = if manual(cx) {
        t!("txn.mode_manual")
    } else {
        t!("txn.mode_auto")
    };
    in_window(cx, h, |w, _| {
        assert_eq!(
            text_named(w, &label).len(),
            1,
            "the button shows the new mode"
        );
    });
    in_window(cx, h, |w, cx| w.click("tx-mode", cx));
    frame(cx, h);
    assert_eq!(manual(cx), before);
}

// ---- sidebar + -----------------------------------------------------------------

#[gpui_kit::test]
fn sidebar_plus_opens_the_new_connection_form(cx: &mut TestAppContext) {
    let (h, l) = locus(
        cx,
        1300.,
        vec![sqlite("d1", "demo · dev", Env::Dev)],
        &["d1"],
        None,
    );
    assert!(cx.update(|cx| l.read(cx).form.is_none()));
    in_window(cx, h, |w, cx| {
        assert_close(
            w.find("add-conn").bounds().size.height,
            px(scale::H_COMPACT),
            "+",
        );
        w.click("add-conn", cx);
    });
    frame(cx, h);
    // A new connection (nothing to edit), straight away: no menu in between.
    let editing = cx.update(|cx| l.read(cx).form.as_ref().map(|f| f.read(cx).is_edit()));
    assert_eq!(editing, Some(false));
}

#[gpui_kit::test]
fn sidebar_plus_right_click_offers_saved_connections(cx: &mut TestAppContext) {
    // "other" is saved but not in this Space.
    let (h, l) = locus(
        cx,
        1300.,
        vec![
            sqlite("d1", "demo · dev", Env::Dev),
            sqlite("o1", "other-db", Env::Dev),
        ],
        &["d1"],
        None,
    );
    in_window(cx, h, |w, cx| w.right_click("add-conn", cx));
    frame(cx, h);
    let item = in_window(cx, h, |w, _| {
        use gpui_kit::test::TestQueryExt as _;
        // A menu row's name sits on its label, inside the kit's menu item.
        let in_menu_item = |label: &str| {
            let named = w.find_by_label(label);
            let path = named.path().to_vec();
            assert!(
                w.find_all_by_role(Role::MenuItem)
                    .iter()
                    .any(|m| path.starts_with(m.path())),
                "{label:?} is not inside a menu item"
            );
            named
        };
        in_menu_item(&t!("sidebar.add_new"));
        in_menu_item("other-db").bounds().center()
    });
    assert!(
        cx.update(|cx| l.read(cx).form.is_none()),
        "right-click opens no form"
    );
    in_window(cx, h, |w, cx| {
        use gpui_kit::test::TestEventExt as _;
        w.pointer_down(item, MouseButton::Left, cx);
        w.pointer_up(item, MouseButton::Left, cx);
    });
    frame(cx, h);
    let conns = cx.update(|cx| l.read(cx).spaces[0].connections.clone());
    assert_eq!(conns, ["d1", "o1"]);
}

// ---- Production unlock dialog --------------------------------------------------

fn audit() -> Vec<serde_json::Value> {
    crate::prod::TEST_AUDIT.with(|a| a.borrow().clone())
}

fn locked(cx: &mut TestAppContext, l: &Entity<Locus>) -> bool {
    cx.update(|cx| {
        let l = l.read(cx);
        let c = l.conns[0].clone();
        l.conn_locked(&c)
    })
}

/// Clicks the Production chip (locked: opens the unlock dialog).
fn open_unlock(cx: &mut TestAppContext, h: AnyWindowHandle) {
    in_window(cx, h, |w, cx| w.click("mode-chip", cx));
    frame(cx, h);
    in_window(cx, h, |w, _| {
        assert!(w.try_find("unlock-ok").is_some(), "dialog open")
    });
}

#[gpui_kit::test]
fn unlock_waits_for_the_exact_name_and_needs_no_reason(cx: &mut TestAppContext) {
    let (h, l) = prod_header(cx, 1500.);
    assert!(locked(cx, &l));
    open_unlock(cx, h);
    // Nothing typed: the button does nothing.
    in_window(cx, h, |w, cx| w.click("unlock-ok", cx));
    frame(cx, h);
    assert!(locked(cx, &l));
    // A near miss (case) is still refused. The name field has focus.
    in_window(cx, h, |w, cx| w.input("示範 · BLOG", cx));
    frame(cx, h);
    in_window(cx, h, |w, cx| w.click("unlock-ok", cx));
    frame(cx, h);
    assert!(locked(cx, &l));
    in_window(cx, h, |w, _| {
        assert!(w.try_find("unlock-ok").is_some(), "dialog stays open")
    });
    // The exact name, reason left empty: unlocked, and logged without a reason.
    in_window(cx, h, |w, cx| {
        for _ in 0.."BLOG".len() {
            w.press("backspace", cx);
        }
        w.input("blog", cx);
    });
    frame(cx, h);
    in_window(cx, h, |w, cx| w.click("unlock-ok", cx));
    frame(cx, h);
    assert!(!locked(cx, &l));
    in_window(cx, h, |w, _| {
        assert!(w.try_find("unlock-ok").is_none(), "dialog closed")
    });
    let e = audit().pop().expect("an audit entry");
    assert_eq!(e["event"], "unlock");
    assert_eq!(e["connection"], "示範 · blog");
    assert!(e.get("reason").is_none(), "{e}");
}

#[gpui_kit::test]
fn unlock_goes_through_for_each_duration(cx: &mut TestAppContext) {
    let (h, l) = prod_header(cx, 1500.);
    let timed = format!(
        "{}s",
        locus_core::connection::guard::unlock_duration().as_secs()
    );
    for (i, want) in [timed.as_str(), "next_run", "until_disconnect"]
        .iter()
        .enumerate()
    {
        assert!(locked(cx, &l));
        open_unlock(cx, h);
        let seg = format!("unlock-dur-{i}");
        in_window(cx, h, |w, cx| {
            // Equal thirds of the dialog row.
            let b: Vec<_> = (0..3)
                .map(|j| w.find(format!("unlock-dur-{j}")).bounds().size.width)
                .collect();
            assert_within(b[0], b[1], 1.0, "duration 0 vs 1");
            assert_within(b[1], b[2], 1.0, "duration 1 vs 2");
            // Picked twice: it stays picked.
            w.click(seg.clone(), cx);
            w.click(seg.clone(), cx);
            assert_eq!(w.find(seg.clone()).selected(), Some(true));
        });
        frame(cx, h);
        // The click moved focus to the segment: back to the name field.
        in_window(cx, h, |w, cx| {
            let name = w.find("unlock-name");
            let p = name.bounds().center();
            use gpui_kit::test::TestEventExt as _;
            w.pointer_down(p, MouseButton::Left, cx);
            w.pointer_up(p, MouseButton::Left, cx);
            w.input("示範 · blog", cx);
        });
        frame(cx, h);
        in_window(cx, h, |w, cx| w.click("unlock-ok", cx));
        frame(cx, h);
        assert!(!locked(cx, &l), "duration {i}");
        let e = audit().pop().expect("an audit entry");
        assert_eq!(e["duration"], *want);
        // Lock again from the chip for the next round.
        in_window(cx, h, |w, cx| w.click("mode-chip", cx));
        frame(cx, h);
    }
}

#[gpui_kit::test]
fn unlock_copy_puts_the_exact_name_on_the_clipboard(cx: &mut TestAppContext) {
    let (h, l) = prod_header(cx, 1500.);
    open_unlock(cx, h);
    in_window(cx, h, |w, cx| w.click("unlock-name-copy", cx));
    frame(cx, h);
    let copied = cx.read_from_clipboard().and_then(|c| c.text());
    assert_eq!(copied.as_deref(), Some("示範 · blog"));
    // Pasted into the name field, it unlocks.
    in_window(cx, h, |w, cx| {
        let name = w.find("unlock-name");
        let p = name.bounds().center();
        use gpui_kit::test::TestEventExt as _;
        w.pointer_down(p, MouseButton::Left, cx);
        w.pointer_up(p, MouseButton::Left, cx);
        w.press("ctrl-v", cx);
    });
    frame(cx, h);
    in_window(cx, h, |w, cx| w.click("unlock-ok", cx));
    frame(cx, h);
    assert!(!locked(cx, &l));
}

// ---- sidebar: switching connections ---------------------------------------------

/// Two SQL connections and a Redis one, a query tab on "a" in front.
fn three_conns(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<Locus>) {
    // Server connections: SQLite would open its file on a thread of its own.
    let server = |id: &str, name: &str, kind| {
        let mut c = sqlite(id, name, Env::Dev);
        c.kind = kind;
        c.host = "127.0.0.1".into();
        c.port = 1;
        c.database = None;
        c
    };
    let conns = vec![
        server("a", "first", DbKind::Mysql),
        server("b", "second", DbKind::Mysql),
        server("r", "cache", DbKind::Redis),
    ];
    locus(cx, 1300., conns, &["a", "b", "r"], Some("a"))
}

/// (id, connection, is a page) of the tab in front, and the number of tabs.
fn front(l: &Entity<Locus>, cx: &mut TestAppContext) -> (String, Option<String>, bool, usize) {
    cx.update(|cx| {
        let l = l.read(cx);
        let t = l.active_tab(cx);
        let t = t.read(cx);
        let page = t.pageslot.kind.is_some();
        (t.id.clone(), t.conn_id.clone(), page, l.space().tabs.len())
    })
}

fn click_conn(cx: &mut TestAppContext, h: AnyWindowHandle, i: usize) {
    in_window(cx, h, |w, cx| w.click(("conn", i), cx));
    frame(cx, h);
}

#[gpui_kit::test]
fn clicking_a_connection_switches_a_query_tab(cx: &mut TestAppContext) {
    let (h, l) = three_conns(cx);
    let query = front(&l, cx).0;
    click_conn(cx, h, 1);
    assert_eq!(front(&l, cx), (query, Some("b".into()), false, 1));
}

#[gpui_kit::test]
fn switching_the_connection_clears_the_old_result(cx: &mut TestAppContext) {
    let (h, l) = three_conns(cx);
    let tab = cx.update(|cx| l.read(cx).active_tab(cx));
    tab.update(cx, |t, cx| {
        t.has_run = true;
        t.last_sql = "SELECT 1".into();
        t.out.rows_total = 7;
        t.out.echoes.push("old".into());
        t.status.update(cx, |s, _| {
            s.rows = 7;
            s.phase = locus_core::query::status::Phase::Done;
        });
    });
    // Its own connection: nothing changes.
    click_conn(cx, h, 0);
    assert!(tab.read_with(cx, |t, _| t.has_run));
    click_conn(cx, h, 1);
    tab.read_with(cx, |t, cx| {
        assert_eq!(t.conn_id.as_deref(), Some("b"));
        assert!(!t.has_run && t.last_sql.is_empty() && t.out.echoes.is_empty());
        assert_eq!((t.out.rows_total, t.status.read(cx).rows), (0, 0));
        let sql = t.editor.read(cx).state.read(cx).value().to_string();
        assert_eq!(sql, "SELECT 1;", "the text stays");
    });
}

#[gpui_kit::test]
fn a_redis_connection_offers_no_diagram(cx: &mut TestAppContext) {
    let (h, _l) = three_conns(cx);
    let has_diagram = |cx: &mut TestAppContext, i: usize| {
        in_window(cx, h, |w, cx| w.right_click(("conn", i), cx));
        frame(cx, h);
        let found = in_window(cx, h, |w, _| {
            assert!(
                !text_named(w, &t!("sidebar.edit")).is_empty(),
                "menu is open"
            );
            !text_named(w, &t!("erv3.conn_open")).is_empty()
        });
        cx.simulate_keystrokes(h, "escape");
        frame(cx, h);
        found
    };
    assert!(has_diagram(cx, 0));
    assert!(!has_diagram(cx, 2));
}

/// Whatever the width, the items of the status bar stay apart and inside it.
#[gpui_kit::test]
fn status_bar_items_never_overlap(cx: &mut TestAppContext) {
    for (w, panel) in [
        (1600., false),
        (1300., true),
        (1100., true),
        (900., true),
        (720., false),
        (720., true),
    ] {
        let mut c = sqlite("a", "first", Env::Dev);
        c.kind = DbKind::Mysql;
        c.host = "127.0.0.1".into();
        c.port = 1;
        c.database = Some("a_database_with_quite_a_long_name_for_a_bar".into());
        let (h, l) = locus(cx, w, vec![c], &["a"], Some("a"));
        in_window(cx, h, |_, cx| {
            l.update(cx, |l, cx| {
                l.set_right_panel(panel.then_some(RightPanel::Schema), cx);
                let tab = l.active_tab(cx);
                tab.read(cx).status.clone().update(cx, |s, cx| {
                    s.rows = 1_234_567;
                    s.phase = locus_core::query::status::Phase::Failed;
                    cx.notify();
                });
            })
        });
        for _ in 0..3 {
            frame(cx, h);
        }
        in_window(cx, h, |win, _| {
            let dump = crate::shell::ui_inspect::dump(win).to_string();
            let bar = crate::shell::ui_inspect::bounds(win, "status-bar");
            let ids = [
                "status-conn",
                "status-caret",
                "status-run",
                "status-limit",
                "status-space",
            ];
            let items: Vec<_> = ids
                .into_iter()
                .filter(|id| dump.contains(*id))
                .map(|id| (id, crate::shell::ui_inspect::bounds(win, id)))
                .collect();
            assert!(items.len() >= 3, "{w}: {items:?}");
            for p in items.windows(2) {
                let gap = f32::from(p[1].1.left() - p[0].1.right());
                assert!(gap >= 0., "{w} {panel}: {p:?}");
            }
            let last = items.last().unwrap().1;
            assert!(
                last.right() <= bar.right(),
                "{w} {panel}: {last:?} in {bar:?}"
            );
            if w > 1500. {
                assert_eq!(items.len(), ids.len());
            }
        });
    }
}

/// The gutter hides the text that scrolls under it.
#[gpui_kit::test]
fn the_editor_gutter_is_opaque_and_looks_like_the_card(cx: &mut TestAppContext) {
    let (h, l) = three_conns(cx);
    frame(cx, h);
    cx.update(|cx| {
        let card = crate::shell::style::card_bg(l.read(cx).space().look(), cx);
        let gutter = cx.theme().highlight_theme.style.editor_gutter_background;
        assert_eq!(gutter, Some(card));
        assert_eq!(card.a, 1.);
    });
}

#[gpui_kit::test]
fn a_redis_tab_keeps_its_connection_when_another_is_clicked(cx: &mut TestAppContext) {
    let (h, l) = three_conns(cx);
    let query = front(&l, cx).0;
    // Redis opens its browser; the query tab stays on "a".
    click_conn(cx, h, 2);
    let redis = front(&l, cx);
    assert_eq!((redis.1.as_deref(), redis.2, redis.3), (Some("r"), true, 2));
    assert_ne!(redis.0, query);
    // Its own connection: nothing happens.
    click_conn(cx, h, 2);
    assert_eq!(front(&l, cx), redis);
    // "a" has a query tab open: it comes to the front.
    click_conn(cx, h, 0);
    assert_eq!(front(&l, cx), (query, Some("a".into()), false, 2));
    // Back to Redis, then "b", which has none: a new query tab.
    click_conn(cx, h, 2);
    assert_eq!(front(&l, cx), redis);
    click_conn(cx, h, 1);
    let new = front(&l, cx);
    assert_eq!((new.1.as_deref(), new.2, new.3), (Some("b"), false, 3));
    let kept = cx.update(|cx| {
        let l = l.read(cx);
        l.space()
            .tab(&redis.0, cx)
            .unwrap()
            .read(cx)
            .conn_id
            .clone()
    });
    assert_eq!(kept.as_deref(), Some("r"));
}

#[gpui_kit::test]
fn tabs_read_from_a_connection_cannot_be_pointed_at_another(cx: &mut TestAppContext) {
    let (h, l) = three_conns(cx);
    cx.update_window(h, |_, window, cx| {
        l.update(cx, |l, cx| {
            let query = l.active_tab(cx);
            l.set_tab_connection(query.clone(), Some("r".into()), window, cx);
            assert_eq!(query.read(cx).conn_id.as_deref(), Some("a"), "no Redis");

            l.open_diagram("a".into(), "main".into(), window, cx);
            let diagram = l.active_tab(cx);
            l.open_structure("a".into(), "main".into(), "t".into(), window, cx);
            let structure = l.active_tab(cx);
            let table = l
                .add_table_view("a".into(), "main".into(), "t".into(), window, cx)
                .unwrap();
            for tab in [diagram, structure, table] {
                assert_ne!(tab.entity_id(), query.entity_id());
                l.set_tab_connection(tab.clone(), Some("b".into()), window, cx);
                assert_eq!(tab.read(cx).conn_id.as_deref(), Some("a"));
            }
        })
    })
    .unwrap();
}

// ---- relationship diagram header -----------------------------------------------

fn diagram(cx: &mut TestAppContext, w: f32) -> AnyWindowHandle {
    // MySQL connects on the tokio runtime, which nothing drives here: the tab
    // stays "connecting" (SQLite would open the file on a thread of its own).
    let mut c = sqlite("p1", "示範 · blog", Env::Prod);
    c.kind = DbKind::Mysql;
    c.host = "127.0.0.1".into();
    c.port = 3306;
    c.database = Some("blog".into());
    let (h, l) = locus(cx, w, vec![c], &["p1"], Some("p1"));
    cx.update_window(h, |_, window, cx| {
        l.update(cx, |l, cx| {
            l.open_diagram("p1".into(), "main".into(), window, cx)
        })
    })
    .unwrap();
    frame(cx, h);
    frame(cx, h);
    h
}

#[gpui_kit::test]
fn diagram_title_clears_its_icon_and_the_tools(cx: &mut TestAppContext) {
    // Wide (labels), compact (icons only) and narrow (no connection or schema).
    for w in [1500., 1000., 820.] {
        let h = diagram(cx, w);
        in_window(cx, h, |win, _| {
            let crumb = win.find("er-crumb-title").bounds();
            let tools = win.find("er-tools").bounds();
            assert!(
                crumb.right() <= tools.left(),
                "width {w}: title {crumb:?} under tools {tools:?}"
            );
            assert!(
                crumb.size.width >= px(64.),
                "width {w}: title squeezed to {crumb:?}"
            );
            let title = texts(win)
                .into_iter()
                .find(|t| {
                    t.path()
                        .iter()
                        .any(|p| p.to_string().contains("er-crumb-title"))
                })
                .expect("diagram title text");
            // The 14 px kind icon and its 6 px gap come first.
            assert!(
                title.bounds().left() >= crumb.left() + px(14. + scale::S3) - px(0.5),
                "width {w}: title {:?} over the icon of {crumb:?}",
                title.bounds()
            );
            assert!(title.bounds().right() <= crumb.right() + px(0.5));
        });
    }
}

#[gpui_kit::test]
fn diagram_tool_labels_sit_right_of_their_icons(cx: &mut TestAppContext) {
    let h = diagram(cx, 1500.);
    in_window(cx, h, |win, _| {
        let export = win.find("er-export").bounds();
        assert_close(export.size.height, px(scale::H_CONTROL), "export");
        let label = text_named(win, &t!("erv3.export")).remove(0).bounds();
        // Label inside the button, after the 8 px padding, the 14 px icon and the gap.
        assert!(
            label.left() >= export.left() + px(8. + 14.),
            "{label:?} in {export:?}"
        );
        assert!(label.right() <= export.right());
        // Compact: the label goes, the icon stays centred in a square button.
    });
    let h = diagram(cx, 1000.);
    in_window(cx, h, |win, _| {
        let export = win.find("er-export").bounds();
        assert!(text_named(win, &t!("erv3.export")).is_empty());
        assert_close(export.size.width, px(scale::H_CONTROL), "compact export");
    });
}

#[gpui_kit::test]
fn open_transaction_controls_share_the_bar_row(cx: &mut TestAppContext) {
    let (h, l) = prod_header(cx, 2400.);
    let open_tx = |cx: &mut TestAppContext, aborted: bool| {
        cx.update(|cx| {
            let tab = l.read(cx).active_tab(cx);
            tab.update(cx, |t, cx| {
                t.tx.mode = locus_core::query::txn::TxMode::Manual;
                t.tx.open = true;
                t.tx.statements = 3;
                t.tx.aborted = aborted;
                cx.notify();
            });
            l.update(cx, |_, cx| cx.notify());
        });
        frame(cx, h);
    };
    open_tx(cx, false);
    in_window(cx, h, |w, _| {
        let row = w.find("tx-mode").bounds();
        for id in ["tx-pill", "tx-commit-btn", "tx-rollback-btn"] {
            let b = w.find(id).bounds();
            assert_close(b.size.height, px(scale::H_CONTROL), id);
            assert_close(b.center().y, row.center().y, id);
        }
        // Mode, pill, Commit, Rollback: left to right, not overlapping.
        let order = ["tx-mode", "tx-pill", "tx-commit-btn", "tx-rollback-btn"]
            .map(|id| w.find(id).bounds());
        for p in order.windows(2) {
            assert!(p[0].right() <= p[1].left(), "{p:?}");
        }
    });
    // After an error only Rollback works: Commit refuses the click.
    open_tx(cx, true);
    in_window(cx, h, |w, cx| {
        assert_eq!(w.find("tx-commit-btn").disabled(), Some(true));
        w.click("tx-commit-btn", cx);
    });
    frame(cx, h);
    assert!(cx.update(|cx| l.read(cx).active_tab(cx).read(cx).tx.open));
}

#[gpui_kit::test]
fn a_table_opens_once_and_its_view_has_no_row_filter_or_run_button(cx: &mut TestAppContext) {
    let (h, l) = locus(
        cx,
        1300.,
        vec![sqlite("d1", "demo", Env::Dev)],
        &["d1"],
        Some("d1"),
    );
    let before = cx.update(|cx| l.read(cx).space().tabs.len());
    in_window(cx, h, |window, cx| {
        l.update(cx, |this, cx| {
            this.add_table_view("d1".into(), String::new(), "orders".into(), window, cx);
            // A second open focuses the first.
            this.open_table_view("d1".into(), String::new(), "orders".into(), window, cx);
        });
    });
    frame(cx, h);
    cx.update(|cx| {
        let s = l.read(cx);
        assert_eq!(s.space().tabs.len(), before + 1);
        assert!(s.find_table_view("d1", "", "orders", cx).is_some());
    });
    in_window(cx, h, |w, _| {
        let d = crate::shell::ui_inspect::dump(w).to_string();
        assert!(!d.contains("row-filter"), "row filter hidden");
        assert!(!d.contains("run-split"), "run button replaced");
        assert!(d.contains("table-refresh"), "refresh shown");
    });
}

/// Tab ids of the active Space in list order.
fn listed(l: &Entity<Locus>, cx: &mut TestAppContext) -> Vec<String> {
    cx.update(|cx| {
        l.read(cx)
            .space()
            .ordered(cx)
            .iter()
            .map(|t| t.read(cx).id.clone())
            .collect()
    })
}

/// Opens two new tabs with Settings › New tab position at `pos`; returns the list
/// before, the two new ids and the list after.
fn open_two(
    cx: &mut TestAppContext,
    pos: Option<&str>,
) -> (
    AnyWindowHandle,
    Entity<Locus>,
    Vec<String>,
    [String; 2],
    Vec<String>,
) {
    let (h, l) = locus(
        cx,
        1300.,
        vec![sqlite("d1", "demo", Env::Dev)],
        &["d1"],
        Some("d1"),
    );
    let pos = pos.map(str::to_string);
    cx.update(|cx| {
        let mut s = crate::settings::get(cx).clone();
        s.new_tab_position = pos;
        // Not `settings::update`: that would write settings.json.
        cx.set_global(crate::settings::AppSettings(s));
    });
    let before = listed(&l, cx);
    let mut new = Vec::new();
    for _ in 0..2 {
        in_window(cx, h, |window, cx| {
            l.update(cx, |this, cx| this.new_tab(window, cx))
        });
        frame(cx, h);
        let id = cx.update(|cx| l.read(cx).space().focused_tab_id());
        assert!(
            !before.contains(&id) && !new.contains(&id),
            "a new tab is active"
        );
        new.push(id);
    }
    let after = listed(&l, cx);
    (h, l, before, [new[0].clone(), new[1].clone()], after)
}

#[gpui_kit::test]
fn new_tabs_go_to_the_bottom_by_default(cx: &mut TestAppContext) {
    let (_, _, before, [a, b], after) = open_two(cx, None);
    let mut want = before;
    want.extend([a, b]);
    assert_eq!(after, want);
}

#[gpui_kit::test]
fn new_tabs_go_to_the_top_when_set(cx: &mut TestAppContext) {
    let (_, _, before, [a, b], after) = open_two(cx, Some("top"));
    // Newest first, the existing tabs keep their order below.
    let mut want = vec![b, a];
    want.extend(before);
    assert_eq!(after, want);
}

#[gpui_kit::test]
fn new_tabs_on_top_stay_below_pinned_tabs(cx: &mut TestAppContext) {
    let (h, l) = locus(
        cx,
        1300.,
        vec![sqlite("d1", "demo", Env::Dev)],
        &["d1"],
        Some("d1"),
    );
    let pinned = cx.update(|cx| {
        let t = l.read(cx).active_tab(cx);
        t.update(cx, |t, _| t.pinned = true);
        t.read(cx).id.clone()
    });
    cx.update(|cx| {
        let mut s = crate::settings::get(cx).clone();
        s.new_tab_position = Some("top".into());
        cx.set_global(crate::settings::AppSettings(s));
    });
    in_window(cx, h, |window, cx| {
        l.update(cx, |this, cx| this.new_tab(window, cx))
    });
    frame(cx, h);
    let new = cx.update(|cx| l.read(cx).space().focused_tab_id());
    assert_eq!(listed(&l, cx), vec![pinned, new]);
}

#[gpui_kit::test]
fn restore_keeps_the_saved_order_with_new_tabs_on_top(cx: &mut TestAppContext) {
    let (h, l, _, _, after) = open_two(cx, Some("top"));
    // Save and rebuild the Space the way start-up does, still in Top mode.
    let restored = in_window(cx, h, |window, cx| {
        l.update(cx, |this, cx| {
            let sd = this.snapshot(cx).spaces.remove(0);
            let space = this.build_space(&sd, window, cx);
            space
                .ordered(cx)
                .iter()
                .map(|t| t.read(cx).id.clone())
                .collect::<Vec<_>>()
        })
    });
    assert_eq!(restored, after);
}

#[gpui_kit::test]
fn closing_a_top_tab_selects_its_neighbour(cx: &mut TestAppContext) {
    let (h, l, before, [a, b], _) = open_two(cx, Some("top"));
    // List: b, a, ...before. Closing b (active, first) shows a.
    in_window(cx, h, |window, cx| {
        l.update(cx, |this, cx| this.close_tab_now(&b, window, cx))
    });
    frame(cx, h);
    assert_eq!(cx.update(|cx| l.read(cx).space().focused_tab_id()), a);
    let mut want = vec![a];
    want.extend(before);
    assert_eq!(listed(&l, cx), want);
}

/// Two connections with a tab each: folding one group hides its tab only, a search still
/// finds it, and a new query on that connection opens the group again.
#[gpui_kit::test]
fn tab_groups_fold_by_connection(cx: &mut TestAppContext) {
    let (h, l) = locus(
        cx,
        1300.,
        vec![
            sqlite("d1", "demo", Env::Dev),
            sqlite("d2", "other", Env::Dev),
        ],
        &["d1", "d2"],
        Some("d1"),
    );
    let new_on = |cx: &mut TestAppContext, conn: &str| {
        in_window(cx, h, |window, cx| {
            l.update(cx, |this, cx| {
                this.new_tab_on(Some(conn.into()), window, cx)
            })
        });
        frame(cx, h);
        cx.update(|cx| l.read(cx).space().focused_tab_id())
    };
    let a = new_on(cx, "d1");
    let b = new_on(cx, "d2");
    let colors = cx.update(|cx| {
        let l = l.read(cx);
        (l.conn_color("d1", cx), l.conn_color("d2", cx))
    });
    assert_ne!(colors.0, colors.1);

    cx.update(|cx| l.update(cx, |this, cx| this.toggle_tab_group("d2", cx)));
    frame(cx, h);
    let rows = rows_on_screen(&l, cx, h);
    assert!(rows.contains(&a) && !rows.contains(&b));

    cx.update(|cx| {
        l.update(cx, |this, cx| {
            this.tab_search_text = "other".into();
            cx.notify();
        })
    });
    frame(cx, h);
    assert_eq!(rows_on_screen(&l, cx, h), vec![b.clone()]);

    cx.update(|cx| l.update(cx, |this, _| this.tab_search_text.clear()));
    let c = new_on(cx, "d2");
    let rows = rows_on_screen(&l, cx, h);
    assert!(rows.contains(&b) && rows.contains(&c));
}

/// Tabs of two connections opened in turn, then listed in two groups: "next", "below" and the
/// neighbour of a closed tab follow the screen, and a tab that comes to the front is never
/// left in a folded group.
#[gpui_kit::test]
fn grouped_tabs_keep_to_the_order_on_screen(cx: &mut TestAppContext) {
    let (h, l) = locus(
        cx,
        1300.,
        vec![
            sqlite("d1", "demo", Env::Dev),
            sqlite("d2", "other", Env::Dev),
        ],
        &["d1", "d2"],
        Some("d1"),
    );
    let act = |cx: &mut TestAppContext,
               f: &dyn Fn(&mut Locus, &mut Window, &mut Context<Locus>)| {
        in_window(cx, h, |window, cx| {
            l.update(cx, |this, cx| f(this, window, cx))
        });
        frame(cx, h);
    };
    let front = |cx: &mut TestAppContext| cx.update(|cx| l.read(cx).space().focused_tab_id());
    let first = front(cx);
    for c in ["d2", "d1", "d2"] {
        act(cx, &|this, w, cx| this.new_tab_on(Some(c.into()), w, cx));
    }
    let stored = listed(&l, cx);
    let [a1, b1, a2, b2] = [0, 1, 2, 3].map(|i| stored[i].clone());
    assert_eq!(a1, first);

    // Top to bottom: both of d1, then both of d2.
    let screen = [&a1, &a2, &b1, &b2];
    let tops: Vec<f32> = in_window(cx, h, |w, _| {
        screen
            .iter()
            .map(|id| {
                let row = w.find(SharedString::from(format!("tab-{id}")));
                f32::from(row.bounds().origin.y)
            })
            .collect()
    });
    assert!(tops.is_sorted(), "{tops:?}");
    act(cx, &|this, w, cx| this.show_tab(&a1, w, cx));
    for want in [&a2, &b1, &b2, &a1] {
        act(cx, &|this, w, cx| this.cycle_tab(1, w, cx));
        assert_eq!(front(cx), *want);
    }
    // Stored after a2 is only b2; listed below it are both of d2.
    let below = cx.update(|cx| l.read(cx).tab_facts(&a2, cx).right);
    assert_eq!(below, 2);

    // Folded: passed over by "next", opened for a tab that comes to the front in another way.
    act(cx, &|this, _, cx| this.toggle_tab_group("d2", cx));
    act(cx, &|this, w, cx| this.cycle_tab(-1, w, cx));
    assert_eq!(front(cx), a2);
    assert!(!rows_on_screen(&l, cx, h).contains(&b1));
    act(cx, &|this, w, cx| this.show_tab(&b1, w, cx));
    assert!(rows_on_screen(&l, cx, h).contains(&b1));
    // The group of the tab in front can still be folded, and stays so.
    act(cx, &|this, _, cx| this.toggle_tab_group("d2", cx));
    act(cx, &|_, _, cx| cx.notify());
    assert!(!rows_on_screen(&l, cx, h).contains(&b1));
    // The tab in front moves to a connection whose group is folded.
    act(cx, &|this, w, cx| this.show_tab(&a2, w, cx));
    act(cx, &|this, w, cx| {
        let tab = this.active_tab(cx);
        this.set_tab_connection(tab, Some("d2".into()), w, cx);
    });
    assert!(rows_on_screen(&l, cx, h).contains(&a2));

    // Now a1 | b1 a2 b2 (d2 in stored order): closing b1 shows a2 below it.
    act(cx, &|this, w, cx| this.show_tab(&b1, w, cx));
    act(cx, &|this, w, cx| this.close_tab_now(&b1, w, cx));
    assert_eq!(front(cx), a2);
}

/// An automatic colour stays with its connection when another one goes or gets a colour.
#[gpui_kit::test]
fn a_connection_keeps_its_automatic_colour(cx: &mut TestAppContext) {
    let conns = ["d1", "d2", "d3"].map(|id| sqlite(id, id, Env::Dev));
    let (h, l) = locus(cx, 1300., conns.into(), &["d1", "d2", "d3"], Some("d1"));
    let colors = |cx: &mut TestAppContext| {
        frame(cx, h);
        cx.update(|cx| ["d2", "d3"].map(|id| l.read(cx).conn_color(id, cx)))
    };
    let before = colors(cx);
    assert_ne!(before[0], before[1]);
    cx.update(|cx| l.update(cx, |this, cx| this.delete_connection("d1", cx)));
    assert_eq!(colors(cx), before);
    cx.update(|cx| {
        l.update(cx, |this, cx| {
            this.conns[0].color = Some("#d02020".into());
            cx.notify();
        })
    });
    let after = colors(cx);
    assert_ne!(after[0], before[0]);
    assert_eq!(after[1], before[1]);
}

/// Headers need two connections to tell apart; without them a Production tab has its own tag.
#[gpui_kit::test]
fn one_connection_has_no_header_and_production_is_always_named(cx: &mut TestAppContext) {
    let (h, l) = locus(
        cx,
        1300.,
        vec![
            sqlite("p1", "live", Env::Prod),
            sqlite("d1", "demo", Env::Dev),
        ],
        &["p1", "d1"],
        Some("p1"),
    );
    let act = |cx: &mut TestAppContext,
               f: &dyn Fn(&mut Locus, &mut Window, &mut Context<Locus>)| {
        in_window(cx, h, |window, cx| {
            l.update(cx, |this, cx| f(this, window, cx))
        });
        frame(cx, h);
    };
    // (headers, PROD tags in the tab list)
    let shown = |cx: &mut TestAppContext| {
        in_window(cx, h, |w, _| {
            let heads = (0..4usize).filter(|i| w.try_find(("tab-group", *i)).is_some());
            (heads.count(), w.find_all("tab-prod").len())
        })
    };
    assert_eq!(shown(cx), (0, 1));
    // A tab without a connection needs no headers either.
    act(cx, &|this, w, cx| this.new_tab_on(None, w, cx));
    assert_eq!(shown(cx), (0, 1));
    act(cx, &|this, w, cx| this.new_tab_on(Some("d1".into()), w, cx));
    // Production, demo, no connection; the tag is in the header alone.
    assert_eq!(shown(cx), (3, 1));
    act(cx, &|this, _, cx| this.toggle_tabs_by_conn(cx));
    assert_eq!(shown(cx), (0, 1));
}

/// A tab is dropped within its own connection; one that is pinned or in a split anywhere.
#[test]
fn a_dragged_tab_fits_its_own_connection() {
    let drag = |conn: Option<&str>, free| TabDrag {
        id: "t".into(),
        title: "t".into(),
        conn: None,
        marker: Default::default(),
        conn_id: conn.map(str::to_string),
        free,
    };
    assert!(drag(Some("d1"), false).fits(Some("d1")));
    assert!(!drag(Some("d1"), false).fits(Some("d2")));
    assert!(!drag(Some("d1"), false).fits(Some("")));
    assert!(drag(None, false).fits(Some("")));
    assert!(drag(Some("d1"), false).fits(None));
    assert!(drag(Some("d1"), true).fits(Some("d2")));
}

/// Ids of the unpinned tab rows on screen.
fn rows_on_screen(l: &Entity<Locus>, cx: &mut TestAppContext, h: AnyWindowHandle) -> Vec<String> {
    let ids = listed(l, cx);
    in_window(cx, h, |w, _| {
        let shown = |id: &String| {
            let row = SharedString::from(format!("tab-{id}"));
            !w.find_all(row).is_empty()
        };
        ids.into_iter().filter(shown).collect()
    })
}

#[gpui_kit::test]
fn tab_search_finds_by_title_and_enter_opens_the_match(cx: &mut TestAppContext) {
    let (h, l, before, [a, b], _) = open_two(cx, None);
    cx.update(|cx| {
        let tab = l.read(cx).space().tab(&a, cx).unwrap();
        tab.update(cx, |t, _| t.title = Some("Orders".into()));
    });
    let search = |cx: &mut TestAppContext, text: &'static str| {
        in_window(cx, h, |window, cx| {
            l.update(cx, |this, cx| {
                if this.tab_search.is_none() {
                    this.toggle_tab_search(window, cx);
                }
                let input = this.tab_search.as_ref().unwrap().0.clone();
                input.update(cx, |s, cx| {
                    s.set_value("", window, cx);
                    s.insert(text, window, cx);
                });
            })
        });
        frame(cx, h);
    };
    search(cx, "nothing like it");
    assert!(rows_on_screen(&l, cx, h).is_empty());
    search(cx, "orde");
    assert_eq!(rows_on_screen(&l, cx, h), vec![a.clone()]);
    cx.update_window(h, |_, window, cx| {
        window.dispatch_keystroke(Keystroke::parse("enter").unwrap(), cx)
    })
    .unwrap();
    frame(cx, h);
    assert_eq!(cx.update(|cx| l.read(cx).space().focused_tab_id()), a);
    let mut all = before;
    all.extend([a, b]);
    assert_eq!(rows_on_screen(&l, cx, h), all, "the search is closed");

    search(cx, "orde");
    cx.update_window(h, |_, window, cx| {
        window.dispatch_keystroke(Keystroke::parse("escape").unwrap(), cx)
    })
    .unwrap();
    frame(cx, h);
    assert!(cx.update(|cx| l.read(cx).tab_search.is_none()));
    assert_eq!(rows_on_screen(&l, cx, h), all);
}

#[gpui_kit::test]
fn side_areas_slide_and_end_at_their_width(cx: &mut TestAppContext) {
    let (h, l) = locus(
        cx,
        1300.,
        vec![sqlite("d1", "demo", Env::Dev)],
        &["d1"],
        Some("d1"),
    );
    cx.update(|cx| crate::ui::theme::set_reduce_motion(false, cx));
    let left = |cx: &mut TestAppContext| {
        frame(cx, h);
        in_window(cx, h, |w, _| {
            f32::from(w.find("crumb-title").bounds().left())
        })
    };
    // The first frame with motion on starts at rest.
    let open = left(cx);
    l.update(cx, |l, cx| l.set_sidebar_mode(SidebarMode::Hidden, cx));
    left(cx);
    cx.executor().advance_clock(Duration::from_millis(40));
    let moving = left(cx);
    cx.executor().advance_clock(Duration::from_millis(400));
    let shut = left(cx);
    assert!(shut < moving && moving < open, "{open} > {moving} > {shut}");
    let drawn = in_window(cx, h, |w, _| !w.find_all("conns-toggle").is_empty());
    assert!(!drawn, "a hidden sidebar is not drawn");
    l.update(cx, |l, cx| l.set_sidebar_mode(SidebarMode::Full, cx));
    left(cx);
    cx.executor().advance_clock(Duration::from_millis(400));
    assert_eq!(left(cx), open);
}

#[gpui_kit::test]
fn an_open_settings_page_follows_a_change_made_elsewhere(cx: &mut TestAppContext) {
    let (h, l) = locus(cx, 1300., vec![], &[], None);
    in_window(cx, h, |window, cx| {
        l.update(cx, |l, cx| l.open_settings(window, cx))
    });
    let top = |cx: &mut TestAppContext| {
        frame(cx, h);
        in_window(cx, h, |w, _| w.find("newtab-top").selected())
    };
    assert_eq!(top(cx), Some(false));
    cx.update(|cx| {
        let mut s = crate::settings::get(cx).clone();
        s.new_tab_position = Some("top".into());
        cx.set_global(crate::settings::AppSettings(s));
    });
    assert_eq!(top(cx), Some(true));
}
