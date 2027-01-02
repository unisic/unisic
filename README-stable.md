<!--
README.md for the first stable release. At the release, move this file over README.md and delete
this comment. Check first that these are true, the text already says so:
- Releases has the stable version, with the Windows, Linux and macOS files.
- unisic-stable.flatpakref installs it, not 0.8.11.
- COPR, the AUR, the openSUSE Build Service and the Microsoft Store have it.
- https://unisic.app/docs/installation describes this version, not the old one.
- docs/guide.md, "Moving from the old Unisic" and "The Flatpak", no longer speak of a beta.
-->

<div align="center">

<img src="assets/unisic.svg" width="128" height="128" alt="Unisic logo" />

# Unisic

### Take a screenshot, mark it up, share it.<br />Or record your screen, or save the last 30 seconds of your game.

One free app for Linux, Windows and macOS. No account, no telemetry.

**[Download](https://github.com/unisic/unisic/releases/latest)** · **[What's new](https://unisic.app/changelog/)** · **[Website](https://unisic.app)** · **[Discord](https://discord.gg/U2Eyw6xQBz)**

<br />

<img src="docs/screenshots/region.webp" width="99%" alt="Selecting part of the screen, with an arrow and a frame drawn on it before the screenshot is taken" />

</div>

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

## Get it

| System | What to do |
| --- | --- |
| **Windows 11** | Get it from the [Microsoft Store](https://apps.microsoft.com/detail/9P0CQJRCG99P), or download the installer or the zip from the [latest release](https://github.com/unisic/unisic/releases/latest). Everything recording needs is included. The downloaded files are not signed yet, so Windows may warn you: choose **More info**, then **Run anyway**. |
| **Linux** | Pick one of the ways below. |
| **macOS** (Apple silicon) | Download the `.dmg` from the [latest release](https://github.com/unisic/unisic/releases/latest), open it, drag Unisic to Applications and start it from there. macOS blocks it the first time: go to **System Settings > Privacy & Security** and choose **Open Anyway**. Allow Screen Recording when asked, then start Unisic again. |

**On Linux**, any of these works:

- **AppImage**, one file that updates itself. Download it from the [latest release](https://github.com/unisic/unisic/releases/latest), allow it to run (`chmod +x Unisic*.AppImage`) and open it. It needs a system from 2024 or newer and `ffmpeg` for recording. The `.tar.gz` holds the same files: unpack it and run `AppRun`.
- **Flatpak**, with everything included: `flatpak install --user https://unisic.github.io/unisic/unisic-stable.flatpakref`. There are a few things [it cannot do](docs/guide.md#the-flatpak), such as noticing games.
- **Fedora**: `sudo dnf copr enable deandark/Unisic && sudo dnf install unisic`
- **Arch**: `unisic` or `unisic-bin` from the AUR.
- **Debian, Ubuntu, openSUSE**: add our repository as described in the [installation guide](https://unisic.app/docs/installation).

**Already using an older Unisic?** The new one takes its place and keeps your settings and history. Finish any recording first: the Windows installer closes the old Unisic right away. [How the move works](docs/guide.md#moving-from-the-old-unisic).

**Coming from another app?** Unisic can take over your settings from ShareX, Flameshot, Spectacle, Medal and [a few others](docs/guide.md#moving-from-another-app).

## Shortcuts

| Action | Linux | Windows |
| --- | --- | --- |
| Select a part of the screen | `Super` `Shift` `2` | `Print Screen` or `Ctrl` `Print Screen` |
| Whole screen, all monitors | `Super` `Shift` `1` | `Ctrl` `Shift` `Print Screen` |
| Record a video | `Super` `Shift` `R` | `Shift` `Print Screen` |
| Save an instant replay | `Super` `Shift` `I` | `Win` `Shift` `I` |

On a Mac, press `⌘` instead of `Super` (the key with the Windows logo). You can change these in **Settings > Hotkeys**. The [guide](docs/guide.md#shortcuts) has the full list, and the shortcuts for [game controllers](docs/guide.md#controllers).

## Where it works

| System | How well it works |
| --- | --- |
| **Linux, KDE Plasma** | Works best, this is where it is made. |
| **Windows 11** | Most things work. Recording a microphone and printing on paper still need testing. |
| **Linux, X11** | Works in our tests, not yet tried much on real computers. |
| **Linux, niri** | Works in our tests, not yet tried on real computers. File dialogs [may need one more step](docs/guide.md#file-dialogs-on-niri). |
| **Linux, GNOME and other Wayland desktops** | Should work, but recording there has not been confirmed yet. |
| **macOS** | Early. Tested on one virtual Mac only. |

Something broke? Tell us on [Discord](https://discord.gg/U2Eyw6xQBz) or in [GitHub issues](https://github.com/unisic/unisic/issues): which system you use, what you did and what happened. To try the latest changes before they are released, get a [test build](https://unisic.deandark.me/gpui/en.html).

## Questions

**Is it really free?** Yes, and open source. You can support it [on GitHub Sponsors](https://github.com/sponsors/D3anDark), which takes no fee from personal accounts, or [with Stripe](https://buy.stripe.com/8x228revfeTdbEDcbx3cc00) if you have no GitHub account.

**What does it send over the internet?** Your screenshots and recordings stay on your computer until you upload them. By itself Unisic only checks for a new version, which you can turn off. The one exception, for game clips shown in Discord, and what is saved inside your files are described in [Privacy](docs/guide.md#privacy).

**What changed since 0.8?** Unisic was rewritten from scratch to be faster and lighter. Measured on one computer, it starts in 0.2 s instead of 0.7 s, and waiting in the tray it takes about 27 MB of memory instead of 78 MB.

## For developers

Unisic is written in Rust on [GPUI](https://www.gpui.rs). How to build it, how the code is laid out, benchmarks and the exact list of known gaps are in [docs/development.md](docs/development.md).

## Code signing policy

The Windows files are not signed yet. The roles below apply once they are.

- Committers and reviewers: [members of the unisic organization](https://github.com/orgs/unisic/people)
- Approvers: [owners](https://github.com/orgs/unisic/people?query=role%3Aowner)

GitHub Actions builds them from this repository ([release.yml](.github/workflows/release.yml)). What Unisic sends over the internet, and how to turn it off, is described in [Privacy](docs/guide.md#privacy).

## License and credits

[GPLv3](https://www.gnu.org/licenses/gpl-3.0.html). Made by [@DeBondor](https://github.com/DeBondor) and [@D3anDark](https://github.com/D3anDark), inspired by [ShareX](https://getsharex.com/) and [Spectacle](https://apps.kde.org/spectacle/). Stickers are [Twemoji](https://github.com/jdecked/twemoji) (CC BY 4.0), text recognition uses [PaddleOCR](https://github.com/PaddlePaddle/PaddleOCR) models (Apache 2.0). The logos next to the apps you can import from belong to their owners. The paintings in the pictures above are in the public domain.
