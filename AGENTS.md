# AGENTS.md

## Most important: identical on every platform

- **Every change works the same on Linux (KDE, GNOME, X11), Windows and macOS; this cannot be skipped and outranks every rule below.** Before writing, find each platform's path the change goes through (backend, `cfg` branch, the gpui fork's platform crate) and make it behave identically there, or say plainly which platform differs and why. Shared code (parsers, defaults, settings) is checked against every platform's input, e.g. a default chord must parse for each hotkey backend. The gpui fork is a git dependency: a fork change reaches a build only once it is pushed and its rev is bumped in `Cargo.toml`.
- Test each platform on its own, one after another, never all at once: Linux through `/gui-sandbox`, then the Mac over ssh, then Windows. Report per platform what ran and what did not.

## Other rules

- Before every push, update the docs to match what is being pushed, in the same push: `README.md` (for people who use the app: what it does, how to get it, what does not work yet; plain words, no crate names or dev variables; short, details go to the guide), `docs/guide.md` (for the same people: full shortcut list, games, controllers, moving from other apps, privacy) and `docs/development.md` (for developers: "Where it is better/worse", dev variables, dependencies such as the gpui fork). A visible change to a page shown in `docs/screenshots` needs a new picture, taken in `/gui-sandbox`.
- Push target: `git push git@github.com:unisic/unisic.git master:rust`, only when the user asks.
- Reuse before writing. Before adding a component, helper or style, look for one that already does it (`crates/unisic-kit` first: `kit.rs`, `settings.rs`, `theme.rs`, `chrome.rs`, `combo.rs`) and use it; extend it with a parameter instead of copying it. Something two places need goes into `unisic-kit` (or the shared crate both already depend on), not into each page. A capture thumbnail anywhere but the editor uses `kit::drag_out`; a click on a capture goes through `page_capture::open_capture`.
- Keep the code lean: delete what a change makes unused, no second implementation of the same thing, no new dependency for what a few lines or an installed crate do. Bound every cache, list and timer, and keep decoding and file work off the UI thread.
