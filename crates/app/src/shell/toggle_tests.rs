use crate::shell::ui_inspect::{
    assert_clean, assert_left_aligned, assert_v_centers_aligned, bounds,
};
use crate::shell::ui_tests::{frame, in_window, locus, open};
use crate::ui::toggle;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Context, Entity, IntoElement, KeyDownEvent, KeyUpEvent,
    Keystroke, ParentElement as _, Render, Styled as _, TestAppContext, VisualTestContext, Window,
    div, px,
};

#[derive(Default)]
struct Host {
    check: bool,
    switch: bool,
    radio: Option<usize>,
    disabled: bool,
    changes: usize,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let disabled = self.disabled;
        div()
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(
                toggle::checkbox("check")
                    .label("Read only")
                    .checked(self.check)
                    .disabled(disabled)
                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                        this.check = *on;
                        this.changes += 1;
                        cx.notify();
                    })),
            )
            .child(
                toggle::radio_group("group")
                    .selected(self.radio)
                    .on_change(cx.listener(|this, ix: &usize, _, cx| {
                        this.radio = Some(*ix);
                        this.changes += 1;
                        cx.notify();
                    }))
                    .child(toggle::radio("r0").label("必須加密").disabled(disabled))
                    .child(
                        toggle::radio("r1")
                            .label("Do not verify")
                            .disabled(disabled),
                    )
                    .child(toggle::radio("r2").label("Off").disabled(disabled)),
            )
            .child(
                toggle::switch("switch")
                    .label("啟用 MCP")
                    .checked(self.switch)
                    .disabled(disabled)
                    .on_change(cx.listener(|this, on: &bool, _, cx| {
                        this.switch = *on;
                        this.changes += 1;
                        cx.notify();
                    })),
            )
    }
}

fn host(cx: &mut TestAppContext, disabled: bool) -> (AnyWindowHandle, Entity<Host>) {
    open(cx, 400., 300., |_, cx| {
        cx.new(|_| Host {
            disabled,
            ..Default::default()
        })
    })
}

fn click(cx: &mut TestAppContext, h: AnyWindowHandle, id: &'static str) {
    in_window(cx, h, |w, cx| w.click(id, cx));
    frame(cx, h);
}

/// A real key press: GPUI activates the focused control on key up.
fn press(cx: &mut TestAppContext, h: AnyWindowHandle, key: &'static str) {
    let mut vcx = VisualTestContext::from_window(h, cx);
    let keystroke = Keystroke::parse(key).unwrap();
    vcx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    vcx.simulate_event(KeyUpEvent { keystroke });
    frame(cx, h);
}

#[gpui_kit::test]
fn clicking_the_label_toggles(cx: &mut TestAppContext) {
    let (h, view) = host(cx, false);
    click(cx, h, "check-label");
    click(cx, h, "switch-label");
    view.read_with(cx, |v, _| assert!(v.check && v.switch));
    in_window(cx, h, |w, _| {
        assert_eq!(w.find("check").checked(), Some(true));
        assert_eq!(w.find("switch").checked(), Some(true));
    });
    click(cx, h, "check-label");
    click(cx, h, "switch-box");
    view.read_with(cx, |v, _| assert!(!v.check && !v.switch));
}

#[gpui_kit::test]
fn space_toggles_the_focused_control(cx: &mut TestAppContext) {
    let (h, view) = host(cx, false);
    // Tab order: checkbox, the three radios, switch. With nothing focused yet there
    // is no key context for the Tab binding, so the first step is taken directly.
    in_window(cx, h, |w, cx| w.focus_next(cx));
    frame(cx, h);
    press(cx, h, "space");
    view.read_with(cx, |v, _| assert!(v.check, "space on the checkbox"));
    press(cx, h, "tab");
    press(cx, h, "tab");
    press(cx, h, "space");
    view.read_with(cx, |v, _| assert_eq!(v.radio, Some(1), "space on a radio"));
    press(cx, h, "tab");
    press(cx, h, "tab");
    press(cx, h, "space");
    view.read_with(cx, |v, _| assert!(v.switch, "space on the switch"));
}

#[gpui_kit::test]
fn a_pointer_press_takes_no_focus(cx: &mut TestAppContext) {
    let (h, view) = host(cx, false);
    for id in ["switch-box", "switch-label", "check-box", "r1-label"] {
        click(cx, h, id);
        in_window(cx, h, |w, cx| assert!(w.focused(cx).is_none(), "{id}"));
    }
    // Focus that the keyboard put on the checkbox stays there when the switch is clicked.
    in_window(cx, h, |w, cx| w.focus_next(cx));
    frame(cx, h);
    let (check, switch) = view.read_with(cx, |v, _| (v.check, v.switch));
    click(cx, h, "switch-box");
    press(cx, h, "space");
    view.read_with(cx, |v, _| {
        assert_eq!(v.switch, !switch, "the click toggled the switch");
        assert_eq!(v.check, !check, "space still goes to the checkbox");
    });
}

#[gpui_kit::test]
fn a_disabled_control_does_not_react(cx: &mut TestAppContext) {
    let (h, view) = host(cx, true);
    for id in ["check-label", "check-box", "r1-label", "switch-label"] {
        click(cx, h, id);
    }
    in_window(cx, h, |w, cx| w.focus_next(cx));
    frame(cx, h);
    press(cx, h, "space");
    view.read_with(cx, |v, _| assert_eq!(v.changes, 0));
    in_window(cx, h, |w, cx| {
        assert!(w.focused(cx).is_none(), "nothing to focus")
    });
    in_window(cx, h, |w, _| {
        for id in ["check", "r1", "switch"] {
            assert_eq!(w.find(id).disabled(), Some(true), "{id}");
        }
    });
}

#[gpui_kit::test]
fn a_radio_group_keeps_one_choice(cx: &mut TestAppContext) {
    let (h, view) = host(cx, false);
    for (ix, id) in [(2, "r2-label"), (0, "r0-label"), (1, "r1-box")] {
        click(cx, h, id);
        view.read_with(cx, |v, _| assert_eq!(v.radio, Some(ix)));
        in_window(cx, h, |w, _| {
            let on: Vec<bool> = ["r0", "r1", "r2"]
                .map(|r| w.find(r).checked() == Some(true))
                .to_vec();
            assert_eq!(on.iter().filter(|c| **c).count(), 1, "{on:?}");
            assert!(on[ix]);
        });
    }
    // Choosing the chosen one again changes nothing.
    let before = view.read_with(cx, |v, _| v.changes);
    click(cx, h, "r1-label");
    view.read_with(cx, |v, _| assert_eq!(v.changes, before));
}

#[gpui_kit::test]
fn ui_inspect_toggle_boxes_and_labels_line_up(cx: &mut TestAppContext) {
    let (h, _) = host(cx, false);
    in_window(cx, h, |w, _| {
        assert_clean(w, "toggles");
        let ids = [
            ("check-box", "check-label"),
            ("r0-box", "r0-label"),
            ("r1-box", "r1-label"),
            ("r2-box", "r2-label"),
            ("switch-box", "switch-label"),
        ];
        for (b, l) in ids {
            assert_v_centers_aligned(&[(b, bounds(w, b)), (l, bounds(w, l))], 0.5);
        }
        assert_left_aligned(
            &["check-box", "r0-box", "r1-box", "r2-box", "switch-box"]
                .map(|id| (id, bounds(w, id))),
            0.5,
        );
        assert_left_aligned(
            &["check-label", "r0-label", "r1-label", "r2-label"].map(|id| (id, bounds(w, id))),
            0.5,
        );
        assert_eq!(bounds(w, "check-box").size.width, px(14.));
        assert_eq!(bounds(w, "r0-box").size.height, px(14.));
        assert_eq!(bounds(w, "switch-box").size.width, px(36.));
        assert_eq!(bounds(w, "switch-box").size.height, px(20.));
    });
}

/// With Locus's reduce-motion setting the thumb is at its new place in the first frame.
#[gpui_kit::test]
fn a_switch_jumps_when_motion_is_reduced(cx: &mut TestAppContext) {
    let (h, _) = host(cx, false);
    cx.update(|cx| {
        let settings = locus_settings::Settings {
            reduce_motion: true,
            ..Default::default()
        };
        crate::settings::init(settings, cx)
    });
    let inset = |cx: &mut TestAppContext| {
        in_window(cx, h, |w, _| {
            bounds(w, "switch-thumb").left() - bounds(w, "switch-box").left()
        })
    };
    assert_eq!(inset(cx), px(3.));
    click(cx, h, "switch-label");
    assert_eq!(inset(cx), px(19.));
}

/// The connection dialog, where the three call sites with a column of controls are.
#[gpui_kit::test]
fn ui_inspect_toggle_connection_dialog(cx: &mut TestAppContext) {
    let (h, view) = locus(cx, 1300., Vec::new(), &[], None);
    in_window(cx, h, |window, cx| {
        view.update(cx, |l, cx| l.open_form(None, window, cx));
    });
    for _ in 0..3 {
        frame(cx, h);
    }

    click(cx, h, "page-ssh");
    click(cx, h, "ssh-on-label");
    in_window(cx, h, |w, _| {
        assert_clean(w, "conn-ssh");
        assert_left_aligned(
            &[
                ("ssh-on-box", bounds(w, "ssh-on-box")),
                ("ssh-host", bounds(w, "ssh-host")),
                ("ssh-pw-box", bounds(w, "ssh-pw-box")),
            ],
            0.5,
        );
        let row = [
            "ssh-pw-box",
            "ssh-pw-label",
            "ssh-key-box",
            "ssh-key-label",
            "ssh-agent-box",
            "ssh-agent-label",
        ];
        assert_v_centers_aligned(&row.map(|id| (id, bounds(w, id))), 0.5);
    });

    click(cx, h, "page-tls");
    in_window(cx, h, |w, _| {
        assert_clean(w, "conn-tls");
        let boxes = [
            "tls-required-box",
            "tls-unverified-box",
            "tls-disabled-box",
            "tls-legacy-certs-box",
        ];
        // The legacy-certificate box shows for engines that have the option only.
        let shown: Vec<_> = boxes
            .into_iter()
            .filter(|id| w.try_find(*id).is_some())
            .map(|id| (id, bounds(w, id)))
            .collect();
        assert!(shown.len() >= 3);
        assert_left_aligned(&shown, 0.5);
    });
}
