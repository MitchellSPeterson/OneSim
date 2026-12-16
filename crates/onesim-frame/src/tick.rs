//! The session clock: ticks, the clock of a SwiftUI or React Native Guest, and the order everything moves in on a tick.

use crate::{Dirty, FrameLoop, Framework, Refused, Step};
use onesim_protocol::HostMessage;
use onesim_render::Fonts;

/// How close two clock readings must be to count as the same time.
const SAME_TIME_MS: f64 = 1e-6;

impl FrameLoop {
    /// Advance the clock by `dt_ms`, in one order for every framework and Driver: the clock, the Guest's tick when it is
    /// due, the animator, scroll momentum (React Native hears where its scrollers went), then a held finger. The
    /// presented Scene is brought up to date before returning.
    pub(crate) fn tick(&mut self, dt_ms: f64, fonts: &mut Fonts, step: &mut Step) -> Result<(), Refused> {
        if !(dt_ms >= 0.0 && dt_ms.is_finite()) {
            return Err(Refused::Invalid { reason: format!("tick dt must be a finite number of milliseconds, zero or more (got {dt_ms})") });
        }
        let dt = dt_ms / 1000.0;
        self.clock.clock_ms += dt_ms;
        // A Guest that asked for a tick gets one, however far past its deadline the clock jumped: its own timers catch up.
        // A React Native Guest hears every tick: work it starts between frames (a JS timer, a commit) reads its clock,
        // which must not lag the session's.
        let due = self.clock.guest_due_ms.is_some_and(|due| self.clock.clock_ms + SAME_TIME_MS >= due);
        if due || self.framework == Framework::ReactNative {
            self.clock.guest_due_ms = None;
            self.send_tick(step);
        }
        let was_animating = self.anim.is_animating();
        let animating = self.anim.tick(dt);
        let vis_before = self.inter.visual_gen();
        let scrolled = match self.presented.clone() {
            Some(scene) => {
                let moved = self.inter.tick(&scene, dt);
                if self.framework == Framework::ReactNative {
                    let out = self.rn.scrolled(&self.inter, &scene);
                    for (m, awaiting) in self.rn_messages(out) {
                        self.queue_with(m, awaiting, step);
                    }
                }
                moved
            }
            None => false,
        };
        let visual_moved = self.inter.visual_gen() != vis_before;
        let holding = self.inter.holding();
        if holding {
            // A finger resting on a gesture view is reported again (long presses fire while it is held).
            let effect = self.inter.hold(dt);
            for (m, awaiting) in self.effect_messages(effect) {
                self.queue_with(m, awaiting, step);
            }
        }
        // Scrolling and a held touch move the layout; an animation or visual glass spring moves only the presentation.
        if scrolled || holding {
            self.invalidate(Dirty::Layout);
        } else if was_animating || animating || visual_moved {
            self.invalidate(Dirty::Present);
        }
        step.scene_changed |= self.refresh(fonts);
        Ok(())
    }

    /// Before an input: a Guest whose clock lags the session clock gets a `tick` first, so the timers,
    /// animations and completions the input starts begin at the right time. The input should wait for the reply.
    pub(crate) fn sync_clock(&mut self, step: &mut Step) {
        if let Some(tick) = self.lagging_tick() {
            self.queue(tick, step);
        }
    }

    /// The `tick` a Guest whose clock lags the session clock needs (marking it delivered), or none.
    pub(crate) fn lagging_tick(&mut self) -> Option<HostMessage> {
        if (self.clock.clock_ms - self.clock.guest_clock_ms).abs() > SAME_TIME_MS {
            return self.tick_message();
        }
        None
    }

    /// A Guest's `schedule`: it wants a tick `after_ms` from now, or none (`None`). It also answers a tick.
    pub(crate) fn schedule(&mut self, after_ms: Option<f64>) {
        // A negative or NaN delay means "as soon as possible"; an infinite one never comes due.
        self.clock.guest_due_ms = after_ms.map(|ms| self.clock.clock_ms + ms.max(0.0));
    }

    fn send_tick(&mut self, step: &mut Step) {
        if let Some(tick) = self.tick_message() {
            self.queue(tick, step);
        }
    }

    /// SwiftUI and React Native Guests keep a clock of their own; Compose runs its frame clock in real time.
    fn tick_message(&mut self) -> Option<HostMessage> {
        if !self.framework.keeps_clock() {
            return None;
        }
        self.clock.guest_clock_ms = self.clock.clock_ms;
        Some(HostMessage::Tick { time: self.clock.clock_ms })
    }
}
