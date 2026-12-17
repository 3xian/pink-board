use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use crate::placement;
use gpui::{App, Window};
use objc2_app_kit::{NSWindow, NSWorkspace};

pub const WIDTH: f32 = 336.;
pub const HEADER: f32 = 38.;
pub const FOOTER: f32 = 31.;
pub const EMPTY: f32 = 144.;
pub const SETTINGS: f32 = 282.;
const DURATION: Duration = Duration::from_millis(230);

#[derive(Clone, Default)]
pub struct Height(Rc<HeightState>);

#[derive(Default)]
struct HeightState {
    requested: Cell<f64>,
    running: Cell<bool>,
}

fn capped(window: &NSWindow, requested: f64) -> f64 {
    let frame = window.frame();
    window.screen().map_or(requested, |screen| {
        let work = screen.visibleFrame();
        let space = (work.origin.y + work.size.height - frame.origin.y - 8.).floor();
        requested.min(space.max(f64::from(HEADER) + 2.))
    })
}

struct Tween {
    start: Instant,
    from: f64,
    target: f64,
}

impl Tween {
    fn sample(&self, now: Instant) -> f64 {
        let t = (now.saturating_duration_since(self.start).as_secs_f64() / DURATION.as_secs_f64())
            .min(1.);
        if t == 1. {
            self.target
        } else {
            self.from + (self.target - self.from) * (1. - (1. - t).powi(3))
        }
    }
}

impl Height {
    pub fn request(&self, desired: f64, window: &Window, cx: &App) {
        self.0.requested.set(desired.ceil());
        self.update(window, cx);
    }

    pub fn update(&self, window: &Window, cx: &App) {
        if self.0.running.get() || self.0.requested.get() <= 0. {
            return;
        }
        let Some(native) = placement::native(window) else {
            return;
        };
        if (native.frame().size.height - capped(&native, self.0.requested.get())).abs() < 1. {
            return;
        }
        self.0.running.set(true);
        let state = Rc::downgrade(&self.0);
        let timer = cx.background_executor().clone();
        let refresh = window
            .refresh_interval(cx)
            .unwrap_or(Duration::from_millis(16))
            .clamp(Duration::from_millis(8), Duration::from_millis(17));
        let handle = window.window_handle();
        let mut app = cx.to_async();
        // Resizing AppKit synchronously notifies GPUI. Do it outside its current window borrow.
        cx.foreground_executor()
            .spawn(async move {
                let mut motion: Option<Tween> = None;
                while let Some(state) = state.upgrade() {
                    let Ok(reduced) = handle.update(&mut app, |_, _, app| app.reduce_motion())
                    else {
                        state.running.set(false);
                        return;
                    };
                    let mut frame = native.frame();
                    let target = capped(&native, state.requested.get());
                    let now = Instant::now();
                    let height = if prefers_reduced_motion(reduced) {
                        target
                    } else {
                        if motion.as_ref().is_none_or(|m| m.target != target) {
                            motion = Some(Tween {
                                start: now,
                                from: frame.size.height,
                                target,
                            });
                        }
                        motion.as_ref().unwrap().sample(now).round()
                    };
                    if (frame.size.height - height).abs() >= 1. {
                        frame.size.height = height;
                        native.setFrame_display(frame, false);
                        #[cfg(feature = "visual-test")]
                        trace(&native, target);
                    }
                    if (height - target).abs() < 1. {
                        state.running.set(false);
                        return;
                    }
                    drop(state);
                    timer.timer(refresh).await;
                }
            })
            .detach();
    }
}

pub(crate) fn prefers_reduced_motion(gpui: bool) -> bool {
    #[cfg(feature = "visual-test")]
    if let Ok(value) = std::env::var("PINK_BOARD_TEST_REDUCE_MOTION") {
        return value == "1";
    }
    gpui || NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}

#[cfg(feature = "visual-test")]
fn trace(window: &NSWindow, target: f64) {
    use std::io::Write;
    if std::env::var("PINK_BOARD_TEST_HEIGHT_TRACE").as_deref() == Ok("1") {
        let frame = window.frame();
        let work = window.screen().unwrap().visibleFrame();
        let mut stream = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(format!("{}-height.txt", std::process::id()))
            .unwrap();
        writeln!(
            stream,
            "{},{},{},{},{}",
            frame.origin.x,
            frame.origin.y,
            frame.size.height,
            target,
            work.origin.y + work.size.height
        )
        .unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ease_out_grows_smoothly_and_retargets_without_a_jump() {
        let now = Instant::now();
        let growth = Tween {
            start: now,
            from: 144.,
            target: 644.,
        };
        assert_eq!(growth.sample(now), 144.);
        assert_eq!(growth.sample(now + DURATION), 644.);
        let first = now + Duration::from_millis(80);
        let current = growth.sample(first);
        assert!((394. ..644.).contains(&current));
        let reversed = Tween {
            start: first,
            from: current,
            target: 250.,
        };
        assert_eq!(reversed.sample(first), current);
        assert!(reversed.sample(first + Duration::from_millis(40)) < current);
        assert_eq!(reversed.sample(first + DURATION), 250.);
    }
}
