mod config;
mod feed;
mod height;
mod placement;
mod settings;

use config::Config;
use settings::{Edit, Form};
use std::sync::Arc;

use feed::{Board, Difficulty, Status, Task};
use gpui::{
    AccessibleAction, Animation, AnimationExt, App, Bounds, Context, FocusHandle, FontWeight,
    KeyBinding, KeyDownEvent, MouseButton, RenderImage, Role, ScrollHandle, SharedString, Toggled,
    Window, WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, actions, div, img,
    linear_color_stop, linear_gradient, point, prelude::*, px, relative, rgb, size,
};
use gpui_platform::application;

actions!(
    pink_board,
    [
        Quit,
        Next,
        Previous,
        Settings,
        Save,
        Cancel,
        Paste,
        SelectAll,
        CopyText,
        CutText,
        ToggleTopmost
    ]
);

const INK: u32 = 0xeeeeee;
const MUTED: u32 = 0xa8a8a8;
const SURFACE: u32 = 0x1d1d1d;
const WASH: u32 = 0x2a2a2a;
const RULE: u32 = 0x333333;
const FRAME: u32 = 0x4b4b4b;
const MASTHEAD: u32 = 0x161616;
const TRACK: u32 = 0x333741;
const PROGRESS: u32 = 0x3458b4;
const GLINT: u32 = 0x4369c9;
const COMPLETE: u32 = 0x226a53;
const MONO: &str = "Menlo";

fn main() {
    application().run(|cx: &mut App| {
        cx.bind_keys([
            KeyBinding::new("cmd-q", Quit, None),
            KeyBinding::new("cmd-w", Quit, None),
            KeyBinding::new("cmd-,", Settings, None),
            KeyBinding::new("enter", Save, Some("Settings")),
            KeyBinding::new("space", ToggleTopmost, Some("Topmost")),
            KeyBinding::new("enter", ToggleTopmost, Some("Topmost")),
            KeyBinding::new("escape", Cancel, Some("Settings")),
            KeyBinding::new("cmd-v", Paste, Some("Settings")),
            KeyBinding::new("cmd-a", SelectAll, Some("Settings")),
            KeyBinding::new("cmd-c", CopyText, Some("Settings")),
            KeyBinding::new("cmd-x", CutText, Some("Settings")),
            KeyBinding::new("tab", Next, None),
            KeyBinding::new("shift-tab", Previous, None),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let config = Config::load();
        let panel = size(
            px(height::WIDTH),
            px(if config.is_ok() {
                height::EMPTY
            } else {
                height::SETTINGS
            }),
        );
        let display = cx.primary_display();
        let bounds = display
            .as_ref()
            .map(|display| placement::lower_right(display.visible_bounds(), panel))
            .unwrap_or_else(|| Bounds::centered(None, panel, cx));
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                display_id: display.map(|display| display.id()),
                titlebar: None,
                kind: WindowKind::Floating,
                is_resizable: false,
                is_minimizable: false,
                focus: false,
                inactive_frame_interval: None,
                app_owns_titlebar_drag: true,
                window_background: WindowBackgroundAppearance::Transparent,
                ..Default::default()
            },
            |window, cx| {
                window.set_window_title("PinkBoard");
                cx.new(|cx| Panel::new(config, window, cx))
            },
        )
        .detach_and_log_err(cx);
    });
}

struct Panel {
    board: Board,
    logo: Option<Arc<RenderImage>>,
    focus: FocusHandle,
    scroll: ScrollHandle,
    address: String,
    form: Option<Form>,
    subscription: Option<gpui::Task<()>>,
    pending_save: Option<Config>,
    topmost: bool,
    height: height::Height,
}

impl Panel {
    fn new(config: Result<Config, Status>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let initial_error = config.as_ref().err().copied();
        let topmost = placement::topmost();
        placement::apply(window, topmost);
        #[cfg(feature = "visual-test")]
        if std::env::var("PINK_BOARD_TEST_FRAMES").as_deref() == Ok("1") {
            placement::assert_native(window, topmost, true);
            if let Ok(expected) = std::env::var("PINK_BOARD_EXPECT_TOPMOST") {
                assert_eq!(topmost, expected == "on");
            }
        }
        let mut panel = Self {
            board: Board::default(),
            logo: cx
                .svg_renderer()
                .render_single_frame(include_bytes!("../../assets/pink-board-dark.svg"), 1.)
                .ok(),
            focus,
            scroll: ScrollHandle::new(),
            address: config
                .as_ref()
                .map(|c| c.url.clone())
                .unwrap_or_else(|_| config::LOCAL.into()),
            form: None,
            subscription: None,
            pending_save: None,
            topmost,
            height: height::Height::default(),
        };
        panel.connect(config, window, cx);
        if let Some(status) = initial_error {
            panel.board.status = status;
            panel.show_settings(window, cx);
        }
        window
            .observe_window_visibility(|_, window, _| window.refresh())
            .detach();
        cx.observe_window_bounds(window, |panel, window, cx| panel.height.update(window, cx))
            .detach();
        panel
    }

    fn connect(
        &mut self,
        config: Result<Config, Status>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Dropping the reader closes the old channel and cancels its HTTP stream.
        self.subscription = None;
        self.board = Board::default();
        self.scroll = ScrollHandle::new();
        let receiver = feed::subscribe(config);
        self.subscription = Some(cx.spawn_in(window, async move |this, cx| {
            while let Ok(mut board) = receiver.recv().await {
                if this
                    .update_in(cx, |panel, window, cx| {
                        if board.status == Status::Live
                            && let Some(config) = panel.pending_save.take()
                            && let Err(status) = config.save()
                        {
                            board.status = status;
                        }
                        let needs_setup = matches!(
                            board.status,
                            Status::Setup | Status::BadConfig | Status::Rejected | Status::Storage
                        );
                        panel.board = board;
                        if needs_setup {
                            panel.pending_save = None;
                            panel.show_settings(window, cx);
                        }
                        cx.notify();
                        window.refresh();
                        #[cfg(feature = "visual-test")]
                        if std::env::var("PINK_BOARD_TEST_FRAMES").as_deref() == Ok("1") {
                            let frame = format!(
                                "{}-{:?}-{}.png",
                                std::process::id(),
                                panel.board.status,
                                panel.board.snapshot.tasks.len()
                            );
                            let capture = move |window: &mut Window, cx: &mut App| {
                                window.draw(cx).clear(cx);
                                window
                                    .render_to_image()
                                    .expect("render panel")
                                    .save(frame)
                                    .expect("save panel");
                            };
                            if panel.board.status == Status::Setup {
                                window.defer(cx, capture);
                            } else {
                                window.defer(cx, |window, cx| window.draw(cx).clear(cx));
                                let timer = cx.background_executor().clone();
                                window
                                    .spawn(cx, async move |cx| {
                                        timer.timer(std::time::Duration::from_millis(305)).await;
                                        let _ = cx.update(capture);
                                    })
                                    .detach();
                            }
                        }
                        #[cfg(feature = "visual-test")]
                        if panel.board.status == Status::Setup
                            && std::env::var("PINK_BOARD_FIXTURE_TOGGLE_TOPMOST").as_deref()
                                == Ok("1")
                        {
                            let expected = !panel.topmost;
                            panel.form.as_ref().unwrap().token.focus(window, cx);
                            window.defer(cx, move |window, cx| {
                                window.draw(cx).clear(cx);
                                assert!(window.dispatch_keystroke(
                                    gpui::Keystroke::parse("tab").unwrap(),
                                    cx
                                ));
                                window.draw(cx).clear(cx);
                                assert!(window.dispatch_keystroke(
                                    gpui::Keystroke::parse("space").unwrap(),
                                    cx
                                ));
                                placement::assert_native(window, expected, false);
                                std::fs::write(
                                    format!("{}-topmost-verified", std::process::id()),
                                    b"verified",
                                )
                                .expect("record native window level");
                            });
                        }
                        #[cfg(feature = "visual-test")]
                        if panel.board.status == Status::Setup
                            && let Some(port) = std::env::var("PINK_BOARD_FIXTURE_PORT")
                                .ok()
                                .and_then(|s| s.parse::<u16>().ok())
                        {
                            panel.form.as_ref().unwrap().fill_fixture(port);
                            window.defer(cx, |window, cx| {
                                assert!(window.dispatch_keystroke(
                                    gpui::Keystroke::parse("enter").unwrap(),
                                    cx
                                ));
                            });
                        }
                        needs_setup
                    })
                    .unwrap_or(true)
                {
                    break;
                }
            }
        }));
    }

    fn show_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.form.is_none() {
            window.focus(&self.focus, cx);
            self.form = Some(Form::new(&self.address, self.board.status, window, cx));
            cx.notify();
            // An inactive floating panel must not start secure keyboard input
            // while the user is typing in a different application.
            if window.is_window_active() {
                cx.on_next_frame(window, |panel, window, cx| {
                    if let Some(form) = &panel.form {
                        form.token.focus(window, cx);
                        cx.notify();
                    }
                });
            }
        }
    }

    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.form = None;
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.form.as_mut() else {
            return;
        };
        match form.config() {
            Err(message) => {
                form.error = Some(message);
                cx.notify();
            }
            Ok(config) => {
                self.address = config.url.clone();
                self.pending_save = (!config::environment_override()).then(|| config.clone());
                self.close_settings(window, cx);
                self.connect(Ok(config), window, cx);
            }
        }
    }

    fn toggle_topmost(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let next = !self.topmost;
        if placement::change(window, next).is_ok() {
            self.topmost = next;
            if let Some(form) = &mut self.form {
                form.window_error = false;
            }
        } else if let Some(form) = &mut self.form {
            form.window_error = true;
        }
        cx.notify();
    }

    fn settings_body(&self, form: &Form, window: &Window, cx: &Context<Self>) -> impl IntoElement {
        let temporary = config::environment_override();
        let hint = if temporary {
            "Environment override. Changes apply to this session only."
        } else {
            "Saved in macOS Keychain after connecting."
        };
        div()
            .min_h(px(height::SETTINGS - height::HEADER - 2.))
            .flex()
            .flex_col()
            .px(px(18.))
            .py(px(12.))
            .child(form.fields(window, cx))
            .child(
                div()
                    .id("always-on-top")
                    .key_context("Topmost")
                    .track_focus(&form.topmost_focus)
                    .role(Role::Switch)
                    .aria_label("Always on Top")
                    .aria_toggled(if self.topmost {
                        Toggled::True
                    } else {
                        Toggled::False
                    })
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(29.))
                    .mt(px(5.))
                    .px(px(1.))
                    .rounded(px(5.))
                    .focus_visible(|style| style.bg(rgb(WASH)))
                    .on_action(cx.listener(|this, _: &ToggleTopmost, window, cx| {
                        this.toggle_topmost(window, cx)
                    }))
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_topmost(window, cx)))
                    .on_a11y_action(AccessibleAction::Click, {
                        let panel = cx.entity().downgrade();
                        move |_, window, cx| {
                            let _ = panel.update(cx, |panel, cx| panel.toggle_topmost(window, cx));
                        }
                    })
                    .child(
                        div()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Always on Top"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .when(self.topmost, |track| track.justify_end())
                            .w(px(29.))
                            .h(px(16.))
                            .px(px(2.))
                            .rounded_full()
                            .border_1()
                            .border_color(rgb(if self.topmost { MUTED } else { FRAME }))
                            .bg(rgb(if self.topmost { 0x606060 } else { WASH }))
                            .child(div().size(px(10.)).rounded_full().bg(rgb(if self.topmost {
                                INK
                            } else {
                                MUTED
                            }))),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .pt(px(3.))
                    .text_size(px(11.5))
                    .line_height(px(15.))
                    .text_color(rgb(if form.error.is_some() { INK } else { MUTED }))
                    .when(form.error.is_some(), |note| {
                        note.font_weight(FontWeight::SEMIBOLD)
                    })
                    .child(if form.window_error {
                        "Window preference couldn’t be saved."
                    } else {
                        form.error.unwrap_or(hint)
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(10.))
                    .child(
                        div()
                            .id("cancel")
                            .aria_label("Cancel")
                            .role(Role::Button)
                            .cursor_pointer()
                            .px(px(14.))
                            .py(px(7.))
                            .rounded(px(7.))
                            .text_color(rgb(MUTED))
                            .hover(|s| s.bg(rgb(WASH)).text_color(rgb(INK)))
                            .child("Cancel")
                            .on_click(cx.listener(|this, _, w, cx| this.close_settings(w, cx))),
                    )
                    .child(
                        div()
                            .id("save")
                            .aria_label(if temporary {
                                "Connect"
                            } else {
                                "Save & Connect"
                            })
                            .role(Role::Button)
                            .cursor_pointer()
                            .px(px(16.))
                            .py(px(7.))
                            .rounded(px(7.))
                            .bg(rgb(0x414141))
                            .border_1()
                            .border_color(rgb(0x5d5d5d))
                            .hover(|s| s.bg(rgb(0x515151)))
                            .text_color(rgb(INK))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(if temporary {
                                "Connect"
                            } else {
                                "Save & Connect"
                            })
                            .on_click(cx.listener(|this, _, w, cx| this.save(w, cx))),
                    ),
            )
    }

    fn edit(&self, action: Edit) {
        if let Some(form) = &self.form {
            form.edit(action);
        }
    }

    fn tab(&self, backwards: bool, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = &self.form {
            form.switch(backwards, window, cx);
            cx.notify();
        } else if backwards {
            window.focus_prev(cx);
        } else {
            window.focus_next(cx);
        }
    }

    fn navigate(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.form.is_some() {
            return;
        }
        let current = self.scroll.offset().y;
        let min = -self.scroll.max_offset().y;
        let y = match event.keystroke.key.as_str() {
            "up" => current + px(40.),
            "down" => current - px(40.),
            "pageup" => current + px(180.),
            "pagedown" => current - px(180.),
            "home" => px(0.),
            "end" => min,
            _ => return,
        };
        self.scroll.set_offset(point(px(0.), y.clamp(min, px(0.))));
        cx.notify();
    }
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tasks = &self.board.snapshot.tasks;
        let done = tasks.iter().filter(|task| task.completed).count();
        let remaining = tasks.len() - done;
        let status = self.board.status;
        if self.form.is_some() || tasks.is_empty() {
            let desired = if self.form.is_some() {
                height::SETTINGS
            } else {
                height::EMPTY
            };
            self.height.request(f64::from(desired), window, cx);
        }
        div()
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .rounded(px(14.))
            .bg(rgb(SURFACE))
            .border_1()
            .border_color(rgb(FRAME))
            .text_color(rgb(INK))
            .text_size(px(13.))
            .line_height(px(18.))
            .track_focus(&self.focus)
            .when(self.form.is_some(), |root| {
                root.key_context("Settings")
                    .on_action(cx.listener(|this, _: &Save, w, cx| this.save(w, cx)))
                    .on_action(cx.listener(|this, _: &Cancel, w, cx| this.close_settings(w, cx)))
                    .on_action(cx.listener(|this, _: &Paste, _, _| this.edit(Edit::Paste)))
                    .on_action(cx.listener(|this, _: &SelectAll, _, _| this.edit(Edit::SelectAll)))
                    .on_action(cx.listener(|this, _: &CopyText, _, _| this.edit(Edit::Copy)))
                    .on_action(cx.listener(|this, _: &CutText, _, _| this.edit(Edit::Cut)))
            })
            .on_key_down(cx.listener(Self::navigate))
            .on_action(cx.listener(|this, _: &Next, window, cx| this.tab(false, window, cx)))
            .on_action(cx.listener(|this, _: &Previous, window, cx| this.tab(true, window, cx)))
            .on_action(cx.listener(|this, _: &Settings, window, cx| this.show_settings(window, cx)))
            .child(header(status, self.form.is_some(), self.logo.clone(), cx))
            .when_some(self.form.as_ref(), |root, form| {
                root.child(
                    div()
                        .id("settings-scroll")
                        .flex_1()
                        .min_h_0()
                        .overflow_y_scroll()
                        .child(self.settings_body(form, window, cx)),
                )
            })
            .when(self.form.is_none() && tasks.is_empty(), |root| {
                root.child(empty(status))
            })
            .when(self.form.is_none() && !tasks.is_empty(), |root| {
                let (height, scroll, count) =
                    (self.height.clone(), self.scroll.clone(), tasks.len());
                let list = div()
                    .on_children_prepainted(move |_, window, cx| {
                        if let (Some(first), Some(last)) =
                            (scroll.bounds_for_item(0), scroll.bounds_for_item(count - 1))
                        {
                            let chrome = height::HEADER + height::FOOTER + 2.;
                            height.request(
                                f64::from(
                                    (chrome + (last.bottom() - first.top()).as_f32())
                                        .max(height::EMPTY),
                                ),
                                window,
                                cx,
                            );
                        }
                    })
                    .id("tasks")
                    .role(Role::List)
                    .aria_label("Tasks")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .px(px(17.));
                // Use a single throttled clock for the whole board, including off-focus windows.
                let moving = status == Status::Live
                    && window.is_visible()
                    && tasks
                        .iter()
                        .any(|task| !task.completed && task.progress > 0)
                    && !height::prefers_reduced_motion(cx.reduce_motion());
                let list = if moving {
                    let snapshot = self.board.snapshot.clone();
                    list.with_animation(
                        "progress-flow",
                        Animation::new(std::time::Duration::from_millis(2600))
                            .repeat_synced()
                            .with_max_fps(24.),
                        move |list, phase| {
                            list.children(
                                snapshot
                                    .tasks
                                    .iter()
                                    .enumerate()
                                    .map(|row| task_row(row, Some(phase))),
                            )
                        },
                    )
                    .into_any_element()
                } else {
                    list.children(tasks.iter().enumerate().map(|row| task_row(row, None)))
                        .into_any_element()
                };
                root.child(list).child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .flex_none()
                        .h(px(height::FOOTER))
                        .px(px(17.))
                        .text_size(px(11.))
                        .text_color(rgb(MUTED))
                        .border_t_1()
                        .border_color(rgb(RULE))
                        .bg(rgb(MASTHEAD))
                        .child(if status != Status::Live {
                            "Last known progress".into()
                        } else if remaining == 0 {
                            "All tasks complete".into()
                        } else {
                            format!("{remaining} in progress")
                        })
                        .child(
                            div()
                                .font_family(MONO)
                                .text_size(px(10.))
                                .child(format!("{done}/{} COMPLETE", tasks.len())),
                        ),
                )
            })
    }
}

fn header(
    status: Status,
    editing: bool,
    logo: Option<Arc<RenderImage>>,
    cx: &Context<Panel>,
) -> impl IntoElement {
    let label = match status {
        Status::Live => None,
        Status::Connecting => Some("Connecting"),
        Status::Setup | Status::BadConfig | Status::Storage => Some("Setup"),
        Status::Rejected => Some("Access denied"),
        Status::Offline | Status::InvalidFeed => Some("Reconnecting"),
    };
    let mark = div()
        .size(px(18.))
        .flex_none()
        .when_some(logo, |mark, logo| mark.child(img(logo).size_full()));
    let icon_treatment =
        |style: gpui::StyleRefinement| style.bg(rgb(0x414141)).text_color(rgb(0xffffff));
    div()
        .flex()
        .items_center()
        .flex_none()
        .px(px(10.))
        .pl(px(15.))
        .h(px(height::HEADER))
        .gap(px(2.))
        .bg(rgb(MASTHEAD))
        .border_b_1()
        .border_color(rgb(RULE))
        .text_color(rgb(INK))
        .child(
            div()
                .flex()
                .flex_1()
                .h_full()
                .items_center()
                .gap(px(9.))
                .pr(px(8.))
                .on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move())
                .child(mark)
                .child(
                    div()
                        .flex_1()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(14.))
                        .child(if editing { "Settings" } else { "PinkBoard" }),
                )
                .when_some(label, |line, label| {
                    line.child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.5))
                            .text_size(px(11.))
                            .text_color(rgb(0xd1d1d1))
                            .child(
                                div()
                                    .size(px(5.))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(rgb(0xbababa)),
                            )
                            .child(label),
                    )
                }),
        )
        .when(!editing, |row| {
            row.child(
                div()
                    .id("settings")
                    .focusable()
                    .tab_stop(true)
                    .role(Role::Button)
                    .aria_label("Settings")
                    .cursor_pointer()
                    .size(px(23.))
                    .rounded(px(6.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(15.))
                    .text_color(rgb(0xcecece))
                    .hover(icon_treatment)
                    .focus_visible(icon_treatment)
                    .on_click(cx.listener(|panel, _, w, cx| panel.show_settings(w, cx)))
                    .on_key_down(cx.listener(|panel, event: &KeyDownEvent, w, cx| {
                        if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                            panel.show_settings(w, cx);
                        }
                    }))
                    .child("⚙︎"),
            )
        })
        .child(
            div()
                .id("quit")
                .focusable()
                .tab_stop(true)
                .role(Role::Button)
                .aria_label("Quit PinkBoard")
                .cursor_pointer()
                .size(px(23.))
                .rounded(px(6.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(17.))
                .text_color(rgb(0xcecece))
                .hover(icon_treatment)
                .focus_visible(icon_treatment)
                .on_click(|_, _, cx| cx.quit())
                .on_key_down(|event, _, cx| {
                    if matches!(event.keystroke.key.as_str(), "enter" | "space") {
                        cx.quit();
                    }
                })
                .child("×"),
        )
}

struct LabelTooltip(SharedString);

impl Render for LabelTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .w(px(238.))
            .bg(rgb(WASH))
            .border_1()
            .border_color(rgb(FRAME))
            .rounded(px(7.))
            .px(px(9.))
            .py(px(7.))
            .text_size(px(11.))
            .line_height(px(16.))
            .text_color(rgb(INK))
            .child(self.0.clone())
    }
}

fn execution_label(task: &Task) -> Option<impl IntoElement + use<>> {
    let model = task.model.as_deref();
    let thinking = task.thinking_level.as_deref();
    let summary: SharedString = match (model, thinking) {
        (Some(model), Some(thinking)) => {
            format!("Model: {model}. Thinking level: {thinking}").into()
        }
        (Some(model), None) => format!("Model: {model}").into(),
        (None, Some(thinking)) => format!("Thinking level: {thinking}").into(),
        (None, None) => return None,
    };
    Some(
        div()
            .id("execution")
            .role(Role::Label)
            .aria_label(summary.clone())
            .tooltip(move |_, cx| cx.new(|_| LabelTooltip(summary.clone())).into())
            .flex()
            .items_center()
            .min_w_0()
            .gap(px(5.))
            .text_size(px(10.5))
            .line_height(px(12.))
            .text_color(rgb(MUTED))
            .when_some(model, |line, text| {
                line.child(div().min_w_0().truncate().child(text.to_owned()))
            })
            .when(model.is_some() && thinking.is_some(), |line| {
                line.child(div().flex_none().child("/"))
            })
            .when_some(thinking, |line, text| {
                line.child(
                    div()
                        .min_w_0()
                        .truncate()
                        .when(model.is_some(), |level| level.max_w(px(105.)).flex_none())
                        .child(if model.is_some() {
                            text.to_owned()
                        } else {
                            format!("Thinking: {text}")
                        }),
                )
            }),
    )
}

fn task_row((index, task): (usize, &Task), phase: Option<f32>) -> impl IntoElement + use<> {
    let (difficulty, stars) = match task.difficulty {
        Difficulty::Easy => ("Easy", "★"),
        Difficulty::Medium => ("Medium", "★★"),
        Difficulty::Hard => ("Hard", "★★★"),
    };
    div()
        .id(task.id.clone())
        .role(Role::ListItem)
        .flex()
        .items_start()
        .gap(px(9.))
        .pt(px(8.))
        .pb(px(8.))
        .when(index > 0, |row| row.border_t_1().border_color(rgb(RULE)))
        .child(
            div()
                .w(px(24.))
                .flex_none()
                .font_family(MONO)
                .text_color(rgb(MUTED))
                .text_size(px(10.))
                .child(format!("{:02}", index + 1)),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_1()
                .min_w_0()
                .gap(px(4.))
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(13.))
                        .line_height(px(17.))
                        .child(task.content.clone()),
                )
                .when_some(execution_label(task), |row, metadata| row.child(metadata))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .child(
                            div()
                                .flex_none()
                                .w(px(35.))
                                .text_color(rgb(MUTED))
                                .line_height(px(13.))
                                .text_size(px(10.))
                                .id("difficulty")
                                .role(Role::Label)
                                .aria_label(format!("Difficulty: {difficulty}"))
                                .child(stars),
                        )
                        .child(task_progress(task, phase)),
                ),
        )
}

fn task_progress(task: &Task, phase: Option<f32>) -> impl IntoElement + use<> {
    let progress = if task.completed {
        "Done".to_string()
    } else {
        format!("{}%", task.progress)
    };
    let accent = if task.completed { COMPLETE } else { PROGRESS };
    let step = task.current_step.clone().map(SharedString::from);
    let fill = div()
        .absolute()
        .top_0()
        .left_0()
        .h_full()
        .w(relative(task.progress as f32 / 100.))
        .rounded(px(5.))
        .overflow_hidden()
        .bg(rgb(accent))
        .when_some(
            phase.filter(|_| !task.completed && task.progress > 0),
            |fill, phase| {
                fill.child(
                    div()
                        .absolute()
                        .left(relative(phase * 1.6 - 0.6))
                        .w(relative(0.6))
                        .h_full()
                        .flex()
                        .children([90., 270.].map(|angle| {
                            div().flex_1().h_full().bg(linear_gradient(
                                angle,
                                linear_color_stop(rgb(PROGRESS), 0.),
                                linear_color_stop(rgb(GLINT), 1.),
                            ))
                        })),
                )
            },
        );
    div()
        .flex_1()
        .min_w_0()
        .relative()
        .h(px(21.))
        .rounded(px(5.))
        .overflow_hidden()
        .bg(rgb(TRACK))
        .id("progress")
        .role(Role::ProgressIndicator)
        .aria_label(step.clone().unwrap_or_else(|| "Task progress".into()))
        .aria_numeric_value(task.progress as f64)
        .aria_min_numeric_value(0.)
        .aria_max_numeric_value(100.)
        .when_some(step.clone(), |bar, label| {
            bar.tooltip(move |_, cx| cx.new(|_| LabelTooltip(label.clone())).into())
        })
        .child(fill)
        .child(
            div()
                .relative()
                .size_full()
                .flex()
                .items_center()
                .gap(px(8.))
                .px(px(8.))
                .text_color(rgb(0xffffff))
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(11.))
                .line_height(px(15.))
                .child(
                    div()
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .child(step.unwrap_or_default()),
                )
                .child(div().flex_none().font_family(MONO).child(progress)),
        )
}

fn empty(status: Status) -> impl IntoElement {
    let (title, hint) = match status {
        Status::Live => (
            "Nothing in the queue",
            "Tasks will appear as soon as your agent reports them.",
        ),
        Status::Connecting => ("Connecting", "Waiting for the first update."),
        Status::Setup => ("Token required", "Open Settings to connect your board."),
        Status::BadConfig => (
            "Check your settings",
            "Check the server address and token in Settings.",
        ),
        Status::Rejected => ("Token not accepted", "Enter a new token in Settings."),
        Status::Storage => (
            "Settings unavailable",
            "Check Keychain access and try again.",
        ),
        Status::Offline => ("Server unavailable", "Trying to reconnect automatically."),
        Status::InvalidFeed => (
            "Unexpected response",
            "Check the server URL. Retrying automatically.",
        ),
    };
    div()
        .flex_1()
        .flex()
        .flex_col()
        .justify_center()
        .items_start()
        .gap(px(6.))
        .px(px(27.))
        .child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(21.))
                .line_height(px(26.))
                .child(title),
        )
        .child(
            div()
                .max_w(px(221.))
                .text_size(px(12.))
                .text_color(rgb(MUTED))
                .child(hint),
        )
}
