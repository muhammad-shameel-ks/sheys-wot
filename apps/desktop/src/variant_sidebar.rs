//! Variant-sidebar designer file: scenes `variant-sidebar-a|b`
//! (`which` = 1|2). Owns the whole root element for those scenes.

use super::*;

pub fn variant_sidebar(s: &State, which: u8) -> El {
    let _ = s;
    let suffix = match which {
        1 => "a",
        _ => "b",
    };
    col()
        .key("variant-sidebar")
        .w_full()
        .h_full()
        .fill(c(SIDEBAR_BG))
        .center()
        .child(
            text(format!("variant-sidebar-{suffix}"))
                .font(body(20.0, 600.0))
                .color(c(TEXT)),
        )
}
