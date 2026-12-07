use crate::state::{feed, set_err, with, Rn};
use onesim_frame::{Environment, FrameLoop, Framework, Input};
use onesim_protocol::{Appearance, GuestMessage, Viewport};
use onesim_render::{device, DEFAULT_DEVICE};

/// Switch to React Native mode and set the screen: `width` x `height` points, `scale`, `dark`, `android` (1 = the
/// default Android device unless `simcore_web_set_device` chose one). Nothing draws until the guest's first tree
/// (`simcore_web_rn_receive`). Call once instead of `simcore_web_init`.
#[no_mangle]
pub extern "C" fn simcore_web_rn_init(width: f64, height: f64, scale: f64, dark: i32, android: i32) -> i32 {
    with(|s| {
        let mut env = Environment {
            viewport: Viewport { width: width.max(1.0), height: height.max(1.0) },
            scale: scale.clamp(1.0, 4.0),
            appearance: if dark != 0 { Appearance::Dark } else { Appearance::Light },
            ..s.env()
        };
        if (android != 0) != env.device.android {
            env.device = *device(if android != 0 { onesim_render::DEFAULT_ANDROID_DEVICE } else { DEFAULT_DEVICE }).unwrap();
        }
        // The guest reads this environment when it starts: nothing is sent for it.
        s.frame = FrameLoop::new(Framework::ReactNative, env);
        s.rn = Some(Rn::default());
    });
    0
}

/// One guest message (docs/protocol.md section H, JSON, `len` bytes in the scratch buffer). A `tree` updates the scene;
/// `focus_request` / `scroll_to` are applied. Returns 1 if the frame changed, 0 if not (other messages are the
/// page's), -1 on a bad message or a stale tree version (the reason is in the scratch buffer).
#[no_mangle]
pub extern "C" fn simcore_web_rn_receive(len: usize) -> i32 {
    let msg = with(|s| serde_json::from_slice::<GuestMessage>(&s.buf[..len.min(s.buf.len())]));
    let fail = |m: String| {
        with(|s| s.buf = m.into_bytes());
        -1
    };
    match msg {
        Err(e) => fail(format!("bad guest message: {e}")),
        // Image hashes and text rendering for the guest (protocol section H): answered at once through the outbox.
        Ok(GuestMessage::Request { id, method, params }) => with(|s| {
            let (result, error) = match onesim_render::guest_request::handle(s.fonts(), &method, &params) {
                Ok(v) => (Some(v), None),
                Err(e) => (None, Some(e)),
            };
            if let Some(rn) = s.rn.as_mut() {
                rn.outbox.push(onesim_protocol::HostMessage::Response { id, result, error });
            }
            0
        }),
        // Trees, focus and scroll requests, JS responders, touch answers and a new guest instance (first start or
        // reload: it knows no frames yet and has no touch in progress) are the Frame Loop's.
        Ok(message) => {
            let tree = matches!(message, GuestMessage::Tree { .. });
            match feed(Input::Guest { message }) {
                Ok(changed) => {
                    if tree {
                        with(|s| s.tree_json.clear());
                    }
                    i32::from(changed || tree)
                }
                Err(e) if tree => fail(e.to_string()),
                Err(e) => {
                    set_err(e.to_string());
                    0
                }
            }
        }
    }
}

/// Move the host messages waiting for the guest into the scratch buffer as a JSON array; returns how many.
/// The page posts each one to the guest Worker.
#[no_mangle]
pub extern "C" fn simcore_web_rn_outbox() -> i32 {
    with(|s| {
        let out = s.rn.as_mut().map(|rn| std::mem::take(&mut rn.outbox)).unwrap_or_default();
        s.buf = serde_json::to_vec(&out).unwrap_or_default();
        out.len() as i32
    })
}
