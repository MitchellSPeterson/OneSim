//! ViewNode schema (guest -> host).

pub mod accessibility;
pub mod animation;
pub mod color;
pub mod list;
pub mod modifier;
pub mod node;
pub mod shape;
pub mod text;

pub use accessibility::*;
pub use animation::*;
pub use color::*;
pub use list::*;
pub use modifier::*;
pub use node::*;
pub use shape::*;
pub use text::*;

/// A Fabric view whose single child is a SwiftUI or Compose subtree.
pub const EXPO_UI_HOST: &str = "ViewManagerAdapter_ExpoUI_HostView";
/// A React Native subtree placed inside a SwiftUI or Compose layout.
pub const EXPO_UI_RN_HOST: &str = "ViewManagerAdapter_ExpoUI_RNHostView";
/// react-native-skia's `<Canvas>` view. The guest draws it and sends the result in [`SKIA_PROP`] (protocol section H).
pub const SKIA_VIEW: &str = "SkiaPictureView";
/// The `SkiaPictureView` prop holding its [`SkiaBitmap`].
pub const SKIA_PROP: &str = "__simcoreSkia";

/// What the guest drew for a `SkiaPictureView` (protocol section H, react-native-skia): the size in points it drew
/// for (the frame it last heard in `layout`, `0 x 0` before any) and the PNG holding the pixels, `scale` device pixels
/// per point. `path` is absent when there is nothing to show yet (no picture, or an empty frame).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SkiaBitmap {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    pub width: f64,
    pub height: f64,
    #[serde(default = "one")]
    pub scale: f64,
}

/// Float that may be the string `"inf"` on the wire.
pub mod inf {
    use serde::{Deserialize, Deserializer, Serializer};

    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Num {
        F(f64),
        S(String),
    }

    pub fn serialize<S: Serializer>(v: &Option<f64>, s: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(x) if x.is_infinite() && *x > 0.0 => s.serialize_str("inf"),
            Some(x) => s.serialize_f64(*x),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<f64>, D::Error> {
        match Option::<Num>::deserialize(d)? {
            None => Ok(None),
            Some(Num::F(x)) => Ok(Some(x)),
            Some(Num::S(s)) if s == "inf" || s == "+inf" => Ok(Some(f64::INFINITY)),
            Some(Num::S(s)) if s == "-inf" => Ok(Some(f64::NEG_INFINITY)),
            Some(Num::S(s)) => Err(serde::de::Error::custom(format!("bad number string {s:?}"))),
        }
    }
}

pub(crate) fn is_false(b: &bool) -> bool {
    !*b
}

pub(crate) fn is_true(b: &bool) -> bool {
    *b
}

pub(crate) fn yes() -> bool {
    true
}

pub(crate) fn is_zero(v: &f64) -> bool {
    *v == 0.0
}

pub(crate) fn one() -> f64 {
    1.0
}

pub(crate) fn ten() -> f64 {
    10.0
}

pub(crate) fn is_ten(v: &f64) -> bool {
    (*v - 10.0).abs() < 1e-9
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skia_bitmap_wire_form() {
        let b: SkiaBitmap = serde_json::from_str(r#"{"path":"/t/a.png","width":100.5,"height":50,"scale":3}"#).unwrap();
        assert_eq!(b, SkiaBitmap { path: Some("/t/a.png".into()), width: 100.5, height: 50.0, scale: 3.0 });
        // Before a layout: no path; scale defaults to 1.
        let b: SkiaBitmap = serde_json::from_str(r#"{"width":0,"height":0}"#).unwrap();
        assert_eq!((b.path.as_deref(), b.scale), (None, 1.0));
        assert_eq!(serde_json::to_string(&b).unwrap(), r#"{"width":0.0,"height":0.0,"scale":1.0}"#);
        assert!(serde_json::from_str::<SkiaBitmap>(r#"{"path":"x"}"#).is_err(), "the size is required");
    }
}
