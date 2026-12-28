//! Preserve the model's serialized variants. Only Foundation knows BIFF codes
//! and SpreadsheetML spellings. Both directions must cover every variant.

use celdas_model::{BorderStyle, HAlign, PatternType, Underline, VAlign, VertAlign};
use nodalia_sheet as sheet;

pub(crate) trait StyleValue: Sized {
    type Wire;
    fn from_sheet(value: Self::Wire) -> Self;
    fn from_xml(value: &str) -> Option<Self>;
    fn xml_name(self) -> &'static str;
}

macro_rules! bind {
    ($model:ident, $wire:ident, $($v:ident),+ $(,)?) => {
        impl StyleValue for $model {
            type Wire = sheet::$wire;

            fn from_sheet(value: Self::Wire) -> Self {
                match value { $(sheet::$wire::$v => Self::$v,)+ }
            }

            fn from_xml(value: &str) -> Option<Self> {
                sheet::$wire::from_xml(value).map(Self::from_sheet)
            }

            fn xml_name(self) -> &'static str {
                match self { $(Self::$v => sheet::$wire::$v.xml_name(),)+ }
            }
        }
    };
}

bind!(Underline, Underline, None, Single, Double, SingleAccounting, DoubleAccounting);
bind!(VertAlign, Script, Baseline, Superscript, Subscript);
bind!(HAlign, HAlign, General, Left, Center, Right, Fill, Justify, CenterAcross, Distributed);
bind!(VAlign, VAlign, Top, Center, Bottom, Justify, Distributed);
bind!(
    BorderStyle,
    BorderStyle,
    None,
    Thin,
    Medium,
    Thick,
    Dashed,
    Dotted,
    Double,
    Hair,
    MediumDashed,
    DashDot,
    MediumDashDot,
    DashDotDot,
    MediumDashDotDot,
    SlantDashDot,
);
bind!(
    PatternType,
    Pattern,
    None,
    Solid,
    Gray50,
    Gray75,
    Gray25,
    Gray125,
    Gray0625,
    DarkHorizontal,
    DarkVertical,
    DarkDown,
    DarkUp,
    DarkGrid,
    DarkTrellis,
    LightHorizontal,
    LightVertical,
    LightDown,
    LightUp,
    LightGrid,
    LightTrellis,
);
