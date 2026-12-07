//! Driving a Frame Loop that lives in a `RefCell` (the browser), where delivering a message can call straight back in.

use crate::{FrameLoop, Input, Refused, Step};
use onesim_protocol::HostMessage;
use onesim_render::Fonts;

/// Where a Driver keeps its Frame Loop. `with_loop` must borrow only for the duration of `f`.
pub trait LoopCell {
    fn with_loop<R>(&self, f: impl FnOnce(&mut FrameLoop, &mut Fonts) -> R) -> R;
}

/// How the Guest answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Replies {
    /// Inside `deliver` (a linked Swift guest): if no tree came back by the time `deliver` returns, none will.
    Inline,
    /// Later, from elsewhere (a guest in a Worker): the Driver feeds the reply, or [`Input::NoReply`] once it gives up.
    Posted,
}

/// What [`pump`] did: every step's output, in order.
pub type Pumped = Step;

/// Apply `input` and deliver what it produced, never holding the loop's borrow while `deliver` runs: a Guest that
/// answers inside `deliver` may feed its tree back through the same cell (re-entrantly). With [`Replies::Inline`], a
/// reply that did not come is given up on at once, so messages held behind it go out in the same call.
pub fn pump<C: LoopCell>(cell: &C, replies: Replies, input: Input, mut deliver: impl FnMut(&HostMessage)) -> Result<Pumped, Refused> {
    let mut step = cell.with_loop(|fl, fonts| fl.handle(input, fonts))?;
    let mut done = Step::default();
    loop {
        for m in &step.send {
            deliver(m);
        }
        done.merge(step);
        let waiting = cell.with_loop(|fl, _| fl.view().awaiting.is_some());
        if !(waiting && replies == Replies::Inline) {
            break;
        }
        step = cell.with_loop(|fl, fonts| fl.handle(Input::NoReply, fonts))?;
        if step.send.is_empty() {
            done.merge(step);
            break;
        }
    }
    done.awaiting = cell.with_loop(|fl, _| fl.view().awaiting);
    Ok(done)
}
