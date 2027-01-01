//! QR codes, always dark on white so any phone camera reads them.
use crate::R_CONTROL;
use crate::fixed;
use qrcodegen::{QrCode, QrCodeEcc};
use rune::shape::Shape;
use rune::{El, canvas, el};

/// Empty modules around the code; scanners need them.
const QUIET: i32 = 4;

/// `None` when the text is too long to scan off a screen.
fn encode(content: &str) -> Option<QrCode> {
    if content.len() > 1000 {
        return None;
    }
    QrCode::encode_text(content, QrCodeEcc::Low).ok()
}

/// The code for `content`, about `size` points wide.
pub(crate) fn view(key: &str, content: &str, size: f32) -> Option<El> {
    let code = encode(content)?;
    let modules = code.size() + 2 * QUIET;
    // Whole points per module keep the edges sharp.
    let module = (size / modules as f32).floor().max(2.0);
    let side = module * modules as f32;
    Some(
        el().key(key.to_string())
            .role("image")
            .label("QR code")
            .size(side, side)
            .radius(R_CONTROL)
            .fill(fixed("#ffffff"))
            .child(canvas(shape(&code, module)).size(side, side)),
    )
}

/// One rectangle per horizontal run of dark modules.
fn shape(code: &QrCode, module: f32) -> Shape {
    let mut out = Shape::new();
    for y in 0..code.size() {
        let mut x = 0;
        while x < code.size() {
            let start = x;
            while code.get_module(x, y) {
                x += 1;
            }
            if x > start {
                let at = |m: i32| (m + QUIET) as f32 * module;
                let run = (x - start) as f32 * module;
                out = out.rect([at(start), at(y), run, module], fixed("#000000"));
            }
            x += 1;
        }
    }
    out
}
