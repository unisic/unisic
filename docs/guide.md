# Unisic guide

The details that do not fit in the [README](../README.md). How to build Unisic and how it works
inside is in [development.md](development.md).

- [Moving from the old Unisic](#moving-from-the-old-unisic)
- [Moving from another app](#moving-from-another-app)
- [Shortcuts](#shortcuts)
- [Controllers](#controllers)
- [Trimming a recording](#trimming-a-recording)
- [Clips](#clips)
- [Marking moments in a game](#marking-moments-in-a-game)
- [Privacy](#privacy)
- [File dialogs on niri](#file-dialogs-on-niri)

## Moving from the old Unisic

With the beta channel chosen in its update settings, the old version moves to the beta by itself.
Your settings and history stay.

The beta takes the old version's place: when it starts, it closes the old Unisic, takes over its
shortcuts and starts with your computer instead of it. If the old one is recording, uploading or
keeping an instant replay, the beta leaves it alone and asks you to close it yourself. The Windows
installer does not wait: it closes the old Unisic right away, so finish a recording first.

**Going back.** Delete the beta and start the old Unisic again. On Linux also delete
`~/.local/share/applications/app.unisic.Unisic.desktop`, or the old one will be missing from the
menu.

## Moving from another app

**Settings > General > Import from another app** takes over shortcuts, folders and options from
Spectacle, Flameshot, ksnip, Satty, ShareX, Medal, CleanShot X and the screenshot tool of macOS, each
on the systems it runs on. From ShareX it also takes your custom upload servers. The first start
offers the apps it finds and takes the settings of one of them.

Clips you copy into Unisic's clip folder show up in History by themselves.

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

`Super` is the key with the Windows logo; the app calls it `Meta`. On a Mac use the Linux shortcuts
with `⌘` instead of `Super`. If one of them is already taken by macOS, pick another.

You can change all of them except the last one in **Settings > Hotkeys**, also to the wheel click and
side buttons of a mouse or, on Linux and Windows, to controller buttons.

## Controllers

Two shortcuts are on an Xbox or PlayStation controller from the start:

| Action | Linux | Windows |
| --- | --- | --- |
| Save an instant replay | Xbox or PS button + `RB` (`R1`) | `View` + `RB` (`Create` + `R1`) |
| Turn instant replay on or off | Xbox or PS button + `LB` (`L1`) | `View` + `LB` (`Create` + `L1`) |

Windows uses `View` because the Xbox button opens the Game Bar there. The app names the buttons as on
an Xbox controller, with `Select` for `View` and `Create`.

We have only tried an Xbox controller on Linux and a PlayStation 5 one (DualSense) on Windows, and not
every button. If yours does something odd, tell us.

## Trimming a recording

Cut the recording into clips on the timeline, delete the ones you do not want, put the rest in any
order, and speed up or slow down each one. You can also crop the picture and change the volume.

**Fast lossless cut** saves the copy almost at once and keeps the full quality. Each clip then starts
at the nearest earlier point where the video can be cut. Speeds, crops and colors need the slower
save.

**Compression** makes a smaller file to send. The image editor has it too. To shrink every new file
on its own, pick a level under **Automatic compression** in Settings: one for screenshots, one for
recordings, clips and GIFs.

GIF and animated WebP recordings can be trimmed as well. Transparent parts of a WebP are not kept.

The sound of the preview has not been heard on a Mac yet; the saved video has its sound.

## Recent captures

Capture, Record and Edit show your latest captures. Point at one to open it in a small window, copy it,
upload it or delete it. Once it is uploaded, the upload button copies its link instead; to upload it
again, use the History page. A starred capture cannot be deleted there.

## Trash

A deleted capture goes to the system trash. **Trash** on the History page shows the ones that are still
there, the last deleted first. Click one to open it. **Restore** puts it back in its folder and in
History, with its link and thumbnail; **Restore all** does it for everything shown. A file that now has
the same name in that folder is never replaced: that capture stays in the trash. Captures deleted before
this version come back too, but without their links. Nothing on this page deletes for good; empty the
trash in your system for that. macOS does not let apps list the trash, so there the button opens it in Finder.

## Clips

With instant replay on, Unisic keeps the last moments of your screen, and a key saves them as a clip.
If a game runs slower with it, set **Replay resolution** on the Clips page to 1080p or 720p: a smaller
picture is less work for the computer and takes less disk space. Changing it restarts the replay.
A screen wider than 4096 pixels is more than most graphics cards can compress, so on Windows and Linux the
replay makes it that wide by itself and the card does the work: 5120x1440 becomes 4096x1152.
On the Clips page, point at a clip to copy, upload or delete it, or to play it in a small window that
stays on top of the others. On GNOME with Wayland it is an ordinary window.

## Files on a Funic server

Funic is a server for your captures that you run yourself. Connect it on the Servers page and a **Funic** page
appears below History. It lists what is on the server, from this computer or any other: search and
sort, star, copy links, set tags, a collection or an expiry date, and delete. While the page is open, files
added, changed or deleted elsewhere show up on it by themselves. An older Funic cannot tell the page about
them, so there it shows them when you open it again. Next to the number of files stands how much space
is left, if the server tells it.

If your Funic account has its own domain (the Domains page in Funic), links copied here and links of new
uploads use it. Links already in History stay as they are.

Deleting moves a file to the server's trash and its link stops working at once. **Undo** brings it
back, and so does **Restore** in the trash until the server empties it. **Delete for good** and
**Empty trash** cannot be undone. In History, **Delete from Funic** in a capture's menu does the same for
that one upload and leaves the file on your computer alone. A capture restored later from the trash on
the Funic page works again under its old link, but History no longer shows that link.

The button with the sliders opens the settings of the server: after how many days files without a star
go to the trash and, if you are its admin, compression, the largest file, the space for all files and
what new accounts get. Everything else is in the browser. The button is there only with an up-to-date
Funic.

A file's page in the browser has two buttons for Unisic. **Copy to Unisic** downloads the file into your
captures folder and History, **Open in Unisic editor** also opens it: a picture in the editor, a
recording in the trim window. Unisic first shows the name of the file and the server and downloads
nothing until you press **Download**. This works for any Funic server, also one you are not connected
to. An AVIF picture is added, but the editor cannot open it.

You can also connect from Funic itself: **Connect Unisic** on its API page opens Unisic, which shows the
name of the server and asks before it sends anything there. Whoever runs a server sees what you upload to
it, so connect only to one that is yours, is under `unisic.app` or that you trust. A server connected this way is added at the
end of the list, and your uploads go where they went until you make it the default.

## Marking moments in a game

With **Keep the whole session** on, a key or a controller button marks the moment while you play. When
you stop, Unisic cuts a clip around every mark, 15 seconds each way, and the marks stand on the
timeline of the recording in the trim window. Give the key in **Settings > Hotkeys**; it has none to
begin with.

Five games can set marks by themselves. Turn on **Mark kills, deaths, goals and rounds by itself** in
the clip settings and start the game again. **Cut clips around kills and goals too** makes the clips
for you. The games report this on your own computer, nothing is sent anywhere. This is new and has not
been tried in a real match yet.

| Game | What is marked | What it needs |
| --- | --- | --- |
| Counter-Strike 2 | your kills and deaths, the end of each round | nothing more |
| Dota 2 | your kills and deaths | `-gamestateintegration` in its launch options in Steam |
| League of Legends | your kills and deaths | nothing more |
| Rocket League | goals of your team | the copy from Steam or Epic Games on Windows, from Steam on Linux |
| War Thunder | your kills and deaths | your name in the game, typed in the clip settings |

## Privacy

**On the internet.** Screenshots and recordings stay on your computer until you upload them. By itself
Unisic only checks for a new version, which you can turn off. If you use game clips together with
Discord, it also looks up the game's name online to show its cover and store page; that is off when
"Show recording and clipping in Discord" is off in **Settings > General**.

**Inside your files.** The only hidden text in a picture is "Searching for metadata? No chance thanks
to unisic.app". Recordings carry it too, along with the names of their sound tracks (apps recorded on
their own tracks are named there) and the moments marked in a game. You can turn the line off in
**Settings > After capture > Advanced**.

**Window area detection on Linux (AT-SPI2).** Auto-detecting inner controls via System mode on Linux
uses AT-SPI2 accessibility. Turning AT-SPI2 on system-wide (`toolkit-accessibility`) allows other
applications in the same desktop session to read UI text and may slightly increase memory/CPU usage
in browsers and Electron apps. If you prefer not to enable it, choose **Visual** or **Off** in
**Settings > Capture**.

## The Flatpak

Flatpak keeps Unisic apart from the rest of the system. So in the Flatpak:

- Unisic does not notice games: instant replay does not start with one, clips are not sorted by game and Discord does not show what you play. Starting the replay yourself, or together with the system, works.
- Files go to your Pictures and Videos folders. For another place, pick the folder in Unisic's settings.
- On KDE Plasma screenshots go through the system's permission, as on other desktops.
- Text recognition uses PaddleOCR only, which reads Chinese and languages written in the Latin alphabet. There is no Tesseract to choose, so Russian, Arabic and other scripts are not read.
- Unisic does not update itself. `flatpak update` or your software center does it, when you install from Unisic's own Flatpak repository:

```sh
flatpak install --user https://unisic.github.io/unisic/unisic-stable.flatpakref
```

That is the stable version. For betas as well, use `unisic-beta.flatpakref` in the same address. Until 0.9.0 is out, the stable one is 0.8.11, the last version before Unisic was rewritten, and the beta one is the same until the next beta.

A copy installed from a downloaded `.flatpak` file gets no updates. Remove it with `flatpak uninstall app.unisic.Unisic`, which keeps your settings and files, then install from the address above.

## File dialogs on niri

If buttons that choose a file say the dialog could not be opened, install Nautilus, or copy the
system's `niri-portals.conf` to `~/.config/xdg-desktop-portal/niri-portals.conf` and set this line in
it to use the GTK dialog instead:

```ini
org.freedesktop.impl.portal.FileChooser=gtk;
```
