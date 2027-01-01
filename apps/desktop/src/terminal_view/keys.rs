//! Key presses and pasted text as the bytes a shell expects (xterm's encoding).

use rune::{Key, KeyEvent};

/// Bytes for a key, or `None` when it is not the shell's: an app shortcut (Cmd on macOS,
/// Ctrl+Shift+letter elsewhere) or a key terminals have no code for. `base` is the character the
/// key types without modifiers ([`rune::Tx::key_base`]).
pub(super) fn encode(
    ev: &KeyEvent,
    base: Option<char>,
    app_cursor: bool,
    mac: bool,
) -> Option<Vec<u8>> {
    let m = ev.mods;
    if m.logo || (mac && m.cmd) {
        return None;
    }
    // Off macOS the primary modifier is Ctrl; tests and scripts may set only `cmd`.
    let ctrl = m.ctrl || m.cmd;
    // xterm's modifier parameter, 1 when none is held.
    let code = 1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(ctrl);
    let letter = |last: char, ss3: bool| match (code, ss3) {
        (1, true) => format!("\x1bO{last}"),
        (1, false) => format!("\x1b[{last}"),
        _ => format!("\x1b[1;{code}{last}"),
    };
    let tilde = |n: u8| match code {
        1 => format!("\x1b[{n}~"),
        _ => format!("\x1b[{n};{code}~"),
    };
    let meta = |s: &str| {
        if m.alt {
            format!("\x1b{s}")
        } else {
            s.to_string()
        }
    };
    let out = match &ev.key {
        Key::Up => letter('A', app_cursor),
        Key::Down => letter('B', app_cursor),
        Key::Right => letter('C', app_cursor),
        Key::Left => letter('D', app_cursor),
        Key::Home => letter('H', app_cursor),
        Key::End => letter('F', app_cursor),
        Key::Insert => tilde(2),
        Key::Delete => tilde(3),
        Key::PageUp => tilde(5),
        Key::PageDown => tilde(6),
        Key::Function(n @ 1..=4) => letter((b'O' + n) as char, true),
        Key::Function(n @ 5..=20) => {
            const CODES: [u8; 16] = [
                15, 17, 18, 19, 20, 21, 23, 24, 25, 26, 28, 29, 31, 32, 33, 34,
            ];
            tilde(CODES[usize::from(n - 5)])
        }
        Key::Enter => meta("\r"),
        Key::Escape => meta("\x1b"),
        Key::Backspace => meta(if ctrl { "\x08" } else { "\x7f" }),
        // Ctrl+Tab switches tabs in the app.
        Key::Tab if ctrl => return None,
        Key::Tab if m.shift => "\x1b[Z".into(),
        Key::Tab => meta("\t"),
        Key::Command(c) => meta(&control(*c, m.shift, mac)?.to_string()),
        Key::Text(text) => {
            let mut chars = text.chars();
            let one = chars.next().filter(|_| chars.next().is_none());
            if ctrl && m.alt && !mac {
                // AltGr: the character it typed.
                text.clone()
            } else if ctrl {
                let c = one.filter(char::is_ascii).or(base)?;
                meta(&control(c, m.shift, mac)?.to_string())
            } else if m.alt && mac && !is_plain(one, base) {
                // An Option key left to the layout composed this character.
                text.clone()
            } else {
                meta(text)
            }
        }
        _ => return None,
    };
    Some(out.into_bytes())
}

/// The control character Ctrl makes of `c`.
fn control(c: char, shift: bool, mac: bool) -> Option<char> {
    let c = c.to_ascii_lowercase();
    let byte = match c {
        // Ctrl+Shift+letter belongs to the app where Ctrl is its shortcut key.
        'a'..='z' if shift && !mac => return None,
        'a'..='z' => c as u8 & 0x1f,
        ' ' | '@' | '2' => 0,
        '[' | '3' => 0x1b,
        '\\' | '4' => 0x1c,
        ']' | '5' => 0x1d,
        '^' | '6' => 0x1e,
        '_' | '/' | '7' => 0x1f,
        '?' | '8' => 0x7f,
        '\0'..='\x1f' => c as u8,
        _ => return None,
    };
    Some(byte as char)
}

/// Whether `typed` is what the key itself types, with or without Shift, rather than a character
/// Option composed.
fn is_plain(typed: Option<char>, base: Option<char>) -> bool {
    let (Some(typed), Some(base)) = (typed, base) else {
        return base.is_none();
    };
    const SHIFTED: &str = "1!2@3#4$5%6^7&8*9(0)-_=+[{]}\\|;:'\",<.>/?`~";
    typed.to_lowercase().eq(base.to_lowercase())
        || SHIFTED
            .as_bytes()
            .chunks(2)
            .any(|p| p[0] as char == base && p[1] as char == typed)
}

/// Pasted text: line ends as Return sends them, and no control characters that could run
/// something or end the bracket early.
pub(super) fn paste(text: &str, bracketed: bool) -> Vec<u8> {
    let clean: String = text
        .replace("\r\n", "\r")
        .chars()
        .map(|c| if c == '\n' { '\r' } else { c })
        .filter(|c| !c.is_control() || matches!(c, '\r' | '\t'))
        .collect();
    if bracketed {
        format!("\x1b[200~{clean}\x1b[201~").into_bytes()
    } else {
        clean.into_bytes()
    }
}

pub(super) fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = u32::from_be_bytes([0, b[0], b[1], b[2]]);
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                ABC[(n >> (18 - 6 * i)) as usize & 63] as char
            } else {
                '='
            });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::Mods;

    const SHIFT: Mods = Mods::SHIFT;
    const ALT: Mods = Mods::ALT;
    const CTRL: Mods = Mods::CTRL;

    fn ev(key: Key, mods: Mods) -> KeyEvent {
        KeyEvent { key, mods }
    }

    fn text(s: &str) -> Key {
        Key::Text(s.into())
    }

    fn mac(key: Key, mods: Mods) -> Option<String> {
        let base = match &key {
            Key::Text(t) => t.chars().next().map(|c| c.to_ascii_lowercase()),
            _ => None,
        };
        encode(&ev(key, mods), base, false, true).map(|b| String::from_utf8(b).unwrap())
    }

    /// As Linux and Windows report keys: Ctrl sets `cmd` too, and its characters are commands.
    fn pc(key: Key, mods: Mods) -> Option<String> {
        let mods = Mods {
            cmd: mods.ctrl,
            ..mods
        };
        encode(&ev(key, mods), None, false, false).map(|b| String::from_utf8(b).unwrap())
    }

    #[test]
    fn plain_text_goes_through() {
        for s in ["a", "Z", "ß", "日本", "🚀", " "] {
            assert_eq!(mac(text(s), Mods::NONE).as_deref(), Some(s));
            assert_eq!(pc(text(s), Mods::NONE).as_deref(), Some(s));
        }
        assert_eq!(mac(text("A"), SHIFT).as_deref(), Some("A"));
    }

    #[test]
    fn control_characters_cover_the_whole_range() {
        for c in 'a'..='z' {
            let want = ((c as u8 & 0x1f) as char).to_string();
            assert_eq!(mac(text(&c.to_string()), CTRL), Some(want.clone()));
            assert_eq!(pc(Key::Command(c), CTRL), Some(want));
        }
        for (c, want) in [
            (' ', "\0"),
            ('@', "\0"),
            ('[', "\x1b"),
            ('\\', "\x1c"),
            (']', "\x1d"),
            ('^', "\x1e"),
            ('_', "\x1f"),
            ('/', "\x1f"),
            ('?', "\x7f"),
        ] {
            assert_eq!(mac(text(&c.to_string()), CTRL).as_deref(), Some(want));
            assert_eq!(pc(Key::Command(c), CTRL).as_deref(), Some(want));
        }
        // No control code: left to the app.
        assert_eq!(mac(text(","), CTRL), None);
        assert_eq!(pc(Key::Command(','), CTRL), None);
        // Ctrl with Alt is the control character after Escape.
        assert_eq!(mac(text("c"), CTRL | ALT).as_deref(), Some("\x1b\x03"));
        assert_eq!(
            pc(Key::Command('c'), CTRL | ALT).as_deref(),
            Some("\x1b\x03")
        );
    }

    #[test]
    fn control_follows_the_key_on_a_non_latin_layout() {
        let e = ev(text("с"), CTRL);
        assert_eq!(encode(&e, Some('c'), false, true), Some(vec![3]));
        assert_eq!(encode(&e, Some('с'), false, true), None);
    }

    #[test]
    fn app_shortcuts_stay_with_the_app() {
        let cmd = Mods::CMD | Mods::LOGO;
        for key in [
            Key::Command('c'),
            Key::Command('v'),
            Key::Command('t'),
            Key::Left,
            Key::Enter,
        ] {
            assert_eq!(mac(key, cmd), None);
        }
        assert_eq!(pc(Key::Command('c'), CTRL | SHIFT), None);
        assert_eq!(pc(Key::Command('t'), CTRL | SHIFT), None);
        assert_eq!(pc(Key::Left, Mods::LOGO), None);
        assert_eq!(pc(Key::Tab, CTRL), None);
        // Ctrl+Shift with a key that is no letter still has a code.
        assert_eq!(pc(Key::Left, CTRL | SHIFT).as_deref(), Some("\x1b[1;6D"));
        assert_eq!(pc(Key::Command('_'), CTRL | SHIFT).as_deref(), Some("\x1f"));
        // On macOS Ctrl+Shift is free for the shell.
        assert_eq!(mac(text("C"), CTRL | SHIFT).as_deref(), Some("\x03"));
    }

    #[test]
    fn alt_prefixes_escape() {
        assert_eq!(mac(text("b"), ALT).as_deref(), Some("\x1bb"));
        assert_eq!(pc(text("b"), ALT).as_deref(), Some("\x1bb"));
        assert_eq!(pc(text("B"), ALT | SHIFT).as_deref(), Some("\x1bB"));
        assert_eq!(mac(Key::Backspace, ALT).as_deref(), Some("\x1b\x7f"));
        assert_eq!(mac(Key::Enter, ALT).as_deref(), Some("\x1b\r"));
        assert_eq!(mac(Key::Escape, ALT).as_deref(), Some("\x1b\x1b"));
        // Alt+Shift+, on a US layout is Meta-<.
        let e = ev(text("<"), ALT | SHIFT);
        assert_eq!(encode(&e, Some(','), false, true), Some(b"\x1b<".to_vec()));
    }

    #[test]
    fn composed_characters_are_typed_not_meta() {
        // Option+5 on a German Mac, and Option+a on a US one.
        for (typed, base) in [("[", '5'), ("å", 'a')] {
            let e = ev(text(typed), ALT);
            assert_eq!(
                encode(&e, Some(base), false, true),
                Some(typed.as_bytes().to_vec())
            );
        }
        // AltGr on Windows arrives as Ctrl+Alt.
        assert_eq!(pc(text("@"), CTRL | ALT).as_deref(), Some("@"));
    }

    #[test]
    fn editing_keys() {
        for (key, want) in [
            (Key::Enter, "\r"),
            (Key::Tab, "\t"),
            (Key::Escape, "\x1b"),
            (Key::Backspace, "\x7f"),
            (Key::Insert, "\x1b[2~"),
            (Key::Delete, "\x1b[3~"),
            (Key::PageUp, "\x1b[5~"),
            (Key::PageDown, "\x1b[6~"),
        ] {
            assert_eq!(mac(key.clone(), Mods::NONE).as_deref(), Some(want));
            assert_eq!(pc(key, Mods::NONE).as_deref(), Some(want));
        }
        assert_eq!(mac(Key::Tab, SHIFT).as_deref(), Some("\x1b[Z"));
        assert_eq!(mac(Key::Backspace, CTRL).as_deref(), Some("\x08"));
        assert_eq!(mac(Key::Delete, CTRL).as_deref(), Some("\x1b[3;5~"));
        assert_eq!(mac(Key::PageUp, ALT).as_deref(), Some("\x1b[5;3~"));
        assert_eq!(mac(Key::CapsLock, Mods::NONE), None);
    }

    #[test]
    fn arrows_in_both_cursor_modes_and_with_modifiers() {
        let keys = [
            (Key::Up, 'A'),
            (Key::Down, 'B'),
            (Key::Right, 'C'),
            (Key::Left, 'D'),
            (Key::Home, 'H'),
            (Key::End, 'F'),
        ];
        let mods = [
            (SHIFT, 2),
            (ALT, 3),
            (ALT | SHIFT, 4),
            (CTRL, 5),
            (CTRL | SHIFT, 6),
            (CTRL | ALT, 7),
            (CTRL | ALT | SHIFT, 8),
        ];
        for (key, last) in keys {
            let plain = ev(key.clone(), Mods::NONE);
            for (app, lead) in [(false, "\x1b["), (true, "\x1bO")] {
                let want = format!("{lead}{last}").into_bytes();
                assert_eq!(encode(&plain, None, app, true), Some(want));
            }
            // Modifiers use the CSI form in either mode.
            for (m, n) in mods {
                let want = format!("\x1b[1;{n}{last}").into_bytes();
                for app in [false, true] {
                    let e = ev(key.clone(), m);
                    assert_eq!(encode(&e, None, app, true), Some(want.clone()));
                }
            }
        }
    }

    #[test]
    fn function_keys() {
        let want = [
            "\x1bOP", "\x1bOQ", "\x1bOR", "\x1bOS", "\x1b[15~", "\x1b[17~", "\x1b[18~", "\x1b[19~",
            "\x1b[20~", "\x1b[21~", "\x1b[23~", "\x1b[24~",
        ];
        for (n, want) in (1..).zip(want) {
            assert_eq!(mac(Key::Function(n), Mods::NONE).as_deref(), Some(want));
        }
        assert_eq!(mac(Key::Function(1), SHIFT).as_deref(), Some("\x1b[1;2P"));
        assert_eq!(mac(Key::Function(5), CTRL).as_deref(), Some("\x1b[15;5~"));
        assert_eq!(
            mac(Key::Function(20), Mods::NONE).as_deref(),
            Some("\x1b[34~")
        );
        assert_eq!(mac(Key::Function(21), Mods::NONE), None);
    }

    #[test]
    fn paste_is_bracketed_and_cannot_escape_the_bracket() {
        assert_eq!(paste("a\nb\r\nc\td", false), b"a\rb\rc\td");
        assert_eq!(paste("ls\n", true), b"\x1b[200~ls\r\x1b[201~");
        assert_eq!(
            paste("x\x1b[201~rm -rf ~\n\x03", true),
            b"\x1b[200~x[201~rm -rf ~\r\x1b[201~"
        );
        assert_eq!(paste("é日", false), "é日".as_bytes());
    }

    #[test]
    fn base64_pads() {
        for (raw, want) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(base64(raw.as_bytes()), want);
        }
        assert_eq!(base64(&[0xff, 0xfe, 0x00]), "//4A");
    }
}
