//! The host's waits for a still picture. The Frame Loop drives every settle round itself (`onesim-frame`, `settle`) and
//! [`Session::deliver`](crate::session::Session::deliver) waits for each round's tree; React Native also waits here
//! until its guest is quiet, since it commits UI in several trees.

use crate::session::State;
use crate::Host;
use onesim_protocol::ApiError;
use onesim_render::Scene;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// React Native: how long the guest must be quiet before a snapshot, and the most a snapshot waits.
const QUIET: Duration = Duration::from_millis(150);
const SETTLE_MAX: Duration = Duration::from_millis(2500);
/// React Native: when trees keep arriving but the layout no longer changes (an endless animation, e.g. a
/// rotating logo), a snapshot stops waiting after this long; startup waits `STARTUP_MAX` (splash, first layout).
const ANIM_MAX: Duration = Duration::from_millis(500);
pub(crate) const STARTUP_MAX: Duration = Duration::from_millis(2500);

impl Host {
    /// Scene of the current tree, settled: the Frame Loop's settle rounds have run (and their trees been waited for),
    /// and a React Native guest has gone quiet.
    pub(crate) fn scene(&mut self, id: &str) -> Result<(Arc<Scene>, u64, f64), ApiError> {
        self.scene_within(id, ANIM_MAX)
    }

    /// `scene`, where a React Native animation that keeps trees coming (layout unchanged) is waited on for `anim` at
    /// most. Paused sessions skip settling.
    pub(crate) fn scene_within(&mut self, id: &str, anim: Duration) -> Result<(Arc<Scene>, u64, f64), ApiError> {
        // A paused guest cannot answer: serve the last frame as is.
        if self.get(id)?.state() == State::Paused {
            return self.build(id);
        }
        if !self.get(id)?.is_rn() {
            return self.build(id);
        }
        let settle = self.get(id)?.settle;
        let (start, deadline) = (Instant::now(), Instant::now() + SETTLE_MAX.max(anim));
        loop {
            if settle {
                self.get(id)?.wait_quiet(QUIET, anim);
            }
            let (generation, sends) = {
                let s = self.get(id)?;
                (s.generation(), s.sends())
            };
            // The guest's trees and requests reach the Frame Loop, which sends the layout frames that changed.
            let out = self.build(id)?;
            let s = self.get(id)?;
            let acted = s.take_rn_requests();
            let sent = s.sends() != sends;
            let animating = !acted && !sent && start.elapsed() >= anim;
            let done = !acted && !sent && s.generation() == generation;
            // Live: no waiting, but a host-side change (`scroll_to`, focus) still needs one rebuild,
            // since the guest may never send a tree for it.
            let live_done = !settle && !acted;
            if done || animating || live_done || Instant::now() > deadline {
                return Ok(out);
            }
        }
    }
}
