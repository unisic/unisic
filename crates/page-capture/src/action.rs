// AppContext::runExternalAction: the program set up in Settings > After capture, run on
// each capture and recording. The runner itself is unisic_after::action.

use gpui::{App, AppContext as _, Global};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use unisic_after::action::{self, MAX_RUNNING, Outcome};
use unisic_capture::Image;
use unisic_i18n::{arg, tr};
use unisic_kit::{feedback::show_toast, settings};

#[derive(Default)]
struct Actions {
    running: usize,
    // Saved files a program still reads, which trash after upload leaves alone.
    reading: Vec<PathBuf>,
}

impl Global for Actions {}

/// Runs the program on `saved`, or on `image` written to a scratch PNG when the capture
/// was not saved. Nothing while it is off or has no command. A recording passes its file.
pub fn run(saved: Option<&Path>, image: Option<Arc<Image>>, cx: &mut App) {
    let command = settings::text(cx, "externalActionCommand");
    if !settings::flag(cx, "externalActionEnabled") || command.trim().is_empty() {
        return;
    }
    let timeout = Duration::from_secs(120);
    match (saved, image) {
        (Some(path), _) => launch(command, path.into(), false, timeout, cx),
        (None, Some(image)) => cx
            .spawn(async move |cx| {
                let dir = std::env::temp_dir();
                let stem = format!("unisic-action-{}", std::process::id());
                let written = cx.background_spawn(async move { unisic_after::save::save_named(&image, &dir, &stem, "png", 100) }).await;
                cx.update(|cx| match written {
                    Ok(saved) => launch(command, saved.path, true, timeout, cx),
                    Err(_) => show_toast(cx, tr("Could not prepare the external action input"), true),
                });
            })
            .detach(),
        (None, None) => {}
    }
}

/// True while a program reads `file`.
pub fn reads(file: &Path, cx: &App) -> bool {
    cx.try_global::<Actions>().is_some_and(|a| a.reading.iter().any(|p| p == file))
}

fn launch(command: String, input: PathBuf, scratch: bool, timeout: Duration, cx: &mut App) {
    let actions = cx.default_global::<Actions>();
    let started = match actions.running >= MAX_RUNNING {
        true => {
            if scratch {
                let _ = std::fs::remove_file(&input);
            }
            Err(arg(tr("%1 of them are already running, so this one was skipped. Wait for those to finish."), &[&MAX_RUNNING]))
        }
        false => action::start(&command, &input, scratch, timeout),
    };
    let mut running = match started {
        Ok(running) => running,
        Err(e) => return ended(Err(e), cx),
    };
    actions.running += 1;
    if !scratch {
        actions.reading.push(input.clone());
    }
    cx.spawn(async move |cx| {
        let outcome = loop {
            cx.background_executor().timer(Duration::from_millis(100)).await;
            if let Some(outcome) = running.poll() {
                break outcome;
            }
        };
        cx.update(|cx| {
            let actions = cx.default_global::<Actions>();
            actions.running -= 1;
            if let Some(at) = actions.reading.iter().position(|p| *p == input) {
                actions.reading.remove(at);
            }
            ended(outcome, cx);
        });
    })
    .detach();
}

fn ended(outcome: Outcome, cx: &mut App) {
    match outcome {
        Err(e) => show_toast(cx, arg(tr("External action failed: %1"), &[&e]), true),
        Ok(Some(output)) => {
            let file = output.clone();
            cx.background_spawn(async move {
                let preview = unisic_capture::image::open(&file).map(|i| i.to_rgba8()).unwrap_or_default();
                unisic_history::record(&file, &preview)
            })
            .detach();
            show_toast(cx, arg(tr("External action created %1"), &[&output.display()]), false);
        }
        Ok(None) => show_toast(cx, tr("External action finished"), false),
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    // The runner polls on a timer, which a test clock only moves when told to.
    fn wait_until(cx: &mut gpui::TestAppContext, done: impl Fn(&App) -> bool) {
        for _ in 0..300 {
            cx.advance_clock(Duration::from_millis(100));
            cx.run_until_parked_with_frame();
            if cx.update(|cx| done(cx)) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("still waiting, the toast says {:?}", cx.update(|cx| unisic_kit::feedback::toast_text(cx)));
    }

    fn wait_for_toast(cx: &mut gpui::TestAppContext, text: &str) {
        wait_until(cx, |cx| unisic_kit::feedback::toast_text(cx).as_deref() == Some(text));
    }

    #[gpui::test]
    fn the_program_runs_four_at_a_time_and_its_file_is_not_trashed_meanwhile(cx: &mut gpui::TestAppContext) {
        cx.scheduler().allow_parking();
        let dir = std::env::temp_dir().join(format!("unisic-page-capture-action-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("shot.png");
        std::fs::write(&file, "picture").unwrap();
        // A wrong guard would trash the file and tidy the History of this data folder.
        let _folder = crate::DATA_FOLDER.lock().unwrap_or_else(|e| e.into_inner());
        unsafe { std::env::set_var("UNISIC_DATA", &dir) };
        cx.update(|cx| {
            settings::init_with(cx, unisic_settings::Settings::open(dir.join("unisic.conf")));
            // Off: nothing runs.
            settings::set(cx, "externalActionCommand", "sleep 2");
            run(Some(&file), None, cx);
            assert!(!reads(&file, cx));
            settings::set(cx, "externalActionEnabled", true);
            for _ in 0..MAX_RUNNING {
                run(Some(&file), None, cx);
            }
            assert!(reads(&file, cx));
            run(Some(&file), None, cx);
            assert_eq!(
                unisic_kit::feedback::toast_text(cx).as_deref(),
                Some("External action failed: 4 of them are already running, so this one was skipped. Wait for those to finish.")
            );
            // Switched off since, but a program still reads it.
            settings::set(cx, "externalActionEnabled", false);
            settings::set(cx, "afterUploadTrashFile", true);
            crate::upload::trash_after_upload(&file, cx);
        });
        assert!(file.exists());
        wait_until(cx, |cx| !reads(&file, cx));
        assert_eq!(cx.update(|cx| unisic_kit::feedback::toast_text(cx)).as_deref(), Some("External action finished"));

        // An unsaved capture goes as a scratch PNG, gone once the program ends.
        cx.update(|cx| {
            settings::set(cx, "externalActionEnabled", true);
            settings::set(cx, "externalActionCommand", format!("cp $input {}", dir.join("got.png").display()));
            run(None, Some(Arc::new(Image::from_pixel(4, 3, unisic_capture::image::Rgba([1, 2, 3, 255])))), cx);
        });
        let (got, scratch) = (dir.join("got.png"), std::env::temp_dir().join(format!("unisic-action-{}.png", std::process::id())));
        wait_until(cx, |_| got.exists() && !scratch.exists());
        let got = unisic_capture::image::open(got).unwrap();
        assert_eq!((got.width(), got.height()), (4, 3));

        cx.update(|cx| {
            settings::set(cx, "externalActionCommand", "unisic-no-such-program");
            run(Some(&file), None, cx);
        });
        wait_for_toast(cx, "External action failed: the program \"unisic-no-such-program\" was not found. Check the spelling, or install it first.");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
