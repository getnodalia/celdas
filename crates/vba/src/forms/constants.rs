// SPDX-License-Identifier: MIT OR Apache-2.0
//! The constants of forms: those of `Show` and `QueryClose`, and the `fm…` of the controls.

/// The value of `name` (lower case).
pub(crate) fn constant(name: &str) -> Option<i32> {
    Some(match name {
        "vbmodeless" | "vbformcontrolmenu" => 0,
        "vbmodal" | "vbformcode" => 1,
        "vbappwindows" => 2,
        "vbapptaskmanager" => 3,
        "fmmultiselectsingle" | "fmstyledropdowncombo" | "fmliststyleplain" | "fmbackstyletransparent" | "fmborderstylenone" => 0,
        "fmmultiselectmulti" | "fmliststyleoption" | "fmbackstyleopaque" | "fmborderstylesingle" => 1,
        "fmmultiselectextended" | "fmstyledropdownlist" => 2,
        "fmspecialeffectflat" | "fmscrollbarsnone" | "fmmatchentryfirstletter" | "fmorientationvertical" | "fmpicturesizemodeclip" => 0,
        "fmspecialeffectraised" | "fmscrollbarshorizontal" | "fmmatchentrycomplete" | "fmorientationhorizontal" => 1,
        "fmspecialeffectsunken" | "fmscrollbarsvertical" | "fmmatchentrynone" => 2,
        "fmspecialeffectetched" | "fmscrollbarsboth" | "fmpicturesizemodezoom" => 3,
        "fmspecialeffectbump" => 6,
        "fmpicturesizemodestretch" => 1,
        "fmorientationauto" => -1,
        "fmtextalignleft" | "fmbuttonleft" | "fmshiftmask" => 1,
        "fmtextaligncenter" | "fmbuttonright" | "fmctrlmask" => 2,
        "fmtextalignright" => 3,
        "fmbuttonmiddle" | "fmaltmask" => 4,
        "fmcycleallforms" | "fmtabstyletabs" | "fmtaborientationtop" | "fmalignmentleft" | "fmenterfieldbehaviorselectall" => 0,
        "fmtabstylebuttons" | "fmtaborientationbottom" | "fmalignmentright" | "fmenterfieldbehaviorrecallselection" => 1,
        "fmcyclecurrentform" | "fmtabstylenone" | "fmtaborientationleft" => 2,
        "fmtaborientationright" => 3,
        "fmtop" | "fmdropbuttonstyleplain" | "fmshowdropbuttonwhennever" => 0,
        "fmbottom" | "fmdropbuttonstylearrow" | "fmshowdropbuttonwhenfocus" => 1,
        "fmdropbuttonstyleellipsis" | "fmshowdropbuttonwhenalways" => 2,
        "fmdropbuttonstylereduce" => 3,
        _ => return None,
    })
}
