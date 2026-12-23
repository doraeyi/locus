//! Text fields and text areas: the one place that decides how they look.
//!
//! A styled layer over the kit's `Input` / `Textarea`. Editing, focus, IME and the states
//! (`InputState`, `TextareaState`, `InputEvent`) are the kit's and callers use them directly.
//!
//! - [`field`]: the boxed one-line field, 28 px high; `.compact()` is the 24 px one for rows.
//! - [`search`]: a `field` with the search icon.
//! - [`bare`]: no frame, no padding, for a field inside a frame the caller draws.
//! - [`area`]: the multi-line box with the same frame; the caller sets its height.
//!
//! `Styled` calls on any of them (width, height, padding, text size, font) win over the look.
use crate::icons::icon;
use crate::scale::{H_COMPACT, H_CONTROL, R_SM, S4, TX_SM, text_rem};
use crate::theme;
use gpui_kit::component::StyledExt as _;
use gpui_kit::component::input::{Input, InputState, Textarea, TextareaState};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    App, ElementId, Entity, IntoElement, RenderOnce, StyleRefinement, Styled, Window, px,
};

/// The boxed one-line field.
pub fn field(state: &Entity<InputState>) -> Field {
    Field {
        input: Input::new(state),
        style: StyleRefinement::default(),
        frame: Frame::Boxed,
        search: false,
        disabled: false,
    }
}

/// A [`field`] with the search icon in front.
pub fn search(state: &Entity<InputState>) -> Field {
    Field {
        search: true,
        ..field(state)
    }
}

/// A field without a frame or padding, as high as its text and as wide as its parent.
pub fn bare(state: &Entity<InputState>) -> Field {
    Field {
        frame: Frame::Bare,
        ..field(state)
    }
}

/// The boxed multi-line field.
pub fn area(state: &Entity<TextareaState>) -> Area {
    Area(Textarea::new(state))
}

#[derive(Clone, Copy, PartialEq)]
enum Frame {
    Boxed,
    Compact,
    Bare,
}

/// A one-line field; made by [`field`], [`search`] or [`bare`].
#[derive(IntoElement)]
pub struct Field {
    input: Input,
    style: StyleRefinement,
    frame: Frame,
    search: bool,
    disabled: bool,
}

impl Field {
    /// The element id.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.input = self.input.id(id);
        self
    }

    /// The 24 px box with small text, for a field inside a row.
    pub fn compact(mut self) -> Self {
        self.frame = Frame::Compact;
        self
    }

    /// Dimmed and not editable.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Show a clear button while there is text.
    pub fn cleanable(mut self, cleanable: bool) -> Self {
        self.input = self.input.cleanable(cleanable);
        self
    }

    /// An element in front of the text.
    pub fn prefix(mut self, prefix: impl IntoElement) -> Self {
        self.input = self.input.prefix(prefix);
        self
    }

    /// Show the button that reveals a masked (password) value.
    pub fn mask_toggle(mut self) -> Self {
        self.input = self.input.mask_toggle();
        self
    }
}

impl Styled for Field {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

/// Fill, border and radius shared by the boxed fields. The kit tints the border with the
/// theme's focus colour while the field has focus.
fn frame<T: Styled>(element: T, cx: &App) -> T {
    let t = theme::tokens(cx);
    element
        .bg(t.hv)
        .border_1()
        .border_color(t.ln2)
        .rounded(px(R_SM))
}

impl RenderOnce for Field {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut input = self.input.disabled(self.disabled);
        if self.search {
            input = input.prefix(
                icon("search")
                    .size(px(14.))
                    .text_color(theme::tokens(cx).tx3),
            );
        }
        // `Styled::h`, not the kit's inherent `Input::h`, which only sizes multi-line fields.
        let mut input = match self.frame {
            Frame::Boxed => Styled::h(frame(input, cx), px(H_CONTROL))
                .px(px(S4))
                .py_0()
                .text_size(text_rem(TX_SM)),
            Frame::Compact => Styled::h(frame(input, cx), px(H_COMPACT))
                .px(px(S4))
                .py_0()
                .text_size(text_rem(TX_SM)),
            Frame::Bare => input
                .appearance(false)
                .bordered(false)
                .focus_bordered(false)
                .p_0()
                .text_size(text_rem(TX_SM))
                .h_auto()
                .w_full(),
        };
        // The fill above replaces the kit's disabled fill.
        input = input.when(self.disabled && self.frame != Frame::Bare, |this| {
            this.opacity(0.45)
        });
        input.refine_style(&self.style)
    }
}

/// A multi-line field; made by [`area`].
#[derive(IntoElement)]
pub struct Area(Textarea);

impl Area {
    /// Text that can be selected but not changed.
    pub fn readonly(mut self, readonly: bool) -> Self {
        self.0 = self.0.readonly(readonly);
        self
    }
}

impl Styled for Area {
    fn style(&mut self) -> &mut StyleRefinement {
        self.0.style()
    }
}

impl RenderOnce for Area {
    fn render(mut self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        // Under the caller's own styles.
        let own = std::mem::take(self.0.style());
        frame(self.0, cx)
            .text_size(text_rem(TX_SM))
            .refine_style(&own)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// The kit's controls that have a Locus one.
    const KIT: [&str; 7] = [
        "Input::new(",
        "Textarea::new(",
        "Checkbox::new(",
        "Radio::new(",
        "RadioGroup::new(",
        "Switch::new(",
        "Button::new(",
    ];

    /// Text fields, toggles and buttons are built in this crate, so that they all look
    /// the same: the crates that draw the interface must not build the kit's.
    #[test]
    fn kit_text_fields_are_only_built_in_ui() {
        fn scan(dir: &Path, files: &mut usize, found: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).expect("read source folder") {
                let path = entry.expect("read source entry").path();
                if path.is_dir() {
                    scan(&path, files, found);
                } else if path.extension().is_some_and(|e| e == "rs") {
                    *files += 1;
                    let text = std::fs::read_to_string(&path).expect("read source file");
                    for (n, line) in text.lines().enumerate() {
                        if KIT.iter().any(|k| line.contains(k)) {
                            found.push(format!("{}:{}", path.display(), n + 1));
                        }
                    }
                }
            }
        }
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut found = Vec::new();
        for name in ["app", "er-diagram"] {
            let mut files = 0;
            scan(&crates.join(name).join("src"), &mut files, &mut found);
            assert!(files > 0, "no source files in {name}");
        }
        assert!(
            found.is_empty(),
            "use the locus_ui control instead: {found:#?}"
        );
    }
}
