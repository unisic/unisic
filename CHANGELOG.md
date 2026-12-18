# Unisic GPUI - Release notes

Per-version notes shown in-app when the version label is clicked (Settings > General >
Current version). The section whose `##` heading matches the running version is shown,
a dev build shows the first one; within it, the `### English` / `### Polski` block for
the toggled language. Keep the newest version at the top.

## 0.9.0-beta

### English
**New**
- **Unisic in Rust and GPUI**: the first version of the rewrite. What works already and what does not yet is listed in the [README](https://github.com/unisic/unisic/tree/rust#readme).
- **Window and program in file names**: `%window%` and `%process%` in the filename template put the title and the program of the window in front at the capture into the name, as `%process%_%date%` gives `firefox_2026-12-17` (#164).
- **Scrolling capture explains itself**: on GNOME with no X server, as in the Flatpak without `--socket=x11`, the tile says it needs XWayland instead of capturing black (#148).
- **Windows catches up with Linux**: the game controller saves clips there too (XInput), and sound cues, the tray's Capture monitor submenu, its messages, Highlight the cursor, Copy file, the silent microphone warning and theme files reloaded on save work there; the notifications switch is no longer grayed out, and ffmpeg ends with the app. A recorded window is its own picture there, so what covers it stays out; Listen to yourself, Remove background, Do not disturb while capturing (through Focus Assist) and game detection for Epic, GOG, Ubisoft Connect and cloud gaming work there too.
- **macOS, for testing**: screenshots, recording with the microphone, instant replay, global hotkeys, the Dock menu, autostart, notifications and sound cues on a Mac, untested so far. A Mac records no system sound by itself: pick a loopback device such as BlackHole as the microphone.

### Polski
**Nowe**
- **Unisic w Rust i GPUI**: pierwsza wersja przepisanej aplikacji. Co już działa, a co jeszcze nie, opisuje [README](https://github.com/unisic/unisic/tree/rust#readme).
- **Okno i program w nazwach plików**: `%window%` i `%process%` w szablonie nazwy wstawiają tytuł i program okna, które było na wierzchu w chwili zrzutu, np. `%process%_%date%` daje `firefox_2026-12-17` (#164).
- **Przewijany zrzut mówi, czego mu brakuje**: na GNOME bez serwera X, jak we Flatpaku bez `--socket=x11`, kafelek mówi, że potrzebuje XWayland, zamiast robić czarny zrzut (#148).
- **Windows dogania Linuksa**: kontroler do gier zapisuje tam klipy (XInput), a dźwięki, podmenu Zrzut monitora w zasobniku, jego komunikaty, Podświetlenie kursora, Kopiuj plik, ostrzeżenie o cichym mikrofonie i przeładowanie motywów po zapisie działają i tam; przełącznik powiadomień nie jest już wyszarzony, a ffmpeg kończy się razem z aplikacją. Nagrywane okno to jego własny obraz, więc to, co je zasłania, nie trafia do nagrania; Odsłuch własnego głosu, Usuń tło, Nie przeszkadzaj podczas przechwytywania (przez Wspomaganie koncentracji) i wykrywanie gier z Epic, GOG, Ubisoft Connect i grania w chmurze działają i tam.
- **macOS do testów**: zrzuty ekranu, nagrywanie z mikrofonem, natychmiastowa powtórka, globalne skróty, menu w Docku, autostart, powiadomienia i dźwięki na Macu, na razie nietestowane. Mac sam nie nagrywa dźwięku systemu: wybierz jako mikrofon urządzenie pętli zwrotnej, np. BlackHole.
