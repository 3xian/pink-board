use std::{fs, io, io::Write, path::Path};

use gpui::{Bounds, Pixels, Size, Window, point, px};
use objc2::{MainThreadMarker, rc::Retained};
use objc2_app_kit::{NSFloatingWindowLevel, NSNormalWindowLevel, NSPanel, NSView, NSWindow};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tempfile::NamedTempFile;

const TOPMOST: &str = "always-on-top";

pub fn lower_right(area: Bounds<Pixels>, panel: Size<Pixels>) -> Bounds<Pixels> {
    let inset = px(16.);
    Bounds::new(
        point(
            (area.right() - panel.width - inset).max(area.left()),
            (area.bottom() - panel.height - inset).max(area.top()),
        ),
        panel,
    )
}

pub fn topmost() -> bool {
    crate::config::folder()
        .ok()
        .is_none_or(|folder| load(&folder))
}

fn load(folder: &Path) -> bool {
    !crate::config::read_private(&folder.join(TOPMOST)).is_ok_and(|value| value.trim() == "off")
}

pub(crate) fn native(window: &Window) -> Option<Retained<NSWindow>> {
    let _main = MainThreadMarker::new()?;
    let handle = HasWindowHandle::window_handle(window).ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };
    // SAFETY: The live GPUI Window borrows its AppKit handle, which is an NSView on the UI thread.
    let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
    view.window()
}

fn apply_native(window: &NSWindow, topmost: bool) {
    if let Some(panel) = window.downcast_ref::<NSPanel>() {
        panel.setFloatingPanel(topmost);
    }
    window.setHidesOnDeactivate(false);
    window.setLevel(if topmost {
        NSFloatingWindowLevel
    } else {
        NSNormalWindowLevel
    });
}

pub fn apply(window: &Window, topmost: bool) {
    if let Some(window) = native(window) {
        apply_native(&window, topmost);
    }
}

fn save(folder: &Path, topmost: bool) -> io::Result<()> {
    fs::create_dir_all(folder)?;
    let mut file = NamedTempFile::new_in(folder)?;
    file.write_all(if topmost { b"on\n" } else { b"off\n" })?;
    file.as_file().sync_all()?;
    file.persist(folder.join(TOPMOST))?;
    Ok(())
}

pub fn change(window: &Window, topmost: bool) -> io::Result<()> {
    let window = native(window).ok_or(io::Error::other("Window is unavailable"))?;
    let folder =
        crate::config::folder().map_err(|_| io::Error::other("Preferences are unavailable"))?;
    save(&folder, topmost)?;
    apply_native(&window, topmost);
    Ok(())
}

#[cfg(feature = "visual-test")]
pub fn assert_native(window: &Window, topmost: bool, check_position: bool) {
    use objc2_app_kit::NSWindowCollectionBehavior;
    let window = native(window).expect("AppKit window");
    assert_eq!(
        window.level(),
        if topmost {
            NSFloatingWindowLevel
        } else {
            NSNormalWindowLevel
        }
    );
    assert!(!window.hidesOnDeactivate());
    assert!(!window.collectionBehavior().intersects(
        NSWindowCollectionBehavior::CanJoinAllSpaces
            | NSWindowCollectionBehavior::FullScreenAuxiliary
    ));
    if check_position {
        let screen = window.screen().expect("PinkBoard screen");
        let work = screen.visibleFrame();
        let frame = window.frame();
        assert!(
            (work.origin.x + work.size.width - frame.origin.x - frame.size.width - 16.).abs() < 1.
        );
        assert!((frame.origin.y - work.origin.y - 16.).abs() < 1.);
        assert!(
            !window.isKeyWindow(),
            "Opening the panel shouldn't grab keyboard focus"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    #[test]
    fn chooses_work_area_bottom_right_with_safe_inset() {
        let panel = size(px(336.), px(290.));
        let area = Bounds::new(point(px(20.), px(34.)), size(px(1000.), px(800.)));
        assert_eq!(lower_right(area, panel).origin, point(px(668.), px(528.)));
    }

    #[test]
    fn floating_defaults_on_and_survives_restart_without_credentials() {
        let temp = tempfile::tempdir().unwrap();
        let folder = temp.path();
        assert!(load(folder));
        save(folder, false).unwrap();
        assert!(!load(folder));
        save(folder, true).unwrap();
        assert!(load(folder));
        assert_eq!(fs::read_dir(folder).unwrap().count(), 1);
    }
}
