# Unisic - Release notes

Shown in-app when the version label is clicked (Settings > General > Current version),
and the text of the GitHub release (scripts/gen-changelog.sh). Names of the main changes
only, one a line; Fixed takes only bugs the last release had. The full text goes to
docs/changelog.md, which the website copies to unisic.app/changelog/.
The section whose `##` heading matches the running version is shown, a dev build shows the
first one. What no release has yet stands on top under `## Not in any release yet`; rename
that heading to the version when it is released. Within a section, the `### English` /
`### Polski` block for the toggled language is shown. Keep the newest version at the top.

## Not in any release yet

### English
**Improved**
- Instant replay in 1080p or 720p
- Windows and Linux: instant replay uses the graphics card on screens wider than 4096 pixels
- Built-in upload servers: only those that work without setup
- Linux: a Flatpak and a tar.gz archive beside the AppImage
- Linux: a Flatpak repository, so `flatpak update` updates Unisic

**Fixed**
- Shortcuts on keys that only other keyboard layouts have, such as ^ on a French one
- Instant replay with a graphics card that refuses its settings
- Instant replay that starts with the system: tried again when the computer was not ready yet
- The red dot of a running replay missing after a start with the system

### Polski
**Ulepszone**
- Powtórki w 1080p albo 720p
- Windows i Linux: powtórki korzystają z karty graficznej na ekranach szerszych niż 4096 pikseli
- Wbudowane serwery wysyłania: tylko te, które działają bez ustawiania
- Linux: Flatpak i archiwum tar.gz obok AppImage
- Linux: repozytorium Flatpaka, więc `flatpak update` aktualizuje Unisic

**Naprawione**
- Skróty na klawiszach, które mają tylko inne układy klawiatury, jak ^ na francuskiej
- Powtórki przy karcie graficznej, która odrzuca ich ustawienia
- Powtórki uruchamiane razem z systemem: kolejne próby, gdy komputer nie był jeszcze gotowy
- Brak czerwonej kropki działającej powtórki po starcie z systemem

## 0.9.0-beta1

### English
**New**
- Rounded corners for rectangular shapes in the editor (rectangles, spotlights, blur, pixelate, magnify, erase, bands, images) with Figma-style corner drag handles
- Auto-detect windows and inner window areas on hover in the region overlay (Windows, Linux KDE/X11/Hyprland, macOS)
- Automatic marks in Dota 2, Rocket League and War Thunder
- Clips in a small window on top (picture in picture)
- Compression in the editor and the trim window, or for every new file from Settings
- Smaller files from Settings: video from 5%, PNG with 256 colors
- Shift for a square area
- GIF recordings as animated WebP
- Copy or open a Funic file in Unisic from its page
- Connect to a Funic server from its panel
- Large files to Funic in parts

**Improved**
- Editor numeric controls replaced with scrubbable number fields (type, scroll, arrows, click-and-drag) and improved keyboard Tab navigation
- Buttons on recent captures: copy, upload, copy link, delete
- Test builds move on to a newer beta or stable release
- More names and values for screen readers

**Fixed**
- A chosen application recorded twice next to the system sound
- LT and RT of an Xbox controller in shortcuts on Linux
- Sound in the trim preview on macOS
- Auto-redact missed values named like DB_PASSWORD or SECRET_KEY
- Ctrl+C ignored by a screenshot from the terminal with --output
- Selection in History lost after Space
- Processor woken with nothing to draw
- Pinch zoom in the editor on Linux going too far
- Restored window drawn at its old size on Windows

### Polski
**Nowe**
- Zaokrąglanie rogów prostokątnych kształtów w edytorze (prostokąty, spotlighty, rozmycie, pikselizacja, lupa, gumka, paski, obrazy) z uchwytami w narożnikach
- Automatyczne wykrywanie okien i obszarów wewnątrz okien po najechaniu w nakładce zaznaczania (Windows, Linux KDE/X11/Hyprland, macOS)
- Automatyczne znaczniki w Dota 2, Rocket League i War Thunder
- Klipy w małym okienku na wierzchu (obraz w obrazie)
- Kompresja w edytorze i w oknie przycinania
- Mniejsze pliki z ustawień: wideo od 5%, PNG z 256 kolorami
- Shift zaznacza kwadrat
- Nagrania GIF jako animowany WebP
- Plik z Funica skopiujesz albo otworzysz w Unisic prosto z jego strony
- Połączenie z serwerem Funic z jego panelu
- Duże pliki do Funica w częściach

**Ulepszone**
- Pola liczbowe z przeciąganiem myszą, kółkiem i strzałkami zamiast suwaków w edytorze oraz poprawiona nawigacja klawiaturą (Tab)
- Przyciski na ostatnich zrzutach: kopiuj, wyślij, kopiuj link, usuń
- Wydania testowe przechodzą na nowszą betę albo wersję stabilną
- Więcej nazw i wartości dla czytników ekranu

**Naprawione**
- Wybrana aplikacja nagrywana podwójnie obok dźwięku systemu
- LT i RT pada Xbox w skrótach na Linuksie
- Dźwięk w podglądzie przycinania na macOS
- „Zamaż automatycznie" pomijało wartości o nazwach jak DB_PASSWORD czy SECRET_KEY
- Ctrl+C ignorowane przez zrzut z terminala z --output
- Zaznaczenie w Historii znikające po spacji
- Budzenie procesora, gdy nie ma nic do narysowania
- Zbyt szybkie przybliżanie gestem w edytorze na Linuksie
- Okno przywrócone w Windowsie w starym rozmiarze

## 0.9.0-beta

### English
**New**
- Unisic rewritten in Rust and GPUI
- macOS version, for testing
- Windows on a par with Linux
- See-through windows
- Theme maker and community themes
- Mode for weaker computers
- Cropping, rotating, coloring and fading clips
- Clip timeline with a speed for each clip
- Lossless cut of several clips at once
- Copying, uploading and deleting clips on the Clips page
- Moments marked during a recording, each with a clip around it
- Automatic marks in Counter-Strike 2 and League of Legends
- Recording status on Discord
- Shortcuts on a game controller
- Shortcuts on mouse buttons
- One-click shortcuts on niri
- Settings imported from Spectacle, Flameshot, ksnip, Satty, ShareX, Medal, CleanShot X and macOS Screenshot
- An opening on the first start
- Opacity of the line and the fill in the editor
- Recordings copied into your folders show up in History
- Window and program in file names
- Color and font of the text watermark
- Several captures selected in History with one drag
- Deleting a capture from the editor
- Color of the instant replay messages and dot
- New look of the instant replay messages, with two more styles

**Improved**
- Simpler settings
- New app icon, tray icon in seven colors
- Updates without a password
- Clips of several lengths
- One area across several screens
- The REC badge also on an area as big as the screen
- Drawing before the area is selected
- Ctrl moves an area while it is being drawn
- Selecting and bending marks in the editor
- AMD and Intel encoders for MP4
- Smoother WebM recordings on NVIDIA cards
- A separate sound for each event
- Smaller clips, saved sooner
- Less processor and memory use in the background

**Fixed**
- Recording on niri
- Recordings lost when the encoder stopped
- Sound lost while a game starts
- Clips a second short
- Editor closing without asking
- Files too large for an upload server
- Messages hidden behind a dialog
- Unisic's window in captures on Windows
- Screenshot permission given to other apps

### Polski
**Nowe**
- Unisic napisany od nowa w Rust i GPUI
- Wersja na macOS, do testów
- Windows na równi z Linuksem
- Przezroczyste okna
- Kreator motywów i motywy społeczności
- Tryb dla słabszych komputerów
- Kadrowanie, obracanie, kolory i płynne przejścia klipów
- Oś czasu z klipami, każdy z własną szybkością
- Cięcie bezstratne kilku klipów naraz
- Kopiowanie, wysyłanie i usuwanie klipów na stronie Klipy
- Znaczniki momentów w trakcie nagrania, każdy z własnym klipem
- Automatyczne znaczniki w Counter-Strike 2 i League of Legends
- Nagrywanie widoczne na Discordzie
- Skróty na kontrolerze do gier
- Skróty na przyciskach myszy
- Skróty jednym kliknięciem na niri
- Import ustawień ze Spectacle, Flameshota, ksnip, Satty, ShareX, Medala, CleanShot X i zrzutów macOS
- Otwarcie przy pierwszym uruchomieniu
- Krycie linii i wypełnienia w edytorze
- Nagrania wrzucone do folderów widoczne w historii
- Okno i program w nazwach plików
- Kolor i czcionka znaku wodnego z tekstem
- Zaznaczanie wielu przechwyceń w Historii jednym przeciągnięciem
- Usuwanie przechwycenia z edytora
- Kolor komunikatów i kropki powtórki błyskawicznej
- Nowy wygląd komunikatów powtórki błyskawicznej, z dwoma dodatkowymi stylami

**Ulepszone**
- Prostsze ustawienia
- Nowa ikona aplikacji, ikona w zasobniku w siedmiu kolorach
- Aktualizacje bez hasła
- Klipy o kilku długościach
- Jeden obszar przez kilka ekranów
- Znaczek REC także na obszarze wielkości ekranu
- Rysowanie przed zaznaczeniem obszaru
- Ctrl przesuwa obszar w trakcie zaznaczania
- Zaznaczanie i wyginanie elementów w edytorze
- Enkodery AMD i Intela dla MP4
- Płynniejsze nagrania WebM na kartach NVIDIA
- Osobny dźwięk dla każdego zdarzenia
- Mniejsze klipy i szybszy zapis
- Mniejsze zużycie procesora i pamięci w tle

**Naprawione**
- Nagrywanie na niri
- Nagrania tracone po awarii kodera
- Dźwięk gubiony przy starcie gry
- Klipy krótsze o sekundę
- Edytor zamykany bez pytania
- Pliki za duże dla serwera uploadu
- Komunikaty schowane za oknem dialogowym
- Okno Unisic na zrzutach w Windows
- Zgoda na zrzuty dawana innym aplikacjom
