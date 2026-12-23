//! Spacing, size and type scale (UI audit section 2). All spacing values are
//! multiples of 2 on a 4 px base.
//!
//! Use the constants instead of literals: `.p(px(S6))`, `.gap(px(S4))`,
//! `.h(px(H_CONTROL))`, `.rounded(px(R_MD))`, `.text_size(text_rem(TX_SM))`.
//! Convert call sites file by file when you touch them; do not mass-replace
//! (Lucide icon sizes and the grid's own `ROW_H` are separate metrics).
//!
//! * Spacing: `S1` hairline gaps / seg padding, `S2` tight icon–label gap, `S3` control
//!   inner gap and pill `px`, `S4` default gap / input `px` / card gutter, `S5` section and
//!   dialog row gap / button `px`, `S6` panel padding / dialog field gap, `S7` page section
//!   gap / dialog body padding (the mock's 18–20), `S8` page outer padding.
//! * Heights: badges `H_BADGE` 20, compact buttons `H_COMPACT` 24, default buttons / inputs /
//!   selects `H_CONTROL` 28, sidebar / nav / history rows `H_ROW` 32, active tab `H_TAB`
//!   44, title bar `H_TITLEBAR` 36, status and prod bar `H_BAR` 28.
//! * Radii: `R_XS` kbd / badge / segmented item (4), `R_SM` buttons / icon buttons / inputs /
//!   selects / segmented outer (6), `R_MD` cards / popovers / rows / tabs (8),
//!   `R_LG` dialogs (12); `rounded_full` only for status dots and avatars.
//! * Text: 12 / 13 / 14 (body) / 15 / 17, mono 12.5 for code, 11 for badges and kbd. CJK text:
//!   12 minimum. Always through [`text_rem`], so it follows the font size in Settings.
//! * Widths: rail `W_RAIL` 40, dialogs `W_DLG_S` / `_M` / `_L` = 480 / 560 / 720.

/// Hairline gaps and segment padding.
pub const S1: f32 = 2.0;
/// Tight icon to label gap.
pub const S2: f32 = 4.0;
/// Control inner gap and pill padding.
pub const S3: f32 = 6.0;
/// Default gap and input padding.
pub const S4: f32 = 8.0;
/// Section and dialog row gap, button padding.
pub const S5: f32 = 12.0;
/// Panel padding and dialog field gap.
pub const S6: f32 = 16.0;
/// Page section gap and dialog body padding.
pub const S7: f32 = 24.0;
/// Page outer padding.
pub const S8: f32 = 32.0;

/// Height of a badge.
pub const H_BADGE: f32 = 20.0;
/// Height of a compact button.
pub const H_COMPACT: f32 = 24.0;
/// Height of a button, input or select.
pub const H_CONTROL: f32 = 28.0;
/// Height of a sidebar, nav or history row.
pub const H_ROW: f32 = 32.0;
/// Height of the title bar.
pub const H_TITLEBAR: f32 = 36.0;
/// Height of the status and Production bars.
pub const H_BAR: f32 = 28.0;
/// Height of the active tab.
pub const H_TAB: f32 = 44.0;

/// Radius of kbd, badge and segmented item.
pub const R_XS: f32 = 4.0;
/// Radius of buttons, inputs and selects.
pub const R_SM: f32 = 6.0;
/// Radius of cards, popovers, rows and tabs.
pub const R_MD: f32 = 8.0;
/// Radius of large panels and menus.
pub const R_LG: f32 = 12.0;
/// Dialogs, cards and the welcome card.
pub const R_XL: f32 = 16.0;

/// Badges and keyboard hints: Latin letters and digits only.
pub const TX_TINY: f32 = 11.0;
/// Text size 12.
pub const TX_XS: f32 = 12.0;
/// Text size 13.
pub const TX_SM: f32 = 13.0;
/// Body text size 14.
pub const TX_BASE: f32 = 14.0;
/// Text size 15.
pub const TX_MD: f32 = 15.0;
/// Text size 17.
pub const TX_LG: f32 = 17.0;
/// Mono size of code.
pub const TX_MONO: f32 = 12.5;

/// A text size that follows the interface font size in Settings. The `TX_*` values are the
/// sizes at the default one, [`TX_BASE`]; the window's rem is the size the user picked.
pub fn text_rem(size: f32) -> gpui_kit::Rems {
    gpui_kit::rems(size / TX_BASE)
}

/// Width of the right rail.
pub const W_RAIL: f32 = 40.0;
/// Width of a small dialog.
pub const W_DLG_S: f32 = 480.0;
/// Width of a medium dialog.
pub const W_DLG_M: f32 = 560.0;
/// Width of a large dialog.
pub const W_DLG_L: f32 = 720.0;

/// Right side panel (Schema): the user chose 264; the results toolbar drops to icons when narrow.
pub const W_RIGHT_PANEL: f32 = 264.0;
