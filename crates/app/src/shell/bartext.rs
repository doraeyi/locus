//! Labels for header, toolbar and segment rows, set on one shared baseline.
//!
//! GPUI centres a line's ascent + descent in its line box, and on Windows those
//! come from DirectWrite's line metrics, which include the fallback font. A label
//! with CJK characters ("手動") therefore sits about 2 px off a Latin one, and a
//! 12 px label off a 13 px one, even when both are centred in the same row.
//!
//! [`bar_text`] gives every label the same even line box ([`LH_BAR`]) and moves it by
//! whole pixels so its baseline lands on the pixel row of a 13 px Latin label's. The shell's render
//! (which has the window) calls [`measure`] each frame to record the metrics;
//! `bar_text` only reads them, so it works in any render function.
use super::scale::{TX_BASE, TX_MD, TX_MONO, TX_SM, TX_XS};
use super::*;
use gpui_kit::base::TestTextExt as _;
use std::collections::HashMap;

/// Line box of every bar label. Even, so a label centred in an even row (20 / 24 / 28)
/// starts on a whole pixel.
pub(crate) const LH_BAR: f32 = 16.0;

/// Sizes measured up front; any other size falls back to the nearest one.
const SIZES: [f32; 6] = [10.5, TX_XS, TX_MONO, TX_SM, TX_BASE, TX_MD];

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
pub(crate) fn measure(window: &mut Window, cx: &mut App) {
    let families = [
        (false, cx.theme().font_family.clone()),
        (true, cx.theme().mono_font_family.clone()),
    ];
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
                let l = window.text_system().layout_line(s, px(size), &[run], None);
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
            let snap = |half: f32| ((LH_BAR / 2.0 + half) * s - 0.5).ceil();
            (snap(b) - snap(o)) / s
        }
        _ => 0.0,
    }
}

/// A bar label: a `Div` that UI tests can find by its text (`test_text`; plain
/// `Div` outside test builds).
pub(crate) type BarText = gpui_kit::base::ObservedTextElement<Div>;

/// A one-line label for a bar: `size` px text in a [`LH_BAR`] line box, on the
/// shared baseline. Add `.min_w_0().truncate()` where it may shrink.
pub(crate) fn bar_text(text: impl Into<SharedString>, size: f32, cx: &App) -> BarText {
    let text = text.into();
    let dy = nudge(&text, size, false, cx);
    div()
        .relative()
        .top(px(dy))
        .text_size(px(size))
        .line_height(px(LH_BAR))
        .whitespace_nowrap()
        .child(text.clone())
        .test_text(text)
}

/// [`bar_text`] in the mono font (shortcut hints).
pub(crate) fn bar_mono(text: impl Into<SharedString>, size: f32, cx: &App) -> BarText {
    let text = text.into();
    let dy = nudge(&text, size, true, cx);
    div()
        .relative()
        .top(px(dy))
        .text_size(px(size))
        .line_height(px(LH_BAR))
        .whitespace_nowrap()
        .font_family(cx.theme().mono_font_family.clone())
        .child(text.clone())
        .test_text(text)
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
