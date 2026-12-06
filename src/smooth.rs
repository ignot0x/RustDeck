//! Smooth (eased) mouse-wheel scrolling for GPUI scroll containers.
//!
//! GPUI applies wheel deltas immediately, which looks jumpy with a notched
//! mouse wheel. `SmoothScroll` intercepts the wheel event on the content of a
//! scroll container, accumulates a target offset and eases the real offset
//! towards it on a ~120 Hz timer.
//!
//! Usage:
//! ```ignore
//! div().id("x").overflow_y_scroll().track_scroll(&scroll.handle())
//!     .child(scroll.content(div().child(...), cx))
//! ```

use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::*;

/// Distance multiplier per wheel notch (GPUI reports notches as lines).
const LINE_FACTOR: f32 = 1.5;
/// How fast the offset follows the target (higher = snappier).
const STIFFNESS: f32 = 16.0;

#[derive(Clone, Default)]
pub struct SmoothScroll(Rc<RefCell<Inner>>);

#[derive(Default)]
struct Inner {
    handle: ScrollHandle,
    /// Desired scroll position (positive = scrolled down).
    target: f32,
    animating: bool,
}

impl SmoothScroll {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn handle(&self) -> ScrollHandle {
        self.0.borrow().handle.clone()
    }

    /// Wraps the scroll container's content so wheel events reach us first.
    pub fn content<V: 'static>(&self, content: Div, cx: &mut Context<V>) -> Stateful<Div> {
        let this = self.clone();
        content
            .id("smooth-scroll-content")
            .on_scroll(cx.listener(move |_, ev: &ScrollEvent, window, cx| {
                this.on_wheel(ev, window, cx);
            }))
    }

    fn on_wheel<V: 'static>(&self, ev: &ScrollEvent, window: &mut Window, cx: &mut Context<V>) {
        let start_task = {
            let mut inner = self.0.borrow_mut();
            let max = inner.handle.max_offset().y.as_f32();
            if max <= 0. {
                return; // nothing to scroll – let a parent handle the wheel
            }
            let current = -inner.handle.offset().y.as_f32();
            let delta = match ev.delta {
                ScrollDelta::Lines(d) => d.y * window.line_height().as_f32() * LINE_FACTOR,
                ScrollDelta::Pixels(d) => d.y.as_f32(),
            };
            // Restart from the real position when idle (e.g. after a scrollbar drag).
            if !inner.animating {
                inner.target = current;
            }
            inner.target = (inner.target - delta).clamp(0., max);
            let start = !inner.animating;
            inner.animating = true;
            start
        };
        cx.stop_propagation();
        if !start_task {
            return;
        }

        let this = self.clone();
        cx.spawn(async move |view, cx| {
            let mut last = Instant::now();
            loop {
                cx.background_executor().timer(Duration::from_millis(8)).await;
                let now = Instant::now();
                let dt = (now - last).as_secs_f32().min(0.05);
                last = now;
                let done = {
                    let mut inner = this.0.borrow_mut();
                    let max = inner.handle.max_offset().y.as_f32().max(0.);
                    inner.target = inner.target.clamp(0., max);
                    let current = -inner.handle.offset().y.as_f32();
                    let k = 1. - (-dt * STIFFNESS).exp();
                    let mut next = current + (inner.target - current) * k;
                    let done = (inner.target - next).abs() < 0.5;
                    if done {
                        next = inner.target;
                        inner.animating = false;
                    }
                    inner.handle.set_offset(point(px(0.), px(-next)));
                    done
                };
                if view.update(cx, |_, cx| cx.notify()).is_err() || done {
                    break;
                }
            }
        })
        .detach();
    }
}
