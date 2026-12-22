//! The X11 helper process, after the original's --osd-helper, --notification-helper and
//! --record-border-helper: where the compositor has no layer shell (GNOME) or the session
//! is X11, this binary runs a second time on the X server (XWayland on GNOME) and draws
//! the card, the pill and dot, the recording frame and the scrolling capture's badge in
//! override-redirect windows, which sit over fullscreen windows and never take the focus.
//!
//! The parent writes lines to the helper's stdin and reads tokens from its stdout. The
//! stdin pipe is the lifeline: its end, the parent closing it or dying, ends the helper.

pub use crate::scroll::shape::Shape;
use gpui::{App, Bounds, Entity, Render, Task, Window, WindowBackgroundAppearance, WindowBounds, WindowHandle, WindowKind, WindowOptions, point, px, size};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, ChildStdin, Command, Stdio},
    rc::Rc,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    time::Duration,
};

/// UNISIC_GPUI_HELPER=1 uses the helper wherever an X server answers, 0 never: the
/// original's UNISIC_NOTIFY_HELPER and UNISIC_RECORD_BORDER.
pub const FORCE: &str = "UNISIC_GPUI_HELPER";
/// Lines either way that nobody read yet; a full pipe then makes the writer wait.
const QUEUE: usize = 64;
/// How often a side looks for the other's lines.
pub const POLL: Duration = Duration::from_millis(50);

static INSIDE: AtomicBool = AtomicBool::new(false);

/// Whether this process is a helper: it opens its windows through `open`.
pub fn inside() -> bool {
    INSIDE.load(Ordering::Relaxed)
}

/// capNotificationHelper and recordBorderViaHelper: an X server to draw on, and no layer
/// shell to draw with. `compositor` is `App::compositor_name`.
pub fn wanted(compositor: &str) -> bool {
    if inside() {
        return false;
    }
    chosen(std::env::var(FORCE).ok().as_deref(), std::env::var_os("DISPLAY").is_some(), compositor != "Wayland" || !unisic_shell::dialogs::capable("layer-shell"))
}

fn chosen(force: Option<&str>, display: bool, no_layer_shell: bool) -> bool {
    display
        && match force {
            Some("1") => true,
            Some("0") => false,
            _ => no_layer_shell,
        }
}

/// A running helper. Dropping it closes its stdin, which ends it; one that does not go
/// within a second is killed.
pub struct Helper {
    child: Option<Child>,
    stdin: Option<ChildStdin>,
    tokens: Receiver<String>,
}

impl Helper {
    /// This binary again with `args`, on the X server whatever the parent runs on.
    pub fn spawn(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let exe = std::env::current_exe().map_err(|e| format!("the helper's binary: {e}"))?;
        Self::run(Command::new(exe).args(args).env_remove("WAYLAND_DISPLAY"))
    }

    fn run(command: &mut Command) -> Result<Self, String> {
        let mut child = command.stdin(Stdio::piped()).stdout(Stdio::piped()).spawn().map_err(|e| format!("starting the helper: {e}"))?;
        let (stdin, stdout) = (child.stdin.take(), child.stdout.take());
        let (send, tokens) = mpsc::sync_channel(QUEUE);
        // Ends with the helper's stdout, or when this side stopped listening.
        let read = move || {
            for line in stdout.into_iter().flat_map(|out| BufReader::new(out).lines()).map_while(Result::ok) {
                if send.send(line).is_err() {
                    break;
                }
            }
        };
        std::thread::Builder::new().name("helper-tokens".into()).spawn(read).map_err(|e| format!("the helper's reader: {e}"))?;
        Ok(Helper { child: Some(child), stdin, tokens })
    }

    /// One line to the helper; false when it is gone.
    pub fn send(&mut self, line: &str) -> bool {
        let Some(stdin) = &mut self.stdin else { return false };
        writeln!(stdin, "{line}").and_then(|_| stdin.flush()).is_ok()
    }

    /// The tokens the helper wrote since the last call, and whether it is still there.
    pub fn poll(&self) -> (Vec<String>, bool) {
        let mut tokens = Vec::new();
        loop {
            match self.tokens.try_recv() {
                Ok(token) => tokens.push(token),
                Err(TryRecvError::Empty) => return (tokens, true),
                Err(TryRecvError::Disconnected) => return (tokens, false),
            }
        }
    }
}

impl Drop for Helper {
    fn drop(&mut self) {
        self.stdin = None;
        let Some(mut child) = self.child.take() else { return };
        // Reaped off this thread: the helper needs a moment to see the end of its stdin.
        let reap = move || {
            for _ in 0..20 {
                if !matches!(child.try_wait(), Ok(None)) {
                    return;
                }
                std::thread::sleep(POLL);
            }
            let _ = child.kill();
            let _ = child.wait();
        };
        let _ = std::thread::Builder::new().name("helper-reap".into()).spawn(reap);
    }
}

/// A token to the parent. A parent that is gone is no error: the lifeline ends the helper.
pub fn say(token: &str) {
    let mut out = std::io::stdout().lock();
    let _ = writeln!(out, "{token}").and_then(|_| out.flush());
}

/// Marks this process as a helper, before it shows anything.
pub fn enter() {
    INSIDE.store(true, Ordering::Relaxed);
}

/// Gives `on_line` every line of this helper's stdin, on the main thread. The end of
/// stdin quits the app.
pub fn lifeline(cx: &mut App, mut on_line: impl FnMut(&str, &mut App) + 'static) {
    let (send, lines) = mpsc::sync_channel::<String>(QUEUE);
    let read = move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                break;
            }
        }
    };
    if std::thread::Builder::new().name("helper-lifeline".into()).spawn(read).is_err() {
        return cx.quit();
    }
    cx.spawn(async move |cx| {
        loop {
            loop {
                match lines.try_recv() {
                    Ok(line) => cx.update(|cx| on_line(&line, cx)),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return cx.update(|cx| cx.quit()),
                }
            }
            cx.background_executor().timer(POLL).await;
        }
    })
    .detach();
}

/// The name that has the helper look the primary monitor up.
pub const PRIMARY: &str = "primary";

/// The first five arguments of every helper: the screen's name and logical geometry, as
/// the parent knows them. An empty name with no size leaves the choice to the helper.
pub fn screen_args(screen: Option<(&str, [i32; 4])>) -> Vec<String> {
    let (name, geometry) = screen.unwrap_or_default();
    std::iter::once(name.to_string()).chain(geometry.map(|v| v.to_string())).collect()
}

/// The monitor those arguments name, in root pixels: resolveScreen.
pub fn monitor(args: &[String]) -> Result<[i32; 4], String> {
    let name = args.first().map(String::as_str).unwrap_or_default();
    let mut geometry = [0; 4];
    for (slot, arg) in geometry.iter_mut().zip(args.iter().skip(1)) {
        *slot = arg.parse().map_err(|_| format!("the helper's screen: {arg} is not a number"))?;
    }
    let monitors = unisic_record::x11::monitors(None)?;
    let primary = (name == PRIMARY).then(unisic_capture::primary_screen).flatten();
    pick(&monitors, primary.as_ref().map_or(name, |(name, ..)| name), geometry).ok_or_else(|| "the X server lists no monitor".into())
}

/// The part of that monitor beside the desktop's panels: QScreen::availableGeometry.
pub fn work_area(args: &[String]) -> Result<[i32; 4], String> {
    monitor(args).map(|monitor| beside_panels(monitor, unisic_capture::x11_work_area()))
}

/// The whole monitor where the work area is unknown or lies beside it.
fn beside_panels(monitor @ [x, y, w, h]: [i32; 4], area: Option<[i32; 4]>) -> [i32; 4] {
    let Some([ax, ay, aw, ah]) = area else { return monitor };
    let (left, top) = (x.max(ax), y.max(ay));
    let (width, height) = ((x + w).min(ax + aw) - left, (y + h).min(ay + ah) - top);
    if width > 0 && height > 0 { [left, top, width, height] } else { monitor }
}

/// By name, else by geometry, else the first, which is the one under the pointer.
fn pick(monitors: &[(String, [i32; 4])], name: &str, geometry: [i32; 4]) -> Option<[i32; 4]> {
    let named = monitors.iter().find(|(n, _)| !name.is_empty() && n == name);
    named.or_else(|| monitors.iter().find(|(_, g)| *g == geometry)).or(monitors.first()).map(|(_, g)| *g)
}

/// An override-redirect window on `place(scale)` (root pixels), which shows nothing and
/// takes no input until its view sets the shape it is built with. A helper that cannot
/// have its window or its shape is of no use and ends, which the parent sees.
pub fn open<V: Render + 'static>(
    cx: &mut App,
    place: impl FnOnce(f32) -> [i32; 4] + 'static,
    build: impl FnOnce(Rc<Shape>, [i32; 4], &mut Window, &mut App) -> Entity<V> + 'static,
) -> Task<Option<WindowHandle<V>>> {
    let options = WindowOptions {
        // Shape::new puts it in place; until then it is empty.
        window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(0.), px(0.)), size(px(1.), px(1.))))),
        kind: WindowKind::PopUp,
        focus: false,
        show: true,
        is_movable: false,
        is_resizable: false,
        is_minimizable: false,
        window_background: WindowBackgroundAppearance::Transparent,
        app_id: Some(unisic_shell::DESKTOP_ID.into()),
        titlebar: None,
        ..Default::default()
    };
    let fail = |e: String| -> ! {
        eprintln!("unisic-gpui: helper: {e}");
        std::process::exit(1)
    };
    let opened = cx.open_window(options, move |window, cx| {
        let geometry = place(window.scale_factor());
        let shape = Shape::new(window, geometry).unwrap_or_else(|e| fail(e));
        build(Rc::new(shape), geometry, window, cx)
    });
    cx.spawn(async move |_| Some(opened.await.unwrap_or_else(|e| fail(e.to_string()))))
}

/// The whole of a window `geometry` wide and high, in device pixels: for `Shape::set` at scale 1.
pub fn whole([_, _, w, h]: [i32; 4]) -> Bounds<gpui::Pixels> {
    Bounds::new(point(px(0.), px(0.)), size(px(w as f32), px(h as f32)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_helper_is_chosen_as_the_original_does() {
        assert!(chosen(None, true, true), "no layer shell and an X server");
        assert!(!chosen(None, true, false), "a layer shell draws it");
        assert!(!chosen(None, false, true), "nothing to draw on");
        assert!(chosen(Some("1"), true, false), "forced");
        assert!(!chosen(Some("1"), false, false), "forced, but no X server");
        assert!(!chosen(Some("0"), true, true), "turned off");
    }

    #[test]
    fn the_screen_is_found_by_name_then_geometry_then_the_first() {
        let monitors = [("DP-1".to_string(), [0, 0, 1920, 1080]), ("HDMI-1".to_string(), [1920, 0, 1280, 720])];
        assert_eq!(pick(&monitors, "HDMI-1", [0, 0, 1920, 1080]), Some([1920, 0, 1280, 720]));
        assert_eq!(pick(&monitors, "XWAYLAND1", [1920, 0, 1280, 720]), Some([1920, 0, 1280, 720]));
        assert_eq!(pick(&monitors, "", [0; 4]), Some([0, 0, 1920, 1080]));
        assert_eq!(pick(&[], "DP-1", [0; 4]), None);
    }

    #[test]
    fn panels_are_cut_from_the_monitor_they_are_on() {
        let right = [1920, 0, 1280, 720];
        assert_eq!(beside_panels([0, 0, 1500, 1000], Some([0, 0, 1500, 968])), [0, 0, 1500, 968]);
        assert_eq!(beside_panels(right, Some([40, 30, 3160, 1050])), [1920, 30, 1280, 690]);
        assert_eq!(beside_panels(right, Some([0, 0, 1920, 1080])), right);
        assert_eq!(beside_panels(right, None), right);
        assert_eq!(screen_args(Some(("DP-1", [0, 0, 1920, 1080]))), ["DP-1", "0", "0", "1920", "1080"]);
        assert_eq!(screen_args(None), ["", "0", "0", "0", "0"]);
    }

    /// The pipes both ways, and the lifeline: a child that reads its stdin to the end.
    #[test]
    fn a_helper_answers_and_ends_with_its_stdin() {
        let mut helper = Helper::run(Command::new("sh").args(["-c", "while read line; do echo \"got $line\"; done; echo bye"])).expect("sh");
        assert!(helper.send("stop"));
        let wait = |helper: &Helper, n: usize| {
            let mut all = Vec::new();
            for _ in 0..100 {
                let (tokens, alive) = helper.poll();
                all.extend(tokens);
                if all.len() >= n || !alive {
                    break;
                }
                std::thread::sleep(POLL);
            }
            all
        };
        assert_eq!(wait(&helper, 1), ["got stop"]);
        helper.stdin = None;
        assert_eq!(wait(&helper, 1), ["bye"]);
        for _ in 0..100 {
            if !helper.poll().1 {
                return;
            }
            std::thread::sleep(POLL);
        }
        panic!("the helper outlived its stdin");
    }
}
