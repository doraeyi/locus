//! Settings › Fonts: family and size of the SQL editor, the result grid and the interface,
//! each with a line of preview. A family is picked from the installed ones, drawn in itself.
use super::*;
use crate::shell::theme as th;
use gpui_kit::component::IndexPath;
use gpui_kit::component::ThemeStyled as _;
use gpui_kit::component::list::{List, ListDelegate, ListEvent, ListItem, ListState};
use gpui_kit::component::popover::Popover;
use std::cell::Cell;
use std::ops::RangeInclusive;

/// Families without letters: a name drawn in one cannot be read, nor can anything else.
const SYMBOL_FONTS: &[&str] = &[
    "Bookshelf Symbol 7",
    "HoloLens MDL2 Assets",
    "Marlett",
    "MS Outlook",
    "MS Reference Specialty",
    "MT Extra",
    "Segoe Fluent Icons",
    "Segoe MDL2 Assets",
    "Symbol",
    "Webdings",
    "Wingdings",
    "Wingdings 2",
    "Wingdings 3",
];

/// A place with its own font.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Place {
    Editor,
    Grid,
    Ui,
}

pub(crate) const PLACES: [Place; 3] = [Place::Editor, Place::Grid, Place::Ui];

impl Place {
    fn key(self) -> &'static str {
        match self {
            Place::Editor => "editor",
            Place::Grid => "grid",
            Place::Ui => "ui",
        }
    }

    fn text(self, what: &str) -> String {
        let k = format!("font.{}_{what}", self.key());
        t!(&k).into_owned()
    }

    fn family(self, s: &Settings) -> Option<&str> {
        match self {
            Place::Editor => s.editor_font.as_deref(),
            Place::Grid => s.grid_font.as_deref(),
            Place::Ui => s.ui_font.as_deref(),
        }
    }

    fn set_family(self, s: &mut Settings, v: Option<String>) {
        *match self {
            Place::Editor => &mut s.editor_font,
            Place::Grid => &mut s.grid_font,
            Place::Ui => &mut s.ui_font,
        } = v;
    }

    /// (size in use, whether the user picked it, sizes allowed)
    fn size(self, s: &Settings) -> (f32, bool, RangeInclusive<f32>) {
        match self {
            Place::Editor => (
                s.editor_font_size(),
                s.editor_font_size.is_some(),
                locus_settings::EDITOR_FONT_SIZES,
            ),
            Place::Grid => (
                s.grid_font_size(),
                s.grid_font_size.is_some(),
                locus_settings::GRID_FONT_SIZES,
            ),
            Place::Ui => (
                s.ui_font_size(),
                s.font_size.is_some(),
                locus_settings::UI_FONT_SIZES,
            ),
        }
    }

    fn set_size(self, s: &mut Settings, v: Option<f32>) {
        *match self {
            Place::Editor => &mut s.editor_font_size,
            Place::Grid => &mut s.grid_font_size,
            Place::Ui => &mut s.font_size,
        } = v;
    }

    /// The family drawn now.
    fn used(self, cx: &App) -> SharedString {
        match self {
            Place::Editor => cx.theme().mono_font_family.clone(),
            Place::Grid => th::grid_font(cx),
            Place::Ui => cx.theme().font_family.clone(),
        }
    }

    /// The family "Automatic" stands for.
    fn automatic(self, cx: &App) -> SharedString {
        let (ui, mono) = th::fonts(cx).clone();
        match self {
            Place::Editor => mono.unwrap_or_else(|| self.used(cx)),
            Place::Grid => Place::Ui.used(cx),
            Place::Ui => ui.unwrap_or_else(|| self.used(cx)),
        }
    }
}

/// Families to choose from: installed, with letters, and not the "@" ones for vertical text.
fn families(cx: &App) -> impl Iterator<Item = &'static str> {
    th::installed_fonts(cx)
        .iter()
        .map(String::as_str)
        .filter(|n| !n.starts_with(['@', '.']) && !SYMBOL_FONTS.contains(n))
}

/// Whether a narrow and a wide letter of `family` take the same room.
fn is_mono(family: &str, window: &Window) -> bool {
    let width = |s: &str| {
        let run = TextRun {
            len: s.len(),
            font: gpui_kit::font(SharedString::from(family.to_string())),
            color: Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window
            .text_system()
            .layout_line(s, px(100.), &[run], None)
            .width
    };
    (width("i") - width("W")).abs() < px(0.5)
}

/// The list in the popover; row 0 is "Automatic" while nothing is searched.
pub(crate) struct FontList {
    place: Place,
    all: Vec<&'static str>,
    /// Monospaced ones of `all`, found when the editor's list first opens.
    mono: Option<Vec<&'static str>>,
    mono_only: bool,
    query: String,
    rows: Vec<Option<&'static str>>,
    current: Option<String>,
    selected: Option<IndexPath>,
}

impl FontList {
    fn new(place: Place, all: Vec<&'static str>) -> Self {
        Self {
            place,
            all,
            mono: None,
            mono_only: place == Place::Editor,
            query: String::new(),
            rows: Vec::new(),
            current: None,
            selected: None,
        }
    }

    fn filter(&mut self) {
        let from = match &self.mono {
            Some(m) if self.mono_only => m,
            _ => &self.all,
        };
        let auto = self.query.is_empty().then_some(None);
        self.rows = auto
            .into_iter()
            .chain(
                from.iter()
                    .filter(|n| n.to_lowercase().contains(&self.query))
                    .map(|n| Some(*n)),
            )
            .collect();
    }
}

impl ListDelegate for FontList {
    type Item = ListItem;

    fn perform_search(
        &mut self,
        query: &str,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) -> Task<()> {
        self.query = query.trim().to_lowercase();
        self.filter();
        Task::ready(())
    }

    fn items_count(&self, _: usize, _: &App) -> usize {
        self.rows.len()
    }

    fn render_item(
        &mut self,
        ix: IndexPath,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> Option<Self::Item> {
        let name = *self.rows.get(ix.row)?;
        let on = name == self.current.as_deref();
        let t = th::tokens(cx);
        let (label, family) = match name {
            Some(n) => (n.to_string(), SharedString::from(n)),
            None => {
                let auto = self.place.automatic(cx);
                (
                    t!("font.auto_is", name = auto.to_string()).into_owned(),
                    cx.theme().font_family.clone(),
                )
            }
        };
        Some(
            ListItem::new(("font", ix.row))
                .accessibility_label(label.clone())
                .confirmed(on)
                .rounded(px(R_SM))
                .h(px(H_CONTROL))
                .py_0()
                .px(px(S4))
                .child(
                    h_flex()
                        .w_full()
                        .h(px(H_CONTROL))
                        .min_w_0()
                        // Some fonts are much taller than their size.
                        .overflow_hidden()
                        .items_center()
                        .gap(px(S3))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(family)
                                .text_size(text_rem(TX_BASE))
                                .line_height(px(H_CONTROL))
                                .child(label),
                        )
                        .children(
                            on.then(|| Icon::new(IconName::Check).size(px(12.)).text_color(t.tx3)),
                        ),
                ),
        )
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<ListState<Self>>,
    ) -> impl IntoElement {
        div()
            .w_full()
            .p(px(S6))
            .text_size(text_rem(TX_SM))
            .text_color(th::tokens(cx).tx3)
            .text_center()
            .child(t!("font.no_match").into_owned())
    }

    fn set_selected_index(
        &mut self,
        ix: Option<IndexPath>,
        _: &mut Window,
        _: &mut Context<ListState<Self>>,
    ) {
        self.selected = ix;
    }
}

/// The font list of one place and whether its popover is open.
pub(crate) struct FontPicker {
    list: Entity<ListState<FontList>>,
    open: Rc<Cell<bool>>,
    _sub: Subscription,
}

impl FontPicker {
    pub(super) fn new(place: Place, window: &mut Window, cx: &mut Context<SettingsPage>) -> Self {
        let all = families(cx).collect();
        let list =
            cx.new(|cx| ListState::new(FontList::new(place, all), window, cx).searchable(true));
        let open = Rc::new(Cell::new(false));
        let sub = cx.subscribe_in(&list, window, {
            let open = open.clone();
            move |this, list, ev: &ListEvent, _, cx| {
                if let ListEvent::Confirm(ix) = ev
                    && let Some(name) = list.read(cx).delegate().rows.get(ix.row).copied()
                {
                    open.set(false);
                    this.change(|s| place.set_family(s, name.map(str::to_string)), cx);
                }
            }
        });
        Self {
            list,
            open,
            _sub: sub,
        }
    }
}

/// Fills the list for the popover that opens: monospaced fonts found, no search, the font in
/// use selected and in view.
fn show_list(list: &Entity<ListState<FontList>>, window: &mut Window, cx: &mut App) {
    let current = {
        let place = list.read(cx).delegate().place;
        place
            .family(crate::settings::get(cx))
            .map(|n| n.to_string())
    };
    list.update(cx, |l, cx| {
        let d = l.delegate_mut();
        if d.place == Place::Editor && d.mono.is_none() {
            d.mono = Some(
                d.all
                    .iter()
                    .copied()
                    .filter(|n| is_mono(n, window))
                    .collect(),
            );
        }
        // A proportional font in use would be missing from the short list.
        if let (Some(m), Some(c)) = (&d.mono, &current)
            && d.all.contains(&c.as_str())
            && !m.contains(&c.as_str())
        {
            d.mono_only = false;
        }
        d.current = current;
        d.query.clear();
        d.filter();
        let row = d.rows.iter().position(|r| *r == d.current.as_deref());
        l.set_query("", window, cx);
        let ix = IndexPath::default().row(row.unwrap_or(0));
        l.set_selected_index(Some(ix), window, cx);
        l.scroll_to_item(ix, ScrollStrategy::Center, window, cx);
    });
}

impl SettingsPage {
    /// Saves a change and applies it everywhere.
    fn change(&mut self, f: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        crate::settings::update(cx, f);
        self.s = crate::settings::get(cx).clone();
        cx.emit(SettingsPageEvent::Changed);
        cx.notify();
    }

    /// Rows of Settings › Fonts that match the search `q`.
    pub(super) fn font_rows(&self, q: &str, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let t = th::tokens(cx);
        let mut rows = Vec::new();
        for (i, place) in PLACES.into_iter().enumerate() {
            let id = 3000 + i * 10;
            let (name, desc) = (place.text("name"), place.text("desc"));
            let lig = place == Place::Editor;
            let lig_text = t!("font.ligatures").into_owned();
            if !q.is_empty() && !matches_query(&format!("{name} {desc} {lig_text}"), q) {
                continue;
            }
            rows.push(
                div()
                    .when(!rows.is_empty(), |d| d.pt(px(S7)))
                    .text_size(text_rem(TX_MD))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(t.tx1)
                    .child(name)
                    .into_any_element(),
            );
            let missing = place
                .family(&self.s)
                .filter(|n| {
                    !th::installed_fonts(cx)
                        .iter()
                        .any(|i| i.eq_ignore_ascii_case(n))
                })
                .map(|n| {
                    t!("font.missing", name = n, used = place.used(cx).to_string()).into_owned()
                });
            rows.push(self.row(
                id,
                t!("font.family").into_owned(),
                missing.unwrap_or(desc),
                self.font_button(place, i, cx),
                cx,
            ));
            rows.push(self.row(
                id + 1,
                t!("font.size").into_owned(),
                String::new(),
                self.size_stepper(place, cx),
                cx,
            ));
            if lig {
                rows.push(self.row(
                    id + 2,
                    lig_text,
                    t!("font.ligatures_desc").into_owned(),
                    self.controls(Ctl::Ligatures, cx),
                    cx,
                ));
            }
            rows.push(self.preview(place, cx));
        }
        rows
    }

    /// "Back to default", only there when the value is not the default.
    fn reset_button(
        id: String,
        changed: bool,
        reset: impl Fn(&mut Settings) + 'static,
        cx: &mut Context<Self>,
    ) -> Option<btn::Btn> {
        changed.then(|| {
            btn::icon(SharedString::from(id), crate::shell::icons::icon("undo"))
                .compact()
                .tooltip(t!("font.reset").into_owned())
                .on_click(cx.listener(move |this, _, _, cx| this.change(&reset, cx)))
        })
    }

    fn font_button(&self, place: Place, i: usize, cx: &mut Context<Self>) -> AnyElement {
        let picker = &self.fonts[i];
        let label = match place.family(&self.s) {
            Some(n) => n.to_string(),
            None => t!("font.auto_is", name = place.automatic(cx).to_string()).into_owned(),
        };
        let (list, open) = (picker.list.clone(), picker.open.clone());
        let key = place.key();
        let mono_only = list.read(cx).delegate().mono_only;
        let search = t!("font.search").into_owned();
        let pop = Popover::new(SharedString::from(format!("font-pop-{key}")))
            .anchor(Anchor::TopRight)
            .offset(px(S1))
            .appearance(false)
            .open(open.get())
            .track_focus(&list.focus_handle(cx))
            .on_open_change({
                let (list, open) = (list.clone(), open.clone());
                move |next, window, cx| {
                    open.set(*next);
                    if *next {
                        show_list(&list, window, cx);
                    }
                    cx.refresh_windows();
                }
            })
            .trigger(
                btn::secondary(SharedString::from(format!("font-{key}")))
                    .label(label)
                    .dropdown_caret(true),
            )
            .content(move |_, _, cx| {
                let toggle = (place == Place::Editor).then(|| {
                    let list = list.clone();
                    div().p(px(S2)).child(
                        toggle::checkbox("font-mono-only")
                            .label(t!("font.mono_only").into_owned())
                            .checked(mono_only)
                            .on_change(move |on, _, cx| {
                                list.update(cx, |l, cx| {
                                    let d = l.delegate_mut();
                                    d.mono_only = *on;
                                    d.filter();
                                    cx.notify();
                                });
                                cx.refresh_windows();
                            }),
                    )
                });
                v_flex()
                    .id(SharedString::from(format!("font-menu-{key}")))
                    .test_support()
                    .w(px(300.))
                    .popover_style(cx)
                    .child(
                        List::new(&list)
                            .search_placeholder(search.clone())
                            .max_h(px(320.))
                            .paddings(Edges::all(px(S2))),
                    )
                    .children(toggle)
            });
        h_flex()
            .gap(px(S3))
            .items_center()
            .children(Self::reset_button(
                format!("font-reset-{key}"),
                place.family(&self.s).is_some(),
                move |s| place.set_family(s, None),
                cx,
            ))
            .child(pop)
            .into_any_element()
    }

    /// `−  14 px  +`
    fn size_stepper(&self, place: Place, cx: &mut Context<Self>) -> AnyElement {
        let (size, picked, range) = place.size(&self.s);
        let key = place.key();
        let step = |name: &str, icon: &'static str, tip: &str, to: f32, cx: &mut Context<Self>| {
            btn::icon(
                SharedString::from(format!("size-{name}-{key}")),
                crate::shell::icons::icon(icon),
            )
            .accessibility_label(tip.to_string())
            .disabled(!range.contains(&to))
            .on_click(
                cx.listener(move |this, _, _, cx| this.change(|s| place.set_size(s, Some(to)), cx)),
            )
        };
        let less = step("less", "minus", &t!("font.smaller"), size - 1.0, cx);
        let more = step("more", "plus", &t!("font.larger"), size + 1.0, cx);
        h_flex()
            .gap(px(S3))
            .items_center()
            .children(Self::reset_button(
                format!("size-reset-{key}"),
                picked,
                move |s| place.set_size(s, None),
                cx,
            ))
            .child(less)
            .child(
                div()
                    .id(SharedString::from(format!("size-{key}")))
                    .test_support()
                    .min_w(px(48.))
                    .text_center()
                    .text_size(text_rem(TX_SM))
                    .child(format!("{size} px")),
            )
            .child(more)
            .into_any_element()
    }

    /// A sample in the font, as the place draws it.
    fn preview(&self, place: Place, cx: &App) -> AnyElement {
        let t = th::tokens(cx);
        let (size, ..) = place.size(&self.s);
        let text = match place {
            Place::Editor => "SELECT id, 姓名 FROM 訂單 WHERE qty <> 0 -- 0O1lI",
            Place::Grid => "1024    王小明    2026-01-31 09:30    1,280.50",
            Place::Ui => "Locus 連線 Connections 查詢結果 123",
        };
        let sample = div()
            .id(SharedString::from(format!("font-preview-{}", place.key())))
            .test_support()
            .mt(px(S5))
            .px(px(S5))
            .py(px(S4))
            .rounded(px(R_MD))
            .bg(t.hv)
            .font_family(place.used(cx))
            .text_size(px(size))
            .line_height(relative(1.5))
            .whitespace_normal()
            .text_color(t.tx)
            .child(text);
        if place != Place::Ui && !(place == Place::Editor && self.s.editor_ligatures()) {
            th::no_ligatures(sample).into_any_element()
        } else {
            sample.into_any_element()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::prelude::v1::test;

    #[test]
    fn every_place_reads_and_resets_its_own_font() {
        let mut s = Settings::default();
        for p in PLACES {
            p.set_family(&mut s, Some(format!("{p:?}")));
            p.set_size(&mut s, Some(12.0));
        }
        for p in PLACES {
            assert_eq!(p.family(&s), Some(format!("{p:?}").as_str()));
            assert_eq!((p.size(&s).0, p.size(&s).1), (12.0, true));
            p.set_family(&mut s, None);
            p.set_size(&mut s, None);
            assert_eq!(p.family(&s), None);
            assert!(!p.size(&s).1);
            for what in ["name", "desc"] {
                assert!(!p.text(what).starts_with("font."), "{p:?} {what}");
            }
        }
    }

    #[test]
    fn the_list_offers_automatic_until_something_is_searched() {
        let mut l = FontList::new(Place::Editor, vec!["Arial", "Consolas"]);
        l.mono = Some(vec!["Consolas"]);
        l.filter();
        assert_eq!(l.rows, [None, Some("Consolas")]);
        l.mono_only = false;
        l.filter();
        assert_eq!(l.rows, [None, Some("Arial"), Some("Consolas")]);
        l.query = "ari".into();
        l.filter();
        assert_eq!(l.rows, [Some("Arial")]);
    }
}
