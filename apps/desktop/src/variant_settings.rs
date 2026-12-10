//! Variant-settings designer file: scenes `variant-settings-a|b`
//! (`which` = 1|2). Owns the whole root element for those scenes.

use super::*;

pub fn variant_settings(s: &State, which: u8) -> El {
    let _ = s;
    let suffix = match which {
        1 => "a",
        _ => "b",
    };
    col()
        .key("variant-settings")
        .w_full()
        .h_full()
        .fill(c(APP_BG))
        .center()
        .child(
            text(format!("variant-settings-{suffix}"))
                .font(body(20.0, 600.0))
                .color(c(TEXT)),
        )
}
