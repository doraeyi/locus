//! Shell motion: the side areas slide open and shut, their content slides or fades.
use super::*;
use crate::ui::motion;

/// Space switches: short, ease-out, and finished animations cost nothing.
pub(crate) const SIDEBAR_ANIM: Duration = Duration::from_millis(180);

impl Locus {
    /// Width of the sidebar in `mode` when it is fully open.
    pub(crate) fn sidebar_px(&self, mode: SidebarMode) -> f32 {
        match mode {
            SidebarMode::Full => self.sidebar_width,
            SidebarMode::Icons => 56.0,
            SidebarMode::Hidden => 0.0,
        }
    }

    /// Restarts the content animation: `dir` slides it (+1 from the right, -1 from the left),
    /// 0 fades it.
    pub(crate) fn bump_anim(&mut self, dir: f32) {
        self.anim_seq += 1;
        self.slide_dir = dir;
    }

    pub(crate) fn set_sidebar_mode(&mut self, mode: SidebarMode, cx: &mut Context<Self>) {
        // Hiding and showing slides the whole sidebar; a mode change also fades its content.
        if mode != SidebarMode::Hidden && self.sidebar != SidebarMode::Hidden {
            self.bump_anim(0.0);
        }
        self.sidebar = mode;
        self.schedule_save(cx);
        cx.notify();
    }

    /// Space switch: the content slides in from the side of the new dot; a
    /// view switch or mode change fades it.
    pub(crate) fn animate_content(&self, el: Stateful<Div>) -> AnyElement {
        if self.reduce_motion || self.anim_seq == 0 || self.resizing_sidebar {
            return el.into_any_element();
        }
        let dir = self.slide_dir;
        el.with_animation(
            ("sidebar-content-anim", self.anim_seq as usize),
            Animation::new(SIDEBAR_ANIM).with_easing(ease_out_quint()),
            move |el, d| {
                let el = if dir != 0.0 {
                    el.relative().left(px(dir * (1.0 - d) * 28.0))
                } else {
                    el
                };
                el.opacity(0.3 + 0.7 * d)
            },
        )
        .into_any_element()
    }

    /// Other tabs on screen (a tab switch, not the focus moving within a split): the work
    /// area fades in.
    pub(crate) fn fade_in_work(&self, work: AnyElement, cx: &App) -> AnyElement {
        let s = self.space();
        let id = SharedString::from(format!("work-{}-{}", s.id, s.panes().join("+")));
        let work = div().size_full().relative().child(work);
        motion::appear(id, 0.0, work, cx)
    }

    /// The sidebar, sliding to its new width when the mode changes: a hidden one leaves
    /// through the left edge and stays drawn until it is gone.
    pub(crate) fn sliding_sidebar(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.sidebar != SidebarMode::Hidden {
            self.sidebar_shown = self.sidebar;
        }
        // A dragged edge follows the pointer.
        let time = if self.resizing_sidebar {
            Duration::ZERO
        } else {
            motion::NORMAL
        };
        let target = self.sidebar_px(self.sidebar);
        let now = motion::glide("sidebar-width", target, time, window, cx);
        if now < 0.5 && target == 0.0 {
            return None;
        }
        let sidebar = self.render_sidebar(self.sidebar_shown, cx);
        let full = self.sidebar_px(self.sidebar_shown);
        Some(slide(sidebar, full, now, true))
    }

    /// The right panel; it leaves towards the rail, like the sidebar.
    pub(crate) fn sliding_right_panel(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let target = if self.right_panel.is_some() {
            self.right_shown = self.right_panel;
            self.right_width
        } else {
            0.0
        };
        let time = if self.resizing_right {
            Duration::ZERO
        } else {
            motion::NORMAL
        };
        let now = motion::glide("right-panel-width", target, time, window, cx);
        if now < 0.5 && target == 0.0 {
            return None;
        }
        let panel = self.render_right_panel(self.right_shown?, cx)?;
        Some(slide(panel, self.right_width, now, false))
    }
}

/// `el` (`full` wide) in a clipped box of width `now`, or `el` itself when it has its width.
/// `left`: it moves out to the left, else to the right.
fn slide(el: AnyElement, full: f32, now: f32, left: bool) -> AnyElement {
    if (now - full).abs() < 0.5 {
        return el;
    }
    div()
        .flex_none()
        .relative()
        .h_full()
        .w(px(now))
        .overflow_hidden()
        .child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .w(px(full))
                .left(px(if left { (now - full).min(0.0) } else { 0.0 }))
                .child(el),
        )
        .into_any_element()
}
