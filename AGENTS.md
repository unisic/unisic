# AGENTS.md

- Before every push, update `README.md` to match what is being pushed (feature list, "Where it is better/worse", dev variables, dependencies such as the gpui fork). The README update goes in the same push.
- Push target: `git push git@github.com:unisic/unisic.git master:rust`, only when the user asks.
- Reuse before writing. Before adding a component, helper or style, look for one that already does it (`crates/unisic-kit` first: `kit.rs`, `settings.rs`, `theme.rs`, `chrome.rs`, `combo.rs`) and use it; extend it with a parameter instead of copying it. Something two places need goes into `unisic-kit` (or the shared crate both already depend on), not into each page. A capture thumbnail anywhere but the editor uses `kit::drag_out`; a click on a capture goes through `page_capture::open_capture`.
- Keep the code lean: delete what a change makes unused, no second implementation of the same thing, no new dependency for what a few lines or an installed crate do. Bound every cache, list and timer, and keep decoding and file work off the UI thread.
