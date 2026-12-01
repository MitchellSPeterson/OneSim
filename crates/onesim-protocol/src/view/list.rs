//! List row and section traits (protocol section T): row backgrounds, insets and separators, section separators,
//! section spacing, header prominence, and the list-wide row spacing and minimum row height.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::color::Color;

/// An explicit separator visibility (`automatic` is the field left out).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SeparatorVisibility {
    Visible,
    Hidden,
}

/// Separator visibility at a row's (or section's) top and bottom edges; a missing edge is automatic.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EdgeVisibility {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<SeparatorVisibility>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<SeparatorVisibility>,
}

/// `.listRowSeparatorTint`: the separator color above (`top`) and below (`bottom`) the row.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct EdgeTint {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<Color>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<Color>,
}

/// `.listRowInsets`: content insets in points; a missing edge keeps the list style's default.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct RowInsets {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leading: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bottom: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trailing: Option<f64>,
}

/// `ListSectionSpacing`: `"default"`, `"compact"` or a number of points on the wire.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SectionSpacing {
    Default,
    Compact,
    Points(f64),
}

impl Serialize for SectionSpacing {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            SectionSpacing::Default => s.serialize_str("default"),
            SectionSpacing::Compact => s.serialize_str("compact"),
            SectionSpacing::Points(p) => s.serialize_f64(*p),
        }
    }
}

impl<'de> Deserialize<'de> for SectionSpacing {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Raw {
            N(f64),
            S(String),
        }
        match Raw::deserialize(d)? {
            Raw::N(p) if p.is_finite() => Ok(SectionSpacing::Points(p.max(0.0))),
            Raw::N(_) => Err(serde::de::Error::custom("section spacing must be finite")),
            Raw::S(s) if s == "default" => Ok(SectionSpacing::Default),
            Raw::S(s) if s == "compact" => Ok(SectionSpacing::Compact),
            Raw::S(s) => Err(serde::de::Error::custom(format!("unknown section spacing {s:?}"))),
        }
    }
}

/// `Prominence` of a section header.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Prominence {
    #[default]
    Standard,
    Increased,
}

/// `listLayout` modifier on a `list`: environment values the guest resolved at the list.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListLayoutMod {
    /// `.listRowSpacing`: points between rows (grouped styles draw each row as its own card).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_spacing: Option<f64>,
    /// `\.defaultMinListRowHeight` when it is not the default.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_row_height: Option<f64>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Modifier, ViewKind, ViewNode};

    #[test]
    fn section_spacing_round_trips_and_rejects_unknown_values() {
        for (json, v) in [("\"default\"", SectionSpacing::Default), ("\"compact\"", SectionSpacing::Compact), ("12.5", SectionSpacing::Points(12.5))] {
            assert_eq!(serde_json::from_str::<SectionSpacing>(json).unwrap(), v);
            assert_eq!(serde_json::to_string(&v).unwrap(), json);
        }
        assert_eq!(serde_json::from_str::<SectionSpacing>("-3").unwrap(), SectionSpacing::Points(0.0));
        assert!(serde_json::from_str::<SectionSpacing>("\"loose\"").is_err());
    }

    #[test]
    fn list_traits_parse_from_the_wire() {
        let v: ViewNode = serde_json::from_str(r#"{"kind":"list","id":"l","modifiers":[{"listLayout":{"rowSpacing":8,"minRowHeight":30}}],
            "sections":[{"header":"H","separator":{"top":"hidden"},"spacing":"compact","prominence":"increased","rows":[
              {"kind":"text","id":"a","text":"A","modifiers":[{"listRow":{"background":{"kind":"color","id":"bg","color":{"r":1,"g":0,"b":0,"a":1}},
                "insets":{"leading":0},"separator":{"bottom":"visible"},"separatorTint":{"top":{"r":0,"g":0,"b":1,"a":1}}}}]}]}]}"#).unwrap();
        assert!(matches!(&v.modifiers[0], Modifier::ListLayout(l) if l.row_spacing == Some(8.0) && l.min_row_height == Some(30.0)));
        let ViewKind::List { sections, .. } = &v.kind else { panic!() };
        let s = &sections[0];
        assert_eq!(s.separator, Some(EdgeVisibility { top: Some(SeparatorVisibility::Hidden), bottom: None }));
        assert_eq!((s.spacing, s.prominence), (Some(SectionSpacing::Compact), Some(Prominence::Increased)));
        let Modifier::ListRow(r) = &s.rows[0].modifiers[0] else { panic!() };
        assert!(r.background.is_some() && r.insets == Some(RowInsets { leading: Some(0.0), ..Default::default() }));
        assert_eq!(r.separator.and_then(|e| e.bottom), Some(SeparatorVisibility::Visible));
        assert!(r.separator_tint.as_ref().is_some_and(|t| t.top.is_some() && t.bottom.is_none()));
        // A round trip keeps every field.
        let back: ViewNode = serde_json::from_str(&serde_json::to_string(&v).unwrap()).unwrap();
        assert_eq!(back, v);
    }
}
