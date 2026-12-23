//! Labels for header, toolbar and segment rows, set on one shared baseline.
//!
//! GPUI centres a line's ascent + descent in its line box, and on Windows those
//! come from DirectWrite's line metrics, which include the fallback font. A label
//! with CJK characters ("手動") therefore sits about 2 px off a Latin one, and a
//! 13 px label off a 14 px one, even when both are centred in the same row.
//!
//! [`bar_text`] gives every label the same even line box ([`line_height`]) and moves it by
//! whole pixels so its baseline lands on the pixel row of a body-size Latin label's. The app's root render
//! (which has the window) calls [`measure`] each frame to record the metrics;
//! `bar_text` only reads them, so it works in any render function.
use crate::scale::{H_BADGE, TX_BASE, TX_MD, TX_MONO, TX_SM, TX_TINY, TX_XS, text_rem};
use gpui_kit::base::TestTextExt as _;
use gpui_kit::component::ActiveTheme as _;
use gpui_kit::*;
use std::collections::HashMap;

/// The interface font size against the default one.
fn zoom(cx: &App) -> f32 {
    f32::from(cx.theme().font_size) / TX_BASE
}

/// Line box of every bar label: 20 px, 16 for the smallest interface font. A multiple of 4,
/// like the rows (20 / 24 / 28), so a centred label starts on a whole device pixel at 150 %
/// too. Never higher than the lowest row.
pub fn line_height(cx: &App) -> Pixels {
    px(((H_BADGE * zoom(cx) / 4.0).round() * 4.0).min(H_BADGE))
}

/// Sizes measured up front; any other size falls back to the nearest one.
const SIZES: [f32; 6] = [TX_TINY, TX_XS, TX_MONO, TX_SM, TX_BASE, TX_MD];

/// Which fonts a line uses, as DirectWrite measures it.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Mix {
    Latin,
    Wide,
    Mixed,
}

impl Mix {
    fn of(s: &str) -> Mix {
        let wide = s.chars().any(is_wide);
        let narrow = s.chars().any(|c| !is_wide(c) && !c.is_whitespace());
        match (wide, narrow) {
            (false, _) => Mix::Latin,
            (true, false) => Mix::Wide,
            (true, true) => Mix::Mixed,
        }
    }

    fn sample(self) -> &'static str {
        match self {
            Mix::Latin => "Hxg",
            Mix::Wide => "中文",
            Mix::Mixed => "H中",
        }
    }
}

/// CJK, kana, hangul and full-width forms: the characters the UI font lacks.
fn is_wide(c: char) -> bool {
    matches!(c as u32, 0x2E80..=0xA4CF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFFEF)
}

/// `(ascent - descent) / 2` per (size × 2, mono, mix): how far below the line box's
/// centre the baseline falls.
#[derive(Default, PartialEq)]
struct BarMetrics {
    half: HashMap<(u32, bool, Mix), f32>,
    /// Window scale factor: glyphs snap to device pixels.
    scale: f32,
}

impl Global for BarMetrics {}

fn key(size: f32) -> u32 {
    (size * 2.0).round() as u32
}

/// Records the line metrics of the UI and mono fonts. Cheap after the first frame
/// (GPUI caches the line layouts); the global changes only when the fonts do.
pub fn measure(window: &mut Window, cx: &mut App) {
    let families = [
        (false, cx.theme().font_family.clone()),
        (true, crate::theme::ui_mono(cx)),
    ];
    let zoom = zoom(cx);
    let mut m = HashMap::new();
    for (mono, family) in families {
        for size in SIZES {
            for mix in [Mix::Latin, Mix::Wide, Mix::Mixed] {
                let s = mix.sample();
                let run = TextRun {
                    len: s.len(),
                    font: font(family.clone()),
                    color: Hsla::default(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let l = window
                    .text_system()
                    .layout_line(s, px(size * zoom), &[run], None);
                m.insert(
                    (key(size), mono, mix),
                    f32::from(l.ascent - l.descent) / 2.0,
                );
            }
        }
    }
    let m = BarMetrics {
        half: m,
        scale: window.scale_factor(),
    };
    if cx.try_global::<BarMetrics>() != Some(&m) {
        cx.set_global(m);
    }
}

/// How far to move a label down so its baseline meets the shared one.
fn nudge(text: &str, size: f32, mono: bool, cx: &App) -> f32 {
    let Some(BarMetrics { half: m, scale }) = cx.try_global::<BarMetrics>() else {
        return 0.0;
    };
    let size = SIZES
        .iter()
        .copied()
        .min_by(|a, b| (a - size).abs().total_cmp(&(b - size).abs()))
        .unwrap_or(TX_BASE);
    let base = m.get(&(key(TX_BASE), false, Mix::Latin)).copied();
    let own = m.get(&(key(size), mono, Mix::of(text))).copied();
    match (base, own) {
        // The box starts on a whole pixel and GPUI rounds the glyph baseline to
        // the nearest device pixel, so compare the rounded baselines: a
        // fractional nudge would be rounded away by layout.
        (Some(b), Some(o)) => {
            let s = *scale;
            let mid = f32::from(line_height(cx)) / 2.0;
            let snap = |half: f32| ((mid + half) * s - 0.5).ceil();
            (snap(b) - snap(o)) / s
        }
        _ => 0.0,
    }
}

/// A bar label: a `Div` that UI tests can find by its text (`test_text`; plain
/// `Div` outside test builds). Under `#[cfg(any(test, feature = "test-support"))]`, records its intentional
/// baseline nudge (`dy`) so `ui_inspect` can separate baseline alignment from
/// unintended off-centre layout.
#[cfg(not(any(test, feature = "test-support")))]
pub type BarText = gpui_kit::base::ObservedTextElement<Div>;

/// A bar label, carrying its nudge for the UI tests.
#[cfg(any(test, feature = "test-support"))]
pub struct BarText {
    inner: gpui_kit::base::ObservedTextElement<Div>,
    dy: f32,
}

#[cfg(any(test, feature = "test-support"))]
impl Styled for BarText {
    fn style(&mut self) -> &mut gpui_kit::StyleRefinement {
        self.inner.style()
    }
}

#[cfg(any(test, feature = "test-support"))]
impl ParentElement for BarText {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.inner.extend(elements);
    }
}

#[cfg(any(test, feature = "test-support"))]
impl IntoElement for BarText {
    type Element = inspect::BarTextElement;

    fn into_element(self) -> Self::Element {
        inspect::BarTextElement {
            inner: self.inner.into_any_element(),
            dy: self.dy,
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
mod inspect {
    use super::*;
    use gpui_kit::base::test_support::{TextSnapshot, texts};
    use std::cell::RefCell;

    #[derive(Clone, Copy, PartialEq, Eq, Hash)]
    struct Key(u64);

    fn key_of(path: &[String], text: &str, b: Bounds<Pixels>) -> Key {
        use std::hash::{Hash as _, Hasher as _};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        path.hash(&mut h);
        text.hash(&mut h);
        let q = |p: Pixels| (f32::from(p) * 100.0).round() as i32;
        (
            q(b.origin.x),
            q(b.origin.y),
            q(b.size.width),
            q(b.size.height),
        )
            .hash(&mut h);
        Key(h.finish())
    }

    thread_local! {
        static NUDGES: RefCell<HashMap<Key, f32>> = RefCell::new(HashMap::new());
    }

    fn record(t: &TextSnapshot, dy: f32) {
        let path: Vec<String> = t.path().iter().map(|id| id.to_string()).collect();
        let k = key_of(&path, t.text(), t.bounds());
        NUDGES.with(|n| n.borrow_mut().insert(k, dy));
    }

    pub fn recorded_nudge(path: &[String], text: &str, bounds: Bounds<Pixels>) -> f32 {
        let k = key_of(path, text, bounds);
        NUDGES.with(|n| n.borrow().get(&k).copied().unwrap_or(0.0))
    }

    pub struct BarTextElement {
        pub(super) inner: AnyElement,
        pub(super) dy: f32,
    }

    impl IntoElement for BarTextElement {
        type Element = Self;

        fn into_element(self) -> Self::Element {
            self
        }
    }

    impl Element for BarTextElement {
        type RequestLayoutState = ();
        type PrepaintState = ();

        fn id(&self) -> Option<ElementId> {
            None
        }

        fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
            None
        }

        fn request_layout(
            &mut self,
            _id: Option<&GlobalElementId>,
            _inspector_id: Option<&gpui_kit::InspectorElementId>,
            window: &mut Window,
            cx: &mut App,
        ) -> (LayoutId, Self::RequestLayoutState) {
            (self.inner.request_layout(window, cx), ())
        }

        fn prepaint(
            &mut self,
            _id: Option<&GlobalElementId>,
            _inspector_id: Option<&gpui_kit::InspectorElementId>,
            _bounds: Bounds<Pixels>,
            _request: &mut Self::RequestLayoutState,
            window: &mut Window,
            cx: &mut App,
        ) {
            self.inner.prepaint(window, cx);
        }

        fn paint(
            &mut self,
            _id: Option<&GlobalElementId>,
            _inspector_id: Option<&gpui_kit::InspectorElementId>,
            _bounds: Bounds<Pixels>,
            _request: &mut Self::RequestLayoutState,
            _prepaint: &mut Self::PrepaintState,
            window: &mut Window,
            cx: &mut App,
        ) {
            let before = texts(window).len();
            self.inner.paint(window, cx);
            let all = texts(window);
            if self.dy != 0.0 {
                for t in all.iter().skip(before) {
                    record(t, self.dy);
                }
            }
        }
    }
}

/// The baseline nudge of the bar label painted at `bounds`, 0 for any other text.
#[cfg(any(test, feature = "test-support"))]
pub fn recorded_nudge(path: &[String], text: &str, bounds: Bounds<Pixels>) -> f32 {
    inspect::recorded_nudge(path, text, bounds)
}

fn wrap_bar_text(inner: gpui_kit::base::ObservedTextElement<Div>, _dy: f32) -> BarText {
    #[cfg(not(any(test, feature = "test-support")))]
    {
        inner
    }
    #[cfg(any(test, feature = "test-support"))]
    {
        BarText { inner, dy: _dy }
    }
}

/// A one-line label for a bar: `size` px text in a [`line_height`] line box, on the
/// shared baseline. Add `.min_w_0().truncate()` where it may shrink.
pub fn bar_text(text: impl Into<SharedString>, size: f32, cx: &App) -> BarText {
    let text = text.into();
    let dy = nudge(&text, size, false, cx);
    let inner = div()
        .relative()
        .top(px(dy))
        .text_size(text_rem(size))
        .line_height(line_height(cx))
        .whitespace_nowrap()
        .child(text.clone())
        .test_text(text);
    wrap_bar_text(inner, dy)
}

/// [`bar_text`] in the mono font (shortcut hints).
pub fn bar_mono(text: impl Into<SharedString>, size: f32, cx: &App) -> BarText {
    let text = text.into();
    let dy = nudge(&text, size, true, cx);
    let inner = div()
        .relative()
        .top(px(dy))
        .text_size(text_rem(size))
        .line_height(line_height(cx))
        .whitespace_nowrap()
        .font_family(crate::theme::ui_mono(cx))
        .child(text.clone())
        .test_text(text);
    wrap_bar_text(inner, dy)
}

#[cfg(test)]
mod tests {
    use super::Mix;

    #[test]
    fn mix_follows_the_characters() {
        assert_eq!(Mix::of("Explain"), Mix::Latin);
        assert_eq!(Mix::of("手動"), Mix::Wide);
        assert_eq!(Mix::of("已連線 · 9 ms"), Mix::Mixed);
        assert_eq!(Mix::of("15 分鐘"), Mix::Mixed);
        assert_eq!(Mix::of("直到中斷連線"), Mix::Wide);
    }
}
