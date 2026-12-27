<div align="center">

<img src="assets/unisic.svg" width="128" height="128" alt="Unisic logo" />

# Unisic

### Take a screenshot, mark it up, share it.<br />Or record your screen, or save the last 30 seconds of your game.

One free app for Linux, Windows and macOS. No account, no telemetry.

**[Get the beta](https://github.com/unisic/unisic/releases)** · **[What's new](https://unisic.app/changelog/)** · **[Website](https://unisic.app)** · **[Discord](https://discord.gg/U2Eyw6xQBz)**

<br />

<img src="docs/screenshots/region.webp" width="99%" alt="Selecting part of the screen, with an arrow and a frame drawn on it before the screenshot is taken" />

</div>

> [!IMPORTANT]
> **This is the beta of the new Unisic**, rewritten from scratch to be faster and lighter. It is a pre-release, not a finished version. We and about ten friends use it every day and fix what breaks. If you need something you can rely on today, get the [stable Unisic](https://github.com/unisic/unisic/releases/latest) for Linux and Windows.

## What you can do with it

**Take a screenshot** of the whole screen (all monitors in one picture), one window, a part you select, or a long page that has to be scrolled. You can draw on the selection before you even take the shot.

**Mark it up.** Add arrows, frames, text, numbered steps, highlights and stickers. Blur or pixelate what others should not see: Unisic can also find emails, card numbers and the like for you. Crop, resize, or cut out the background.

<img src="docs/screenshots/editor.webp" width="99%" alt="The editor: a hidden email address, a highlighted sentence, and an arrow pointing at a button" />

**Record your screen** as a video, a GIF or an animated WebP (usually much smaller than the GIF), with the computer's sound and your microphone. Afterwards, cut it into clips on a timeline: throw out the boring ones, put the rest in any order, and speed up or slow down each one. With **Fast lossless cut** on, the copy is ready almost at once and keeps the full quality; each clip then starts at the nearest earlier point where the video can be cut, and speeds, crops and colors need the slower save. Crop the picture and change the volume too, without another program. Need a smaller file to send? Pick a **Compression** level before saving; the image editor has one too.

<img src="docs/screenshots/trim.webp" width="99%" alt="The trim window: a recording cut into three clips, one twice as fast and one at half speed, with its sound tracks and crop settings" />

**Save what just happened.** Turn on instant replay and Unisic keeps the last moments of your screen. Something great happened in a game? Press a key and it becomes a clip. On the Clips page, point at a clip to copy, upload or delete it, or to play it in a small window that stays on top of the others (on GNOME with Wayland it is an ordinary window).

**Mark the good moments.** With **Keep the whole session** on, a key or a controller button marks the moment while you play. When you stop, Unisic cuts a clip around every mark, 15 seconds each way, and the marks stand on the timeline of the recording in the trim window. Give the key in **Settings > Hotkeys**; it has none to begin with.

Five games can set marks by themselves: turn on **Mark kills, deaths, goals and rounds by itself** in the clip settings and start the game again. **Cut clips around kills and goals too** makes the clips for you. The games report this on your own computer, nothing is sent anywhere. This is new and has not been tried in a real match yet.

| Game | What is marked | What it needs |
|---|---|---|
| Counter-Strike 2 | your kills and deaths, the end of each round | nothing more |
| Dota 2 | your kills and deaths | `-gamestateintegration` in its launch options in Steam |
| League of Legends | your kills and deaths | nothing more |
| Rocket League | goals of your team | the copy from Steam or Epic Games on Windows, from Steam on Linux |
| War Thunder | your kills and deaths | your name in the game, typed in the clip settings |

**Copy text out of a picture**, or read a QR code. It works on your own computer, nothing is sent anywhere.

**Share a link.** Upload to a ready-made host or to your own server, and the link is copied for you. Nothing is uploaded unless you ask for it.

**Find it later.** Every capture lands in the history, where you can search, star, edit or send it again.

<div align="center">
<img src="docs/screenshots/capture.webp" width="49%" alt="The Capture page" />
<img src="docs/screenshots/record.webp" width="49%" alt="The Record page" />
<img src="docs/screenshots/history.webp" width="75%" alt="The History page with a grid of captures" />
</div>

Unisic speaks English, Polish, Spanish, Italian, French, Russian, German and Simplified Chinese, and comes with several color themes.

## Try it

Download the newest version marked **Pre-release** from **[GitHub releases](https://github.com/unisic/unisic/releases)**. Builds with the very latest changes, made between releases, are on the [test builds page](https://unisic.deandark.me/gpui/en.html).

| System | What to do |
| --- | --- |
| **Windows 11** | Run the installer, or unpack the zip. Everything recording needs is included. The builds are not signed yet, so Windows may warn you: choose **More info**, then **Run anyway**. |
| **Linux** | Download the AppImage, allow it to run (`chmod +x Unisic*.AppImage`) and open it. It needs a system from 2024 or newer, such as Ubuntu 24.04, Fedora 40, Arch or openSUSE Tumbleweed. Recording needs `ffmpeg` installed. |
| **macOS** (Apple silicon) | Unpack the zip and open Unisic. macOS blocks it the first time: go to **System Settings > Privacy & Security** and choose **Open Anyway**. Allow Screen Recording when asked, then start Unisic again. |

Already using Unisic? With the beta channel chosen in its update settings, the old version moves to this one by itself. The beta takes its place: when it starts, it closes the old Unisic, takes over its shortcuts and starts with your computer instead of it. Your settings and history stay. If the old one is recording, uploading or keeping an instant replay, the beta leaves it alone and asks you to close it yourself. The Windows installer does not wait: it closes the old Unisic right away, so finish a recording first.

## Shortcuts

| Action | Linux | Windows |
| --- | --- | --- |
| Select a part of the screen | `Super` `Shift` `2` | `Print Screen` or `Ctrl` `Print Screen` |
| Whole screen, all monitors | `Super` `Shift` `1` | `Ctrl` `Shift` `Print Screen` |
| Active window | `Super` `Shift` `3` | `Alt` `Print Screen` |
| Record a video | `Super` `Shift` `R` | `Shift` `Print Screen` |
| Record a GIF | `Super` `Shift` `G` | `Win` `Shift` `G` |
| Save an instant replay | `Super` `Shift` `I` | `Win` `Shift` `I` |
| Copy text from the screen | `Super` `Shift` `T` | `Win` `Shift` `O` |
| Stop recording | `Ctrl` `Esc` | `Ctrl` `Alt` `Esc` |

`Super` is the key with the Windows logo; the app calls it `Meta`. On a Mac use the Linux shortcuts with `⌘` instead of `Super`. If one of them is already taken by macOS, pick another. You can change all of them except the last one in **Settings > Hotkeys**, also to the wheel click and side buttons of a mouse or, on Linux and Windows, to controller buttons.

Two shortcuts are on an Xbox or PlayStation controller from the start. On Windows `View` + `RB` (`Create` + `R1`) saves an instant replay and `View` + `LB` (`Create` + `L1`) turns instant replay on or off. On Linux it is the Xbox or PS button instead of `View`; on Windows that button opens the Game Bar. The app names the buttons as on an Xbox controller, with `Select` for `View` and `Create`.

Controllers work, but we have only tried an Xbox one on Linux and a PlayStation 5 one (DualSense) on Windows, and not every button. If yours does something odd, tell us.

Coming from another app? **Settings > General > Import from another app** takes over shortcuts, folders and options from Spectacle, Flameshot, ksnip, Satty, ShareX, Medal, CleanShot X and the screenshot tool of macOS, each on the systems it runs on, and your custom upload servers from ShareX. The first start offers the ones it finds and takes the settings of one of them. Clips you copy into Unisic's clip folder show up in History by themselves.

## What works, and what may not

| System | State of the beta |
| --- | --- |
| **Linux, KDE Plasma** | Works best, this is where it is made. |
| **Windows 11** | Most things work. Recording a microphone and printing on paper still need testing. |
| **Linux, X11** | Works in our tests, not yet tried much on real computers. |
| **Linux, niri** | Works in our tests with the Noctalia shell, not yet tried on real computers. If buttons that choose a file say the dialog could not be opened, see [File dialogs on niri](docs/development.md#where-it-is-worse). |
| **Linux, GNOME and other Wayland desktops** | Should work, but recording there has not been confirmed yet. |
| **macOS** | Early. Tested on one virtual Mac only. The sound of the preview in the trim window has not been heard on a Mac yet; the saved video has its sound. |

This is where you can help: try it and tell us what broke. There is a form on the [test builds page](https://unisic.deandark.me/gpui/en.html) (no account needed), or write on [Discord](https://discord.gg/U2Eyw6xQBz) or in [GitHub issues](https://github.com/unisic/unisic/issues). Say which system you use, what you did and what happened.

## Questions

**Is it really free?** Yes, and open source. You can support it on [Ko-fi](https://ko-fi.com/unisic).

**What does it send over the internet?** Your screenshots and recordings stay on your computer until you upload them. By itself Unisic only checks for a new version, which you can turn off. If you use game clips together with Discord, it also looks up the game's name online to show its cover and store page; that is off when "Show recording and clipping in Discord" is off in **Settings > General**.

**What do my pictures say about me?** Nothing. The only hidden text in a picture is "Searching for metadata? No chance thanks to unisic.app". Recordings carry it too, along with the names of their sound tracks (apps recorded on their own tracks are named there) and the moments marked in a game. You can turn the line off in **Settings > After capture > Advanced**.

**Why a new version?** Speed and memory. Measured on one computer against the current stable app, Unisic starts in 0.2 s instead of 0.7 s, and waiting in the tray it takes about 27 MB of memory instead of 78 MB.

**Will the old one go away?** Yes, once the new one is fully ready. Until then you can still download it. On a computer where you start the beta, the beta takes its place. To go back, delete the beta and start the old Unisic again; on Linux also delete `~/.local/share/applications/app.unisic.Unisic.desktop`, or it will be missing from the menu.

## For developers

Unisic is written in Rust on [GPUI](https://www.gpui.rs). How to build it, how the code is laid out, benchmarks and the exact list of known gaps are in [docs/development.md](docs/development.md).

## License and credits

[GPLv3](https://www.gnu.org/licenses/gpl-3.0.html). Made by [@DeBondor](https://github.com/DeBondor) and [@D3anDark](https://github.com/D3anDark), inspired by [ShareX](https://getsharex.com/) and [Spectacle](https://apps.kde.org/spectacle/). Stickers are [Twemoji](https://github.com/jdecked/twemoji) (CC BY 4.0), text recognition uses [PaddleOCR](https://github.com/PaddlePaddle/PaddleOCR) models (Apache 2.0). The logos next to the apps you can import from belong to their owners. The paintings in the pictures above are in the public domain.
