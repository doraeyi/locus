use super::*;

impl Render for Locus {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(f) = self.first_frame.take() {
            window.on_next_frame(f);
        }
        let theme = cx.theme().clone();
        let t = crate::shell::theme::tokens(cx);
        let look = self.space().look();
        crate::shell::style::set_space_look(look, cx);
        crate::shell::bartext::measure(window, cx);
        self.sync_space_appearance(window, cx);
        let mut bg = window_bg(look, cx);
        // Three colours: two gradient halves (GPUI gradients have two stops), drawn under
        // everything as the first child.
        let bg_layers = (bg.len() > 1).then(|| {
            bg.drain(..).fold(v_flex().absolute().inset_0(), |v, b| {
                v.child(div().flex_1().w_full().bg(b))
            })
        });
        let root_bg = bg.pop();
        self.sync_objects(cx);
        self.probe_conns(cx);
        self.sync_pages(cx);
        let mut counter = 0;
        let work = if self.space().zoomed() {
            // Maximised: only the focused pane, with the same header (restore button).
            self.render_pane(self.space().focused, &self.space().focused_tab_id(), cx)
        } else {
            self.render_layout(
                &self.space().layout,
                &mut counter,
                &self.space().id.to_string(),
                cx,
            )
        };
        // No connection yet: the welcome card, except over a page tab (Settings, History),
        // which works without one; the card itself links to Settings.
        let page_in_front = self.active_tab(cx).read(cx).pageslot.kind.is_some();
        let work = if self.space().connections.is_empty() && !page_in_front {
            self.render_welcome(cx)
        } else {
            work
        };
        let sidebar = (self.sidebar != SidebarMode::Hidden).then(|| self.render_sidebar(cx));
        // The main card: header, panes + right panel + rail, status bar.
        let card = self.render_main_card(work, cx);
        if window.focused(cx).is_none() {
            self.focus.focus(window, cx);
        }
        let root = v_flex().key_context("Workspace").track_focus(&self.focus);
        keymap::register(root, cx)
            .size_full()
            .relative()
            .when_some(root_bg, |d, b| d.bg(b))
            .children(bg_layers)
            .text_color(t.tx)
            .child(self.render_title_bar(cx))
            .children(self.render_space_popover(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .pr(px(scale::S4))
                    .pb(px(scale::S4))
                    .when(self.sidebar == SidebarMode::Hidden, |h| h.pl(px(scale::S4)))
                    .children(sidebar)
                    // Drag the sidebar edge: width is remembered; narrower than
                    // 140 px snaps to icons, wider again returns to full.
                    .when(self.sidebar != SidebarMode::Hidden, |h| {
                        h.child(
                            div()
                                .id("sidebar-edge")
                                .flex_none()
                                .w(px(6.))
                                .h_full()
                                .cursor(CursorStyle::ResizeLeftRight)
                                .hover(|s| s.bg(theme.border.opacity(0.6)))
                                .when(self.resizing_sidebar, |d| d.bg(theme.border))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.resizing_sidebar = true;
                                        cx.notify();
                                    }),
                                ),
                        )
                    })
                    .child(card),
            )
            // Last child: painted over the card (toasts are absolutely positioned).
            .child(self.toasts.clone())
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                this.on_window_mouse_move(ev, window, cx)
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.on_window_mouse_up(cx)),
            )
    }
}
impl Locus {
    /// The main card: header, panes with the right panel and rail, status bar.
    fn render_main_card(&self, work: AnyElement, cx: &mut Context<Self>) -> Stateful<Div> {
        let t = crate::shell::theme::tokens(cx);
        let look = self.space().look();
        v_flex()
            .id("main-card")
            .flex_1()
            .min_w_0()
            .h_full()
            .rounded(px(scale::R_LG))
            .bg(crate::shell::style::card_bg(look, cx))
            .border_1()
            .border_color(t.ring)
            .shadow(vec![BoxShadow {
                color: t.shadow,
                offset: point(px(0.), px(6.)),
                blur_radius: px(24.),
                spread_radius: px(0.),
                inset: false,
            }])
            .overflow_hidden()
            // A .csv / .xlsx file dropped on the window: import wizard on the active tab's connection.
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                let Some(file) = paths
                    .paths()
                    .iter()
                    .find(|p| locus_core::data_io::import::source::is_importable(p))
                    .cloned()
                else {
                    return;
                };
                if let Some(conn) = this.active_tab(cx).read(cx).conn_id.clone() {
                    this.open_import(conn, String::new(), None, Some(file), window, cx);
                }
            }))
            .child(self.render_card_header(cx))
            .children(self.render_prodbar(cx))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(div().flex_1().min_w_0().h_full().child(work))
                    .children(self.render_right_panel(cx))
                    .child(self.render_rail(cx)),
            )
            .child(self.render_status_bar(cx))
    }

    /// Dragging a panel edge: the right panel width, or the sidebar width / mode.
    fn on_window_mouse_move(
        &mut self,
        ev: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.resizing_right {
            if ev.pressed_button != Some(MouseButton::Left) {
                self.resizing_right = false;
                self.schedule_save(cx);
            } else {
                // Card right edge is 8 px inside the window, then the 44 px rail.
                let w =
                    f32::from(window.bounds().size.width) - 8.0 - 44.0 - f32::from(ev.position.x);
                self.right_width = w.clamp(200.0, 640.0);
            }
            cx.notify();
            return;
        }
        if !self.resizing_sidebar {
            return;
        }
        if ev.pressed_button != Some(MouseButton::Left) {
            self.resizing_sidebar = false;
            self.schedule_save(cx);
            cx.notify();
            return;
        }
        let x = f32::from(ev.position.x) - 8.0;
        if x < 140.0 {
            self.sidebar = SidebarMode::Icons;
        } else {
            self.sidebar = SidebarMode::Full;
            self.sidebar_width = x.clamp(180.0, 520.0);
        }
        cx.notify();
    }

    /// Releasing the mouse ends a panel resize.
    fn on_window_mouse_up(&mut self, cx: &mut Context<Self>) {
        if self.resizing_right {
            self.resizing_right = false;
            self.schedule_save(cx);
            cx.notify();
        }
        if self.resizing_sidebar {
            self.resizing_sidebar = false;
            self.schedule_save(cx);
            cx.notify();
        }
    }
}
