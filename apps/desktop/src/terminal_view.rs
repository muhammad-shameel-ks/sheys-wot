//! The Terminal tab's content.

use super::*;

/// The terminals of `target`, filling the space they are given.
pub(crate) fn view(_s: &State, _target: &side_panel::Target) -> El {
    side_panel::empty(
        "side-terminal",
        icons::Icon::Terminal,
        "No terminal here yet",
        "Terminals will open in this tab.",
    )
}
