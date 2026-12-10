//! Variant-messages designer file: scenes `variant-messages-a|b|c`
//! (`which` = 1|2|3). Owns the whole root element for those scenes.

use super::*;

pub fn variant_messages(s: &State, which: u8) -> El {
    let _ = s;
    let suffix = match which {
        1 => "a",
        2 => "b",
        _ => "c",
    };
    col()
        .key("variant-messages")
        .w_full()
        .h_full()
        .fill(c(APP_BG))
        .center()
        .child(
            text(format!("variant-messages-{suffix}"))
                .font(body(20.0, 600.0))
                .color(c(TEXT)),
        )
}
