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

**Record your screen** as a video, a GIF or an animated WebP, with the computer's sound and your microphone. Then [trim it](docs/guide.md#trimming-a-recording) in the same app: cut out the boring parts, change the order and speed, crop the picture, and make the file smaller before you send it.

<img src="docs/screenshots/trim.webp" width="99%" alt="The trim window: a recording cut into three clips, one twice as fast and one at half speed, with its sound tracks and crop settings" />

**Save what just happened.** Turn on instant replay and Unisic keeps the last moments of your screen. Something great happened in a game? Press a key and it becomes a clip. You can also [mark good moments](docs/guide.md#marking-moments-in-a-game) while you play; in Counter-Strike 2, Dota 2, League of Legends, Rocket League and War Thunder, Unisic can mark them by itself (new, not tried in a real match yet).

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
| **Linux** | Download the AppImage, allow it to run (`chmod +x Unisic*.AppImage`) and open it. It needs a system from 2024 or newer, such as Ubuntu 24.04, Fedora 40, Arch or openSUSE Tumbleweed. Recording needs `ffmpeg` installed.<br>Releases after 0.9.0-beta1 also have a **Flatpak** and a **`.tar.gz`**. The Flatpak brings ffmpeg, text recognition and the rest with it: `flatpak install --user https://unisic.github.io/unisic/unisic-beta.flatpakref`, and `flatpak update` keeps it current (until the next beta this installs 0.8.11). [What it cannot do](docs/guide.md#the-flatpak). The archive holds the same as the AppImage: unpack it and run `AppRun`. |
| **macOS** (Apple silicon) | Unpack the zip and open Unisic. macOS blocks it the first time: go to **System Settings > Privacy & Security** and choose **Open Anyway**. Allow Screen Recording when asked, then start Unisic again. |

**Already using Unisic?** The beta takes the old version's place and keeps your settings and history. Finish any recording first: the Windows installer closes the old Unisic right away. [How the move works, and how to go back](docs/guide.md#moving-from-the-old-unisic).

**Coming from another app?** Unisic can take over your settings from ShareX, Flameshot, Spectacle, Medal and [a few others](docs/guide.md#moving-from-another-app).

## Shortcuts

| Action | Linux | Windows |
| --- | --- | --- |
| Select a part of the screen | `Super` `Shift` `2` | `Print Screen` or `Ctrl` `Print Screen` |
| Whole screen, all monitors | `Super` `Shift` `1` | `Ctrl` `Shift` `Print Screen` |
| Record a video | `Super` `Shift` `R` | `Shift` `Print Screen` |
| Save an instant replay | `Super` `Shift` `I` | `Win` `Shift` `I` |

On a Mac, press `⌘` instead of `Super` (the key with the Windows logo). You can change these in **Settings > Hotkeys**. The [guide](docs/guide.md#shortcuts) has the full list, and the shortcuts for [game controllers](docs/guide.md#controllers).

## What works, and what may not

| System | State of the beta |
| --- | --- |
| **Linux, KDE Plasma** | Works best, this is where it is made. |
| **Windows 11** | Most things work. Recording a microphone and printing on paper still need testing. |
| **Linux, X11** | Works in our tests, not yet tried much on real computers. |
| **Linux, niri** | Works in our tests, not yet tried on real computers. File dialogs [may need one more step](docs/guide.md#file-dialogs-on-niri). |
| **Linux, GNOME and other Wayland desktops** | Should work, but recording there has not been confirmed yet. |
| **macOS** | Early. Tested on one virtual Mac only. |

This is where you can help: try it and tell us what broke. There is a form on the [test builds page](https://unisic.deandark.me/gpui/en.html) (no account needed), or write on [Discord](https://discord.gg/U2Eyw6xQBz) or in [GitHub issues](https://github.com/unisic/unisic/issues). Say which system you use, what you did and what happened.

## Questions

**Is it really free?** Yes, and open source. You can support it [on GitHub Sponsors](https://github.com/sponsors/D3anDark), which takes no fee from personal accounts, or [with Stripe](https://buy.stripe.com/8x228revfeTdbEDcbx3cc00) if you have no GitHub account.

**What does it send over the internet?** Your screenshots and recordings stay on your computer until you upload them. By itself Unisic only checks for a new version, which you can turn off. The one exception, for game clips shown in Discord, and what is saved inside your files are described in [Privacy](docs/guide.md#privacy).

**Why a new version?** Speed and memory. Measured on one computer against the current stable app, Unisic starts in 0.2 s instead of 0.7 s, and waiting in the tray it takes about 27 MB of memory instead of 78 MB.

**Will the old one go away?** Yes, once the new one is fully ready. Until then you can still download it.

## For developers

Unisic is written in Rust on [GPUI](https://www.gpui.rs). How to build it, how the code is laid out, benchmarks and the exact list of known gaps are in [docs/development.md](docs/development.md).

## License and credits

[GPLv3](https://www.gnu.org/licenses/gpl-3.0.html). Made by [@DeBondor](https://github.com/DeBondor) and [@D3anDark](https://github.com/D3anDark), inspired by [ShareX](https://getsharex.com/) and [Spectacle](https://apps.kde.org/spectacle/). Stickers are [Twemoji](https://github.com/jdecked/twemoji) (CC BY 4.0), text recognition uses [PaddleOCR](https://github.com/PaddlePaddle/PaddleOCR) models (Apache 2.0). The logos next to the apps you can import from belong to their owners. The paintings in the pictures above are in the public domain.
