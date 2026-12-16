//! Keep native editing and secure text entry inside the GPUI panel.
use gpui::{App, FocusHandle, Focusable, FontWeight, NativeView, Window, div, prelude::*, px, rgb};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{
    NSAppearance, NSAppearanceCustomization, NSAppearanceNameDarkAqua, NSFont, NSSecureTextField,
    NSTextField,
};
use objc2_foundation::NSString;
use std::ptr::NonNull;

use crate::{
    Cancel, CopyText, CutText, FRAME, INK, Next, Paste, Previous, Quit, Save, SelectAll, WASH,
    config::Config, feed::Status,
};

pub struct Field {
    control: Retained<NSTextField>,
    view: NativeView,
}

impl Field {
    fn new(secure: bool, window: &mut Window, cx: &mut App) -> Self {
        let mtm = MainThreadMarker::new().expect("AppKit main thread");
        let control = if secure {
            NSSecureTextField::new(mtm).into_super()
        } else {
            NSTextField::new(mtm)
        };
        control.setEditable(true);
        control.setFocusRingType(objc2_app_kit::NSFocusRingType::None);
        control.setSelectable(true);
        control.setBezeled(false);
        control.setBordered(false);
        control.setUsesSingleLineMode(true);
        control.setFont(Some(&NSFont::systemFontOfSize(13.)));
        control.setPlaceholderString(Some(&NSString::from_str(if secure {
            "Paste a token"
        } else {
            "https://board.example.com"
        })));
        // SAFETY: Both controls are fresh AppKit views on the main thread.
        // GPUI retains each view and owns its placement until detached.
        let view = unsafe {
            control
                .setAppearance(NSAppearance::appearanceNamed(NSAppearanceNameDarkAqua).as_deref());
            NativeView::new(NonNull::from(&*control).cast(), window, cx)
        }
        .expect("macOS native text field");
        view.set_background(rgb(WASH), cx);
        view.reserve_action::<Save>();
        view.reserve_action::<Cancel>();
        view.reserve_action::<Next>();
        view.reserve_action::<Previous>();
        view.reserve_action::<Paste>();
        view.reserve_action::<SelectAll>();
        view.reserve_action::<CopyText>();
        view.reserve_action::<CutText>();
        view.reserve_action::<Quit>();
        Self { control, view }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.view.focus_handle(cx), cx);
    }

    fn render(&self, label: &'static str, window: &Window, cx: &App) -> impl IntoElement {
        let focused = self.view.focus_handle(cx).is_focused(window);
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(INK))
                    .child(label),
            )
            .child(
                div()
                    .flex()
                    .h(px(34.))
                    .w_full()
                    .rounded(px(7.))
                    .border_1()
                    .border_color(rgb(if focused { INK } else { FRAME }))
                    .px(px(9.))
                    .pt(px(8.))
                    .pb(px(5.))
                    .bg(rgb(WASH))
                    .child(self.view.clone()),
            )
    }
}

pub struct Form {
    pub server: Field,
    pub token: Field,
    pub error: Option<&'static str>,
    pub topmost_focus: FocusHandle,
    pub window_error: bool,
}

impl Form {
    pub fn new(url: &str, status: Status, window: &mut Window, cx: &mut App) -> Self {
        let server = Field::new(false, window, cx);
        server.control.setStringValue(&NSString::from_str(url));
        let token = Field::new(true, window, cx);
        let error = match status {
            Status::Rejected => Some("Token not accepted. Check the server and try again."),
            Status::BadConfig => Some("Check the server address and enter a valid token."),
            Status::Storage => Some("Check Keychain and storage access, then try again."),
            _ => None,
        };
        Self {
            server,
            token,
            error,
            topmost_focus: cx.focus_handle(),
            window_error: false,
        }
    }

    #[cfg(feature = "visual-test")]
    pub fn fill_fixture(&self, port: u16) {
        let address = format!("http://127.0.0.1:{port}");
        self.server
            .control
            .setStringValue(&NSString::from_str(&address));
        self.token
            .control
            .setStringValue(&NSString::from_str("local-test-only"));
    }

    pub fn config(&self) -> Result<Config, &'static str> {
        Config::entered(
            &self.server.control.stringValue().to_string(),
            &self.token.control.stringValue().to_string(),
        )
    }

    pub fn fields(&self, window: &Window, cx: &App) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(self.server.render("Server URL", window, cx))
            .child(self.token.render("Token", window, cx))
    }

    pub fn switch(&self, backwards: bool, window: &mut Window, cx: &mut App) {
        let order = [
            self.server.view.focus_handle(cx),
            self.token.view.focus_handle(cx),
            self.topmost_focus.clone(),
        ];
        let current = order.iter().position(|focus| focus.is_focused(window));
        let next = match current {
            Some(index) if backwards => (index + order.len() - 1) % order.len(),
            Some(index) => (index + 1) % order.len(),
            None if backwards => order.len() - 1,
            None => 0,
        };
        window.focus(&order[next], cx);
    }

    // This accessory app has no Edit menu. Route standard editing shortcuts
    // to the field editor; never copy or cut from the secure field.
    pub fn edit(&self, action: Edit) {
        let editor = self.server.control.currentEditor().or_else(|| {
            matches!(action, Edit::Paste | Edit::SelectAll)
                .then(|| self.token.control.currentEditor())
                .flatten()
        });
        if let Some(editor) = editor {
            // SAFETY: AppKit owns the current field editor; each action accepts a nil sender.
            unsafe {
                match action {
                    Edit::Paste => editor.paste(None),
                    Edit::SelectAll => editor.selectAll(None),
                    Edit::Copy => editor.copy(None),
                    Edit::Cut => editor.cut(None),
                }
            }
        }
    }
}

pub enum Edit {
    Paste,
    SelectAll,
    Copy,
    Cut,
}
