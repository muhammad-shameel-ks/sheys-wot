//! The in-app picture viewer: one image fitted over a dimmed window, with arrow keys through the
//! others it came with.
use crate::*;
use rune::SurfaceFit;
use std::path::PathBuf;

/// Decodes are shrunk to fit this box (in pixels, never enlarged), so a huge picture costs no
/// more memory than a large screen. Rune decodes off the UI thread.
const DECODE_BOX: [f32; 2] = [2560.0, 1600.0];
/// Room around the picture: the controls above it, the arrows beside it.
const TOP: f32 = 64.0;
const SIDE: f32 = 64.0;
const BOTTOM: f32 = 32.0;
const BUTTON: f32 = 32.0;
// Colours are `fixed`: a picture is looked at on a dark scrim in every theme.

/// The open viewer. Only the shown picture is held; closing frees it.
pub(crate) struct Lightbox {
    files: Vec<PathBuf>,
    index: usize,
    image: rune::Image,
    /// Still decoding: the view has no size for it yet.
    pending: bool,
}

/// Whether this build can decode the file.
pub(crate) fn viewable(path: &std::path::Path) -> bool {
    path.is_absolute()
        && path.extension().is_some_and(|e| {
            ["png", "jpg", "jpeg"]
                .iter()
                .any(|x| e.eq_ignore_ascii_case(x))
        })
}

/// Show `images[index]`; the arrows step through the rest.
pub(crate) fn open(state: &mut State, images: Vec<PathBuf>, index: usize) {
    let (Some(cache), Some(path)) = (attachments::image_cache(state), images.get(index)) else {
        return;
    };
    let image = cache.file_resized(path, DECODE_BOX, 1.0, SurfaceFit::Fit);
    state.lightbox = Some(Lightbox {
        files: images,
        index,
        image,
        pending: true,
    });
}

fn close(s: &mut State) {
    s.lightbox = None;
}

fn step(s: &mut State, by: isize) {
    let Some(lb) = &s.lightbox else { return };
    let (files, n) = (lb.files.clone(), lb.files.len() as isize);
    let next = (lb.index as isize + by).rem_euclid(n) as usize;
    open(s, files, next);
}

/// Left and Right while the viewer is open. Escape is the modal's own.
pub(crate) fn key(s: &mut State, ev: &KeyEvent) -> bool {
    if s.lightbox.is_none() {
        return false;
    }
    match ev.key {
        Key::Left => step(s, -1),
        Key::Right => step(s, 1),
        _ => return false,
    }
    true
}

/// Whether the decode just finished, so the view has to size the picture.
pub(crate) fn tick(s: &mut State) -> bool {
    let Some(lb) = s.lightbox.as_mut().filter(|lb| lb.pending) else {
        return false;
    };
    if lb.image.intrinsic_size().is_none() && lb.image.error().is_none() {
        return false;
    }
    lb.pending = false;
    true
}

/// The size to draw a `size` picture in the `room`: fitted, never enlarged.
fn fit(size: [f32; 2], room: [f32; 2]) -> [f32; 2] {
    let k = (room[0] / size[0]).min(room[1] / size[1]).min(1.0);
    [(size[0] * k).round(), (size[1] * k).round()]
}

fn button(key: &str, label: &str, icon: icons::Icon, on_press: fn(&mut State)) -> El {
    el().key(key.to_string())
        .role("button")
        .label(label.to_string())
        .size(BUTTON, BUTTON)
        .shrink_by(0.0)
        .center()
        .radius(R_CONTROL)
        .fill(fixed("#1e1e1e"))
        .border(1.0, fixed(BORDER3))
        .hover_fill(fixed(BUBBLE_BOT))
        .press_scale(0.97)
        .token_press_motion(motion::INSTANT, motion::SNAP)
        .on_press(on_press)
        .child(icons::icon(&format!("{key}/icon"), icon, 16.0, fixed(TEXT)))
}

fn open_outside(s: &mut State, tx: &mut Tx) {
    let Some(lb) = &s.lightbox else { return };
    let path = lb.files[lb.index].clone();
    attachments::open(s, tx, &path);
}

pub(crate) fn view(s: &State, win_w: f32, win_h: f32) -> Option<El> {
    let lb = s.lightbox.as_ref()?;
    let path = &lb.files[lb.index];
    let name = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    let many = lb.files.len() > 1;

    let picture = match lb.image.intrinsic_size() {
        Some(size) => {
            let room = [win_w - 2.0 * SIDE, win_h - TOP - BOTTOM];
            let [w, h] = fit(size, room);
            el().key("lightbox-image")
                .label(name.clone())
                .size(w, h)
                .pixels_fit(lb.image.pixels(), SurfaceFit::Fit)
                // A press on the picture is not a press outside it.
                .on_press(|_: &mut State| {})
        }
        None => {
            let why = if lb.image.error().is_some() {
                format!("{name} can't be shown.")
            } else {
                "Loading\u{2026}".into()
            };
            text(why)
                .key("lightbox-status")
                .font(body(13.5, 400.0))
                .color(fixed(TEXT2))
        }
    };

    let mut bar = row()
        .key("lightbox-bar")
        .pin(Some(SIDE), Some(16.0), Some(16.0), None)
        .h(BUTTON)
        .gap(12.0)
        .justify_end()
        .center_y();
    if many {
        bar = bar.child(
            text(format!("{} of {}", lb.index + 1, lb.files.len()))
                .key("lightbox-count")
                .font(body(13.0, 500.0))
                .color(fixed(TEXT3)),
        );
    }
    bar = bar
        .child(
            el().key("lightbox-outside")
                .role("button")
                .label("Open in system viewer")
                .h(BUTTON)
                .px(12.0)
                .center()
                .radius(R_CONTROL)
                .hover_fill(fixed(BUBBLE_BOT))
                .press_scale(0.97)
                .token_press_motion(motion::INSTANT, motion::SNAP)
                .on_press(open_outside)
                .child(
                    text("Open in system viewer")
                        .font(body(13.0, 500.0))
                        .color(fixed(TEXT2)),
                ),
        )
        .child(button("lightbox-close", "Close", icons::Icon::X, close));

    let mut root = el()
        .key("lightbox")
        .label(name)
        .pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .w_full()
        .h_full()
        .fill(fixed("#000000e6"))
        .transition(Transition::opacity().springs(motion::pair::SNAP))
        .enter_in_instant()
        .modal(false, close)
        .on_press(close)
        .child(
            col()
                .key("lightbox-stage")
                .pin(Some(SIDE), Some(TOP), Some(SIDE), Some(BOTTOM))
                .center()
                .child(picture),
        )
        .child(bar);
    if many {
        let y = (win_h - BUTTON) / 2.0;
        root = root
            .child(
                button(
                    "lightbox-prev",
                    "Previous image",
                    icons::Icon::ChevronLeft,
                    |s| step(s, -1),
                )
                .absolute(16.0, y),
            )
            .child(
                button(
                    "lightbox-next",
                    "Next image",
                    icons::Icon::ChevronRight,
                    |s| step(s, 1),
                )
                .absolute(win_w - 16.0 - BUTTON, y),
            );
    }
    Some(root)
}

/// `--snap`: a sent picture opened, with a neighbour; `small` is one the window doesn't shrink.
pub(crate) fn scene(s: &mut State, small: bool) {
    attachments::sent_scene(s);
    attachments::setup(s, std::sync::Arc::new(|| {}));
    let here = std::env::current_dir().unwrap_or_default();
    let dir = ["apps/desktop", "."]
        .iter()
        .map(|d| here.join(d))
        .find(|d| d.join("demo/launch.png").is_file())
        .unwrap_or_default();
    let mut images = vec![
        dir.join("demo/launch.png"),
        dir.join("assets/logo/wot-256.png"),
    ];
    if small {
        images.reverse();
    }
    open(s, images, 0);
    if let Some(lb) = s.lightbox.as_mut() {
        let _ = lb.image.wait();
        lb.pending = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Env, Runtime};
    use std::sync::Arc;

    fn rt(s: State) -> Runtime<State> {
        let env = Env {
            system_dark: true,
            scale: 1.0,
        };
        let mut r = Runtime::new(s, crate::view, (900.0, 600.0), env);
        r.poll = Some(poll);
        frames(&mut r);
        r
    }

    fn frames(r: &mut Runtime<State>) {
        for _ in 0..30 {
            r.frame(1.0 / 60.0);
        }
    }

    fn click(r: &mut Runtime<State>, x: f32, y: f32) {
        r.pointer_down(x, y);
        r.pointer_up(x, y);
        frames(r);
    }

    fn tap(r: &mut Runtime<State>, key: &str) {
        let (x, y) = r.find(key).unwrap_or_else(|| panic!("{key} present"));
        click(r, x, y);
    }

    fn two() -> State {
        let mut s = demo_state();
        attachments::setup(&mut s, Arc::new(|| {}));
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("demo");
        open(
            &mut s,
            vec![dir.join("launch.png"), dir.join("gone.png")],
            0,
        );
        s
    }

    fn press(key: Key) -> KeyEvent {
        KeyEvent {
            key,
            mods: Default::default(),
        }
    }

    #[test]
    fn a_picture_is_fitted_but_never_enlarged() {
        assert_eq!(fit([400.0, 200.0], [1000.0, 800.0]), [400.0, 200.0]);
        assert_eq!(fit([4000.0, 2000.0], [1000.0, 800.0]), [1000.0, 500.0]);
        assert_eq!(fit([500.0, 2000.0], [1000.0, 800.0]), [200.0, 800.0]);
    }

    #[test]
    fn arrows_step_around_and_the_close_button_closes() {
        let mut s = two();
        assert!(key(&mut s, &press(Key::Right)));
        assert_eq!(s.lightbox.as_ref().unwrap().index, 1);
        assert!(key(&mut s, &press(Key::Right)));
        assert_eq!(s.lightbox.as_ref().unwrap().index, 0);
        assert!(key(&mut s, &press(Key::Left)));
        assert_eq!(s.lightbox.as_ref().unwrap().index, 1);

        let mut r = rt(s);
        tap(&mut r, "lightbox-close");
        assert!(r.state.lightbox.is_none());
        assert!(!key(&mut r.state, &press(Key::Left)));
    }

    #[test]
    fn escape_and_a_press_outside_close_but_one_on_the_picture_does_not() {
        for outside in [false, true] {
            let mut s = two();
            s.lightbox.as_ref().unwrap().image.wait().unwrap();
            assert!(tick(&mut s), "a finished decode asks for one rebuild");
            assert!(!tick(&mut s));
            let mut r = rt(s);
            tap(&mut r, "lightbox-image");
            assert!(r.state.lightbox.is_some(), "a press on the picture");
            if outside {
                click(&mut r, 8.0, 300.0);
            } else {
                r.key(press(Key::Escape));
                frames(&mut r);
            }
            assert!(r.state.lightbox.is_none(), "outside={outside}");
        }
    }
}
