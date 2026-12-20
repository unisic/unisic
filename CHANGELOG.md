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
- **Windows on a par with Linux**: the game controller saves clips there (XInput), and sound cues, the tray's Capture monitor submenu, its messages, Highlight the cursor, Copy file, the silent microphone warning and theme files reloaded on save work there; the notifications switch is no longer grayed out, and ffmpeg ends with the app. A recorded window is its own picture there, so what covers it stays out; Listen to yourself, Remove background, Do not disturb while capturing (through Focus Assist) and game detection for Epic, GOG, Ubisoft Connect and cloud gaming work there too.
- **Glass windows**: Settings, Appearance, Glass windows puts the app's windows behind Frosted glass, Liquid Glass (a clear pane with a light rim; on macOS 26 and later the system's own) or Custom, with its opacity and blur. Cards and controls let the window through less so they stay readable. On COSMIC, Frosted glass follows COSMIC's own frosted setting. It needs a compositor that blurs: Windows, macOS, KWin, COSMIC, GNOME.
- **macOS, for testing**: screenshots, recording with the microphone, instant replay, global hotkeys, the Dock menu and the app icon in it, autostart, notifications and sound cues on a Mac, untested so far. A Mac records no system sound by itself: pick a loopback device such as BlackHole as the microphone.

**Improved**
- **One set of files with the original Unisic**: a release build keeps its settings in the same `unisic.conf` and its history, stats, themes, sounds, servers and logs in the same folders as the Qt app, so switching between the two keeps everything. A setting the other app does not know stays in the file.
- **Settings controls redrawn**: new switches, chips, segmented buttons, sliders and drop-down menus, with motion that follows the reduce-motion setting; the Editor tools are tiles with their icons.
- **Sharper scrolling capture preview**: the newest part is shown sharp instead of the whole capture in coarse blocks.
- **Full screen with F11** in the main window, listed in the shortcuts sheet (#154).
- **Windows installer**: a per-user installer with the app icon, and no console windows flashing from helper programs.
- **Lighter in the background**: a still picture in a recording is sent again only as a 250 ms keepalive, the application-audio list is polled only while the Recording pane is open, and the activity log and System check do nothing while the window is in the tray.
- **Drop-down lists** are as wide as their longest option instead of cut to the field.
- **Rename in the editor**: a click on the file's name in the editor's title edits it in place; Return renames the file and its History entry, Escape keeps the name. The extension stays, and a name another file already has is refused.

**Fixed**
- **Global hotkeys**: a slow portal is waited for, a dead one no longer holds the shortcut, and a set it refused is bound again at the next start.
- **Screenshots through the portal** give up after 30 seconds instead of waiting forever, and a timeout no longer opens the portal dialog.
- **History**: Shift+click extends the selection from the entry clicked, not a row that moved when a capture arrived; a fresh capture's thumbnail is no longer deleted when the list reloads.
- **Capture card**: the countdown holds for the whole upload, not only while its progress is known.
- **Recording on KWin**: the REC badge sits alone at the top center of a full-screen recording.
- **Linked files**: a settings, history, stats or servers file that is a link (a dotfiles checkout) stays a link after saving.
- **Running beside the original app**: saving settings waits for the original's lock instead of writing over its save; each app keeps its own logs and staged updates.
- **Damaged files**: one upload server or history entry that cannot be read is left out, the rest stays, and the file as it was is kept aside.
- **Old setups**: settings in the old `~/.config/Unisic` folder are taken in, and the welcome flow is not shown again to someone who used the app before.
- **Windows exe details**: `unisic-gpui.exe` carries its name, publisher and version, which Explorer shows and antivirus heuristics look for.
- **Clean Windows**: `unisic-gpui.exe` carries its own C runtime, so it starts on a Windows without the Visual C++ Redistributable instead of failing on a missing VCRUNTIME140.dll.
- **Settings lock on Windows**: the lock file next to `unisic.conf` goes away after a save instead of staying behind.
- **Tray icon names on Windows**: a custom tray icon is listed by its name, not its whole path.
- **External actions on Windows**: a command such as `magick $input $output` finds `magick.exe` on PATH, as the original does, instead of saying the program was not found.
- **OCR on a clean Windows**: the zip and installer carry the four Visual C++ runtime DLLs that `onnxruntime.dll` links, so text recognition works without the Visual C++ Redistributable installed. Before, the runtime failed to load (error 126) and OCR was unavailable.
- **Captures on Windows no longer show Unisic itself**: the main window used to fade out for longer than the wait before the shot, so screenshots and the frozen picture under a region selection held a see-through copy of it. It now goes down at once.
- **System check on Windows**: no longer reports a missing Tesseract language pack. Windows recognizes text with PaddleOCR from the bundle, so Tesseract was never needed there.
- **Recording with ffmpeg 9.1**: recordings, GIFs and the microphone test failed at once with ffmpeg 9.1 (as winget installs it on Windows), which no longer takes `-thread_queue_size` on an input. That option is now left out where ffmpeg does not know it.
- **Every capture thumbnail drags out as its file**: besides the card and History, the recent captures on every page, the search results and the floating preview (where it is an ordinary window) hand the file to a file manager, a chat or a browser. The card's thumbnail shows what a click opens. The picture now follows the pointer outside the window too, on Wayland, Windows and macOS (X11 keeps the file icon).
- **A click on a capture opens the editor**: on the card, the desktop notification, a History tile (or Return), a recent capture and a search result, a picture opens in the editor and a recording in the trim window. Settings, Clicking a capture opens, picks the system's app or the floating preview instead.
- **The card waits each time it is pointed at**: the countdown went on when the pointer came back to the card a second time. Its bar now runs along the card's bottom edge and around its corners, a little thicker, and slides down smoothly instead of a step every tick.
- **Save as GIF pastes a moving GIF**: the clipboard holds the GIF and its file, without the still picture beside them, as the original copies a recording.
- **Polish letters in the editor on Windows**: AltGr letters (ą, ę, ł and the rest) typed nothing in the Text tool, and AltGr+A selected all the text. Windows reports AltGr as Ctrl+Alt; a key that makes a character is now typed.

### Polski
**Nowe**
- **Unisic w Rust i GPUI**: pierwsza wersja przepisanej aplikacji. Co już działa, a co jeszcze nie, opisuje [README](https://github.com/unisic/unisic/tree/rust#readme).
- **Okno i program w nazwach plików**: `%window%` i `%process%` w szablonie nazwy wstawiają tytuł i program okna, które było na wierzchu w chwili zrzutu, np. `%process%_%date%` daje `firefox_2026-12-17` (#164).
- **Przewijany zrzut mówi, czego mu brakuje**: na GNOME bez serwera X, jak we Flatpaku bez `--socket=x11`, kafelek mówi, że potrzebuje XWayland, zamiast robić czarny zrzut (#148).
- **Windows na równi z Linuksem**: kontroler do gier zapisuje tam klipy (XInput), a dźwięki, podmenu Zrzut monitora w zasobniku, jego komunikaty, Podświetlenie kursora, Kopiuj plik, ostrzeżenie o cichym mikrofonie i przeładowanie motywów po zapisie działają i tam; przełącznik powiadomień nie jest już wyszarzony, a ffmpeg kończy się razem z aplikacją. Nagrywane okno to jego własny obraz, więc to, co je zasłania, nie trafia do nagrania; Odsłuch własnego głosu, Usuń tło, Nie przeszkadzaj podczas przechwytywania (przez Wspomaganie koncentracji) i wykrywanie gier z Epic, GOG, Ubisoft Connect i grania w chmurze działają i tam.
- **Szklane okna**: Ustawienia, Wygląd, Szklane okna stawia okna aplikacji za matowym szkłem, Liquid Glass (przejrzysta tafla z jasną krawędzią; na macOS 26 i nowszym systemowa) albo własnym, z wybraną przezroczystością i rozmyciem. Karty i kontrolki przepuszczają mniej, żeby dało się je czytać. Na COSMIC matowe szkło idzie za ustawieniem frosted samego COSMIC. Wymaga kompozytora, który rozmywa: Windows, macOS, KWin, COSMIC, GNOME.
- **macOS do testów**: zrzuty ekranu, nagrywanie z mikrofonem, natychmiastowa powtórka, globalne skróty, menu i ikona aplikacji w Docku, autostart, powiadomienia i dźwięki na Macu, na razie nietestowane. Mac sam nie nagrywa dźwięku systemu: wybierz jako mikrofon urządzenie pętli zwrotnej, np. BlackHole.

**Ulepszone**
- **Wspólne pliki z oryginalnym Unisic**: wersja wydana trzyma ustawienia w tym samym `unisic.conf`, a historię, statystyki, motywy, dźwięki, serwery i logi w tych samych folderach co aplikacja Qt, więc przełączanie się między nimi niczego nie gubi. Ustawienie, którego druga aplikacja nie zna, zostaje w pliku.
- **Nowe kontrolki w Ustawieniach**: przełączniki, chipy, przyciski segmentowe, suwaki i rozwijane menu z animacjami, które słuchają ustawienia ograniczenia ruchu; narzędzia Edytora to kafelki z ikonami.
- **Ostrzejszy podgląd przewijanego zrzutu**: najnowszy fragment jest ostry, zamiast całości w grubych blokach.
- **Pełny ekran pod F11** w oknie głównym, na liście skrótów (#154).
- **Instalator dla Windows**: instalator dla bieżącego użytkownika z ikoną aplikacji, bez migających okien konsoli od programów pomocniczych.
- **Lżej w tle**: nieruchomy obraz w nagraniu jest wysyłany ponownie tylko co 250 ms, lista dźwięku aplikacji jest odpytywana tylko przy otwartym panelu Nagrywanie, a dziennik aktywności i Test systemu nic nie robią, gdy okno jest w zasobniku.
- **Rozwijane listy** są szerokie jak najdłuższa opcja, zamiast przycięte do pola.
- **Zmiana nazwy w edytorze**: klik w nazwę pliku w tytule edytora pozwala ją edytować w miejscu; Enter zmienia nazwę pliku i jego wpisu w Historii, Escape zostawia starą. Rozszerzenie zostaje, a nazwa, którą ma już inny plik, jest odrzucana.

**Naprawione**
- **Globalne skróty**: na wolny portal aplikacja czeka, martwy nie blokuje skrótu, a zestaw, którego odmówił, jest wiązany ponownie przy następnym starcie.
- **Zrzuty przez portal** poddają się po 30 sekundach zamiast czekać bez końca, a przekroczony czas nie otwiera już okna portalu.
- **Historia**: Shift+klik rozszerza zaznaczenie od klikniętego wpisu, a nie od wiersza, który przesunął się po nowym zrzucie; miniatura świeżego zrzutu nie znika już przy przeładowaniu listy.
- **Karta zrzutu**: odliczanie czeka przez cały upload, nie tylko gdy znany jest jego postęp.
- **Nagrywanie na KWin**: znaczek REC stoi sam na środku u góry nagrania pełnego ekranu.
- **Pliki-dowiązania**: plik ustawień, historii, statystyk lub serwerów, który jest dowiązaniem (np. z dotfiles), zostaje dowiązaniem po zapisie.
- **Praca obok oryginalnej aplikacji**: zapis ustawień czeka na blokadę oryginału zamiast nadpisywać jej zapis; każda aplikacja ma własne logi i pobrane aktualizacje.
- **Uszkodzone pliki**: jeden nieczytelny serwer uploadu lub wpis historii jest pomijany, reszta zostaje, a plik w pierwotnej postaci jest odkładany na bok.
- **Stare instalacje**: ustawienia ze starego folderu `~/.config/Unisic` są przejmowane, a ekran powitalny nie pokazuje się ponownie komuś, kto już używał aplikacji.
- **Dane exe na Windows**: `unisic-gpui.exe` ma nazwę, wydawcę i wersję, które pokazuje Eksplorator i których szukają heurystyki antywirusów.
- **Czysty Windows**: `unisic-gpui.exe` ma wbudowane środowisko C, więc startuje na Windowsie bez Visual C++ Redistributable zamiast padać na braku VCRUNTIME140.dll.
- **Blokada ustawień na Windows**: plik blokady obok `unisic.conf` znika po zapisie, zamiast zostawać.
- **Nazwy ikon zasobnika na Windows**: własna ikona zasobnika jest na liście pod nazwą, nie całą ścieżką.
- **Akcje zewnętrzne na Windows**: polecenie takie jak `magick $input $output` znajduje `magick.exe` w PATH, jak w oryginale, zamiast pisać, że programu nie ma.
- **OCR na czystym Windows**: zip i instalator zawierają cztery biblioteki Visual C++, których potrzebuje `onnxruntime.dll`, więc rozpoznawanie tekstu działa bez zainstalowanego Visual C++ Redistributable. Wcześniej biblioteka się nie ładowała (błąd 126) i OCR był niedostępny.
- **Zrzuty na Windows nie pokazują już samego Unisic**: główne okno znikało dłużej niż trwało czekanie przed zrzutem, więc zrzuty i zamrożony obraz pod zaznaczaniem obszaru zawierały jego półprzezroczystą kopię. Teraz znika od razu.
- **Kontrola systemu na Windows**: nie zgłasza już braku pakietu językowego Tesseract. Windows rozpoznaje tekst przez PaddleOCR z paczki, więc Tesseract nigdy nie był tam potrzebny.
- **Nagrywanie z ffmpeg 9.1**: nagrania, GIF-y i test mikrofonu od razu kończyły się błędem z ffmpeg 9.1 (taki instaluje winget na Windows), który nie przyjmuje już `-thread_queue_size` przy wejściu. Ta opcja jest teraz pomijana tam, gdzie ffmpeg jej nie zna.
- **Każda miniatura przechwycenia daje się przeciągnąć jako plik**: poza kartą i Historią także ostatnie przechwycenia na każdej stronie, wyniki wyszukiwania i pływający podgląd (tam, gdzie jest zwykłym oknem) oddają plik do menedżera plików, czatu albo przeglądarki. Miniatura karty pokazuje, co otworzy klik. Obrazek idzie teraz za kursorem także poza oknem, na Waylandzie, Windowsie i macOS (X11 zostaje przy ikonie pliku).
- **Klik w przechwycenie otwiera edytor**: na karcie, w powiadomieniu systemu, w kafelku Historii (albo Enter), w ostatnich przechwyceniach i w wynikach wyszukiwania zdjęcie otwiera się w edytorze, a nagranie w oknie przycinania. Ustawienie Kliknięcie przechwycenia otwiera pozwala wybrać zamiast tego program systemu albo pływający podgląd.
- **Karta czeka za każdym najechaniem**: odliczanie leciało dalej, gdy kursor wrócił na kartę drugi raz. Jej pasek biegnie teraz wzdłuż dolnej krawędzi karty i wokół rogów, trochę grubszy, i opada płynnie zamiast skokami co takt.
- **Zapisz jako GIF wkleja ruchomy GIF**: schowek ma GIF i jego plik, bez nieruchomego obrazu obok, tak jak oryginał kopiuje nagranie.
- **Polskie znaki w edytorze na Windows**: litery z AltGr (ą, ę, ł i reszta) nic nie wpisywały w narzędziu Tekst, a AltGr+A zaznaczało cały tekst. Windows podaje AltGr jako Ctrl+Alt; klawisz, który daje znak, jest teraz wpisywany.
