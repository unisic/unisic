//! A game's picture for "Recently played", after unisic/src/record/GameArt.cpp and the
//! cover lookups of GameMatch.h. On disk: Heroic's and Lutris's art, the icon of a
//! desktop entry named like the game. From the network, kept in the game-art folder so
//! each game is asked for once (PRIVACY.md of the original lists both): SteamGridDB with
//! the user's own key, and Wikipedia's article picture when the user turned it on.

use std::{
    collections::HashSet,
    fs,
    path::{Path, PathBuf},
};
use unisic_capture::image::{self, ImageFormat};
use unisic_settings::icons::{self, data_dirs, read_up_to};

const GRID_API: &str = "https://www.steamgriddb.com/api/v2";
const WIKI_API: &str = "https://en.wikipedia.org/w/api.php";
// The card is wide (460x215), so wide grids first, then the hero banner.
const FILTERS: &str = "types=static&nsfw=false&humor=false&epilepsy=false";
const MAX_PICTURE: u64 = 8 << 20;
// Wikimedia asks every client to name itself and a way to reach it.
const USER_AGENT: &str = concat!("User-Agent: Unisic/", env!("CARGO_PKG_VERSION"), " (https://unisic.app; screenshot tool)");

/// One https GET: (url, headers, most bytes) to the HTTP status and the body.
pub type Get<'a> = dyn Fn(&str, &[&str], u64) -> Result<(u16, Vec<u8>), String> + 'a;

/// Where the game can be bought, for the button on the Discord presence: (label, URL).
/// Steam first, then GOG, then an Epic Games Store search: Epic has no lookup open to a
/// client that is not a browser. A Steam AppId asks nothing; otherwise a game is found by
/// its exact name, one request each to Steam and GOG. None for a game with no name.
pub fn store_link(get: &Get<'_>, name: &str, steam_app: u32) -> Option<(&'static str, String)> {
    if steam_app > 0 {
        return Some(("View on Steam", format!("https://store.steampowered.com/app/{steam_app}")));
    }
    let key = name_key(name);
    if key.is_empty() {
        return None;
    }
    let body = |url: String| match get(&url, &[USER_AGENT], 1 << 20) {
        Ok((200, body)) => json(&body),
        Ok((status, _)) => {
            eprintln!("unisic-gpui: store lookup for {name}: the server answered {status}");
            Default::default()
        }
        Err(e) => {
            eprintln!("unisic-gpui: store lookup for {name}: {e}");
            Default::default()
        }
    };
    let same = |v: &serde_json::Value, field: &str| v[field].as_str().is_some_and(|t| name_key(t) == key);
    let steam = body(format!("https://store.steampowered.com/api/storesearch/?term={}&l=english&cc=US", encode(name)));
    if let Some(id) = steam["items"].as_array().into_iter().flatten().find(|i| i["type"] == "app" && same(i, "name")).and_then(|i| i["id"].as_u64()) {
        return Some(("View on Steam", format!("https://store.steampowered.com/app/{id}")));
    }
    let gog = body(format!("https://catalog.gog.com/v1/catalog?query={}&limit=10", encode(name)));
    let on_gog = gog["products"].as_array().into_iter().flatten().filter(|p| p["productType"] != "dlc" && same(p, "title"));
    if let Some(url) = on_gog.filter_map(|p| p["storeLink"].as_str()).find(|u| u.starts_with("https://www.gog.com/")) {
        return Some(("View on GOG", url.to_string()));
    }
    Some(("Find on Epic Games Store", format!("https://store.epicgames.com/browse?q={}", encode(name))))
}

const DISCORD_GAMES: &str = "https://discord.com/api/v10/applications/detectable";
const MAX_GAME_LIST: u64 = 48 << 20;
/// The list grows by a few games a day; a week old it still knows anything well known.
const GAME_LIST_AGE: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 3600);
const GAME_INDEX: &str = "discord-games.tsv";

#[derive(serde::Deserialize)]
struct Detectable {
    id: String,
    name: String,
    #[serde(default)]
    aliases: Vec<String>,
    icon_hash: Option<String>,
}

/// Discord's list of detectable games as "<name key>\t<id>\t<icon hash>" lines, one for the
/// name and each alias of a game with an icon. 13 MB in, about 1.5 MB out.
fn game_index(list: &[u8]) -> Option<String> {
    let games: Vec<Detectable> = serde_json::from_slice(list).ok()?;
    let mut out = String::new();
    for game in &games {
        let Some(icon) = game.icon_hash.as_deref().filter(|h| h.chars().all(|c| c.is_ascii_alphanumeric()) && !h.is_empty()) else { continue };
        if !game.id.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        for name in std::iter::once(&game.name).chain(&game.aliases) {
            let key = name_key(name);
            if !key.is_empty() {
                out += &format!("{key}\t{}\t{icon}\n", game.id);
            }
        }
    }
    Some(out)
}

/// The icon Discord shows for `name` in `index`, as a URL.
fn icon_in(index: &str, name: &str) -> Option<String> {
    let key = name_key(name);
    let line = index.lines().find(|l| l.split('\t').next() == Some(key.as_str()))?;
    let mut fields = line.split('\t').skip(1);
    let (id, icon) = (fields.next()?, fields.next()?);
    Some(format!("https://cdn.discordapp.com/app-icons/{id}/{icon}.png?size=512"))
}

/// The game's icon as Discord itself shows it for a game it detects, for the presence's
/// large image. The list of detectable games is fetched at most once a week (13 MB, held
/// only while it is read) and kept in `dir` as a 1.5 MB index; a lookup reads the index.
/// None for a game the list lacks, or when neither the index nor the list can be had.
pub fn discord_icon(get: &Get<'_>, dir: &Path, name: &str) -> Option<String> {
    let path = dir.join(GAME_INDEX);
    let fresh = fs::metadata(&path).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|age| age < GAME_LIST_AGE));
    let index = match fresh.then(|| fs::read_to_string(&path).ok()).flatten() {
        Some(index) => index,
        None => {
            let fetched = get(DISCORD_GAMES, &[USER_AGENT], MAX_GAME_LIST).ok().filter(|(status, _)| *status == 200).and_then(|(_, body)| game_index(&body));
            match fetched {
                Some(index) => {
                    _ = fs::create_dir_all(dir);
                    _ = fs::write(&path, &index);
                    index
                }
                // An old index beats none while Discord cannot be reached.
                None => fs::read_to_string(&path).ok()?,
            }
        }
    };
    icon_in(&index, name)
}

/// A name reduced to what two spellings of it share: "Assassin's Creed® II" and
/// "AssassinsCreedII" give the same key.
pub fn name_key(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// The file a source keeps a game's picture in: suffix "" SteamGridDB, "-wiki"
/// Wikipedia, "-icon" the game's icon.
pub fn cached(dir: &Path, name: &str, suffix: &str) -> Option<PathBuf> {
    let key = name_key(name);
    if key.is_empty() {
        return None;
    }
    ["jpg", "png", "webp"].iter().map(|ext| dir.join(format!("{key}{suffix}.{ext}"))).find(|p| fs::metadata(p).is_ok_and(|m| m.len() > 0))
}

/// gameCoverRank: where a picture comes from, best first: SteamGridDB, the launchers'
/// own art on disk, Wikipedia, the game's icon; 5 is none.
pub fn cover_rank(cover: &str, dir: &Path) -> u8 {
    let path = Path::new(cover);
    if cover.is_empty() {
        return 5;
    }
    if !path.starts_with(dir) {
        return 1;
    }
    let base = path.file_stem().unwrap_or_default().to_string_lossy();
    if base.ends_with("-icon") {
        4
    } else if base.ends_with("-wiki") {
        3
    } else {
        0
    }
}

fn json(body: &[u8]) -> serde_json::Value {
    serde_json::from_slice(body).unwrap_or_default()
}

fn first_url(body: &[u8]) -> Option<String> {
    json(body)["data"][0]["url"].as_str().filter(|u| !u.is_empty()).map(str::to_string)
}

/// QUrl::toPercentEncoding: everything but the unreserved characters.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

/// The pageimages query both Wikipedia lookups share: the article's lead picture at card
/// size, whatever its license (game covers are non-free).
fn wiki_url(extra: &[(&str, &str)]) -> String {
    let base = [
        ("action", "query"),
        ("format", "json"),
        ("formatversion", "2"),
        ("prop", "pageimages|pageprops"),
        ("ppprop", "disambiguation"),
        ("piprop", "thumbnail"),
        ("pithumbsize", "920"),
        ("pilicense", "any"),
    ];
    let query: Vec<String> = base.iter().chain(extra).map(|(k, v)| format!("{k}={}", encode(v))).collect();
    format!("{WIKI_API}?{}", query.join("&"))
}

/// The first page's title and picture; nothing for a missing or ambiguous article
/// (pageprops is only asked for "disambiguation").
fn wiki_page(body: &[u8]) -> (String, String) {
    let v = json(body);
    let page = &v["query"]["pages"][0];
    if !page.is_object() || page.get("missing").is_some() || page.get("pageprops").is_some() {
        return Default::default();
    }
    let text = |v: &serde_json::Value| v.as_str().unwrap_or("").to_string();
    (text(&page["title"]), text(&page["thumbnail"]["source"]))
}

/// Asks SteamGridDB and Wikipedia. A game a service had no picture for is not asked for
/// again while this lives; a failed request (bad key, offline) is.
#[derive(Default)]
pub struct GameArt {
    // shortcut: "<source>:<key>" with no picture, one per game played this session.
    none: HashSet<String>,
}

impl GameArt {
    fn get(&self, get: &Get<'_>, url: &str, api_key: &str) -> Result<Vec<u8>, String> {
        let grid = url.starts_with(GRID_API);
        let auth = format!("Authorization: Bearer {}", api_key.trim());
        let mut headers = vec![USER_AGENT];
        // The key goes to the API only, never to a picture's host.
        if grid && !api_key.is_empty() {
            headers.push(&auth);
        }
        match get(url, &headers, MAX_PICTURE)? {
            (404, _) => Ok(Vec::new()),
            (401 | 403, _) if grid => Err(unisic_i18n::tr("SteamGridDB refused the API key").into()),
            (status @ 400.., _) => Err(format!("the server answered {status}")),
            (_, body) => Ok(body),
        }
    }

    fn nothing(&mut self, none_key: String) -> Result<Option<PathBuf>, String> {
        self.none.insert(none_key);
        Ok(None)
    }

    fn save(&mut self, get: &Get<'_>, url: &str, dir: &Path, stem: &str, none_key: String) -> Result<Option<PathBuf>, String> {
        if !url.starts_with("https://") {
            return self.nothing(none_key);
        }
        let bytes = self.get(get, url, "")?;
        let ext = match image::guess_format(&bytes) {
            Ok(ImageFormat::Png) => "png",
            Ok(ImageFormat::WebP) => "webp",
            Ok(_) => "jpg",
            Err(_) => return self.nothing(none_key),
        };
        let file = dir.join(format!("{stem}.{ext}"));
        let part = dir.join(format!("{stem}.{ext}.part"));
        fs::create_dir_all(dir).and_then(|()| fs::write(&part, &bytes)).and_then(|()| fs::rename(&part, &file)).map_err(|e| e.to_string())?;
        Ok(Some(file))
    }

    /// SteamGridDB: the game found by name, then its first wide grid, else its hero.
    pub fn fetch(&mut self, get: &Get<'_>, dir: &Path, api_key: &str, name: &str) -> Result<Option<PathBuf>, String> {
        let key = name_key(name);
        let none_key = format!("grid:{key}");
        if key.is_empty() || api_key.trim().is_empty() || self.none.contains(&none_key) {
            return Ok(None);
        }
        if let Some(hit) = cached(dir, name, "") {
            return Ok(Some(hit));
        }
        let body = self.get(get, &format!("{GRID_API}/search/autocomplete/{}", encode(name)), api_key)?;
        let found = json(&body);
        let Some(game) = found["data"].as_array().and_then(|games| games.first()) else {
            return self.nothing(none_key);
        };
        let id = game["id"].as_i64().unwrap_or(0);
        let grids = self.get(get, &format!("{GRID_API}/grids/game/{id}?dimensions=920x430,460x215&{FILTERS}"), api_key)?;
        if let Some(url) = first_url(&grids) {
            return self.save(get, &url, dir, &key, none_key);
        }
        let heroes = self.get(get, &format!("{GRID_API}/heroes/game/{id}?{FILTERS}"), api_key)?;
        match first_url(&heroes) {
            Some(url) => self.save(get, &url, dir, &key, none_key),
            None => self.nothing(none_key),
        }
    }

    /// The article named exactly like the game first ("Hades II"); a missing or ambiguous
    /// one ("Celeste", "Doom") then goes to a search for "<name> video game", whose top
    /// hit counts only when its title, less any "(...)", is the game's name: a near miss
    /// ("Hades" for "Hades II") would show a wrong picture.
    pub fn fetch_wikipedia(&mut self, get: &Get<'_>, dir: &Path, name: &str) -> Result<Option<PathBuf>, String> {
        let key = name_key(name);
        let none_key = format!("wiki:{key}");
        if key.is_empty() || self.none.contains(&none_key) {
            return Ok(None);
        }
        if let Some(hit) = cached(dir, name, "-wiki") {
            return Ok(Some(hit));
        }
        let stem = format!("{key}-wiki");
        let (_, picture) = wiki_page(&self.get(get, &wiki_url(&[("titles", name), ("redirects", "1")]), "")?);
        if !picture.is_empty() {
            return self.save(get, &picture, dir, &stem, none_key);
        }
        let search = format!("{name} video game");
        let (title, picture) = wiki_page(&self.get(get, &wiki_url(&[("generator", "search"), ("gsrsearch", &search), ("gsrlimit", "1"), ("gsrnamespace", "0")]), "")?);
        let title = match title.find('(') {
            Some(at) if title.ends_with(')') => title[..at].trim_end(),
            _ => &title,
        };
        if picture.is_empty() || name_key(title) != key {
            return self.nothing(none_key);
        }
        self.save(get, &picture, dir, &stem, none_key)
    }
}

/// The art URLs Heroic lists for a game (Epic, GOG, Amazon) in one of its
/// store_cache/*_library.json files, wide pictures first; the game is matched by title,
/// store id, folder or executable name.
pub fn heroic_art_urls(library: &[u8], name: &str) -> Vec<String> {
    // A store launcher's exe name as stored before 0.8.10 matches too.
    let (want, want_game) = (name_key(name), name_key(&crate::game::game_name(name)));
    let root = json(library);
    let games = if root.get("library").is_some() { &root["library"] } else { &root["games"] };
    let text = |v: &serde_json::Value| v.as_str().unwrap_or("").to_string();
    for game in games.as_array().into_iter().flatten() {
        let exe = text(&game["install"]["executable"]);
        let names = [text(&game["title"]), text(&game["app_name"]), text(&game["folder_name"]), if exe.is_empty() { String::new() } else { crate::game::game_name(&exe) }];
        if want.is_empty() || !names.iter().any(|n| name_key(n) == want || name_key(n) == want_game) {
            continue;
        }
        return ["art_cover", "art_background", "art_square"]
            .iter()
            .map(|k| text(&game[*k]))
            .filter(|url| !url.is_empty())
            // Heroic's grid size for Epic art.
            .flat_map(|url| [url.clone(), format!("{url}?h=400&resize=1&w=300")])
            .collect();
    }
    Vec::new()
}

/// The Lutris slug of a game, from one of its games/<slug>-<id>.yml configs: matched by
/// the slug itself or by the executable the config runs.
pub fn lutris_slug(config_file: &str, yml: &str, name: &str) -> String {
    let want = name_key(name);
    let base = config_file.rsplit_once('.').map_or(config_file, |(b, _)| b);
    let slug = match base.rsplit_once('-') {
        Some((head, id)) if !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit()) => head,
        _ => base,
    };
    if want.is_empty() || slug.is_empty() {
        return String::new();
    }
    if name_key(slug) == want {
        return slug.to_string();
    }
    let exe = yml.lines().find_map(|line| {
        let rest = line.trim_start().strip_prefix("exe:")?.trim_start();
        let rest = rest.strip_prefix(['\'', '"']).unwrap_or(rest);
        let value: String = rest.chars().take_while(|c| !matches!(c, '\'' | '"')).collect();
        (!value.is_empty()).then_some(value)
    });
    match exe {
        Some(exe) if name_key(&crate::game::game_name(exe.trim())) == want => slug.to_string(),
        _ => String::new(),
    }
}

/// The files of `dir` with this extension, by name as QDir lists them.
fn files_with(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file() && p.extension().is_some_and(|e| e == ext)).collect();
    files.sort();
    files
}

/// A picture of any game from what its launcher keeps on disk, "" when none has one:
/// Heroic's image cache (files named by the SHA-256 of the art URL) and Lutris's cover
/// art. Steam's own art is game::steam_cover. Reads a few MB of Heroic's library lists,
/// so it runs off the UI thread.
pub fn launcher_cover(name: &str) -> String {
    let Some(home) = dirs::home_dir() else { return String::new() };
    #[cfg(target_os = "linux")]
    {
        use sha2::Digest;
        let heroic = [home.join(".config/heroic"), home.join(".var/app/com.heroicgameslauncher.hgl/config/heroic")];
        for root in heroic.iter().filter(|r| r.join("images-cache").exists()) {
            for store in ["legendary_library.json", "gog_library.json", "nile_library.json"] {
                let library = read_up_to(&root.join("store_cache").join(store), 32 << 20);
                for url in heroic_art_urls(&library, name) {
                    let hash: String = sha2::Sha256::digest(url.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
                    let file = root.join("images-cache").join(hash);
                    if fs::metadata(&file).is_ok_and(|m| m.len() > 0) {
                        return file.to_string_lossy().into_owned();
                    }
                }
            }
        }
    }
    let flatpak = home.join(".var/app/net.lutris.Lutris");
    for (config, data) in [(home.join(".config/lutris"), home.join(".local/share/lutris")), (flatpak.join("config/lutris"), flatpak.join("data/lutris"))] {
        for dir in [config.join("games"), data.join("games")] {
            for yml in files_with(&dir, "yml") {
                let file_name = yml.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let slug = lutris_slug(&file_name, &String::from_utf8_lossy(&read_up_to(&yml, 64 * 1024)), name);
                if slug.is_empty() {
                    continue;
                }
                for art in [data.join("coverart"), data.join("banners"), home.join(".cache/lutris/coverart"), home.join(".cache/lutris/banners")] {
                    for ext in ["jpg", "png"] {
                        let file = art.join(format!("{slug}.{ext}"));
                        if file.exists() {
                            return file.to_string_lossy().into_owned();
                        }
                    }
                }
            }
        }
    }
    String::new()
}

/// QStandardPaths::ApplicationsLocation and Flatpak's exports.
pub fn app_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = data_dirs().into_iter().map(|d| d.join("applications")).collect();
    if let Some(home) = dirs::home_dir() {
        dirs.push(home.join(".local/share/flatpak/exports/share/applications"));
    }
    dirs.push("/var/lib/flatpak/exports/share/applications".into());
    dirs
}

/// The icon a desktop entry named like the game shows (Steam writes one per game,
/// "Icon=steam_icon_<appid>"), as the entry has it: a theme name or a file path; ""
/// when no entry matches.
pub fn desktop_icon(name: &str, app_dirs: &[PathBuf]) -> String {
    let (want, want_game) = (name_key(name), name_key(&crate::game::game_name(name)));
    if want.is_empty() {
        return String::new();
    }
    for entry in app_dirs.iter().flat_map(|d| files_with(d, "desktop")) {
        let text = String::from_utf8_lossy(&read_up_to(&entry, 16 * 1024)).into_owned();
        let line = |key: &str| text.lines().find_map(|l| l.strip_prefix(key)).unwrap_or("").to_string();
        let key = name_key(&line("Name="));
        if key.is_empty() || (key != want && key != want_game) {
            continue;
        }
        let icon = line("Icon=").trim().to_string();
        if !icon.is_empty() {
            return icon;
        }
    }
    String::new()
}

/// The icon as a PNG of at most 256 px (QIcon::fromTheme(icon).pixmap(256)): a file, or
/// a name in the desktop's icon theme, the themes it inherits, hicolor, then pixmaps.
pub fn icon_png(icon: &str) -> Option<Vec<u8>> {
    let file = if Path::new(icon).is_absolute() {
        PathBuf::from(icon)
    } else {
        let pixmaps = ["png", "svg"].map(|ext| PathBuf::from(format!("/usr/share/pixmaps/{icon}.{ext}")));
        icons::find(icon, 256).or_else(|| pixmaps.into_iter().find(|p| p.is_file()))?
    };
    let bytes = fs::read(&file).ok()?;
    if file.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) {
        return svg_png(&bytes, 256);
    }
    if image::guess_format(&bytes).ok()? == ImageFormat::Png {
        return Some(bytes);
    }
    let mut png = Vec::new();
    image::load_from_memory(&bytes).ok()?.write_to(&mut std::io::Cursor::new(&mut png), ImageFormat::Png).ok()?;
    Some(png)
}

/// A line glyph's PNG flattened to `rgb`, as UIcon tints a theme icon that survives it;
/// None for a filled icon, which keeps its colours.
pub fn tinted_png(png: &[u8], rgb: u32) -> Option<Vec<u8>> {
    let mut image = image::load_from_memory(png).ok()?.into_rgba8();
    if !icons::tintable(&image) {
        return None;
    }
    icons::tint(&mut image, rgb);
    let mut out = Vec::new();
    image.write_to(&mut std::io::Cursor::new(&mut out), ImageFormat::Png).ok()?;
    Some(out)
}

fn svg_png(svg: &[u8], side: u32) -> Option<Vec<u8>> {
    use resvg::{tiny_skia, usvg};
    let tree = usvg::Tree::from_data(svg, &usvg::Options::default()).ok()?;
    let size = tree.size();
    let scale = side as f32 / size.width().max(size.height());
    let (w, h) = (((size.width() * scale).round() as u32).max(1), ((size.height() * scale).round() as u32).max(1));
    let mut pixmap = tiny_skia::Pixmap::new(w, h)?;
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    let rgba: Vec<u8> = pixmap.pixels().iter().flat_map(|p| {
        let c = p.demultiply();
        [c.red(), c.green(), c.blue(), c.alpha()]
    }).collect();
    let mut png = Vec::new();
    image::RgbaImage::from_raw(w, h, rgba)?.write_to(&mut std::io::Cursor::new(&mut png), ImageFormat::Png).ok()?;
    Some(png)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n rest";

    #[test]
    fn the_presence_icon_is_discords_own_and_the_list_is_asked_for_once() {
        let dir = scratch("discord");
        let list = br#"[{"id":"363428060604792832","name":"ASTRONEER","aliases":["Astroneer Early Access"],"icon_hash":"442d23f8e118239a3968fb67836a58a1","executables":[]},
            {"id":"1","name":"No Icon","icon_hash":null},{"id":"2","name":"Odd","icon_hash":"../x"}]"#;
        let asked = RefCell::new(0);
        let get = |url: &str, _: &[&str], _| {
            assert_eq!(url, DISCORD_GAMES);
            *asked.borrow_mut() += 1;
            Ok((200, list.to_vec()))
        };
        let icon = "https://cdn.discordapp.com/app-icons/363428060604792832/442d23f8e118239a3968fb67836a58a1.png?size=512";
        assert_eq!(discord_icon(&get, &dir, "Astroneer").as_deref(), Some(icon));
        assert_eq!(discord_icon(&get, &dir, "ASTRONEER Early Access").as_deref(), Some(icon), "an alias");
        assert_eq!(discord_icon(&get, &dir, "No Icon"), None);
        assert_eq!(discord_icon(&get, &dir, "Odd"), None, "a hash that is no hash never reaches a URL");
        assert_eq!(*asked.borrow(), 1, "the index on disk answers the rest");
        let offline = |_: &str, _: &[&str], _| Err::<(u16, Vec<u8>), String>("offline".into());
        assert_eq!(discord_icon(&offline, &scratch("discord-none"), "Astroneer"), None);
    }

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("unisic-art-{}-{tag}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Answers from `pages` by URL prefix, 404 for the rest, and logs what was asked.
    struct Net {
        pages: Vec<(&'static str, u16, Vec<u8>)>,
        asked: RefCell<Vec<(String, Vec<String>)>>,
    }

    impl Net {
        fn new(pages: Vec<(&'static str, u16, Vec<u8>)>) -> Self {
            Self { pages, asked: RefCell::default() }
        }

        fn get(&self, url: &str, headers: &[&str], limit: u64) -> Result<(u16, Vec<u8>), String> {
            assert_eq!(limit, 8 << 20);
            self.asked.borrow_mut().push((url.to_string(), headers.iter().map(|h| h.to_string()).collect()));
            Ok(self.pages.iter().find(|(p, ..)| url.starts_with(p)).map_or((404, Vec::new()), |(_, s, b)| (*s, b.clone())))
        }
    }

    #[test]
    fn a_store_is_steam_then_gog_then_an_epic_search() {
        let steam = br#"{"items":[{"type":"app","name":"Celeste Soundtrack","id":2},{"type":"app","name":"Celeste","id":504230}]}"#;
        let gog = br#"{"products":[{"title":"Stardew Valley Soundtrack","productType":"dlc","storeLink":"https://www.gog.com/en/game/sv_ost"},{"title":"Stardew Valley","productType":"game","storeLink":"https://www.gog.com/en/game/stardew_valley"}]}"#;
        let net = Net::new(vec![
            ("https://store.steampowered.com/api/storesearch/?term=Celeste&", 200, steam.to_vec()),
            ("https://catalog.gog.com/v1/catalog?query=Stardew%20Valley&", 200, gog.to_vec()),
        ]);
        let get = |url: &str, headers: &[&str], _| net.get(url, headers, 8 << 20);
        assert_eq!(store_link(&get, "anything", 7), Some(("View on Steam", "https://store.steampowered.com/app/7".into())));
        assert!(net.asked.borrow().is_empty());
        assert_eq!(store_link(&get, "Celeste", 0), Some(("View on Steam", "https://store.steampowered.com/app/504230".into())));
        assert_eq!(store_link(&get, "Stardew Valley", 0), Some(("View on GOG", "https://www.gog.com/en/game/stardew_valley".into())));
        assert_eq!(store_link(&get, "Hades II", 0), Some(("Find on Epic Games Store", "https://store.epicgames.com/browse?q=Hades%20II".into())));
        assert_eq!(store_link(&get, "®", 0), None);
    }

    #[test]
    fn names_and_ranks() {
        assert_eq!(name_key("Assassin's Creed® II"), name_key("AssassinsCreedII"));
        let dir = Path::new("/d/game-art");
        assert_eq!(cover_rank("", dir), 5);
        assert_eq!(cover_rank("/steam/header.jpg", dir), 1);
        assert_eq!(cover_rank("/d/game-art/hades-icon.png", dir), 4);
        assert_eq!(cover_rank("/d/game-art/hades-wiki.jpg", dir), 3);
        assert_eq!(cover_rank("/d/game-art/hades.jpg", dir), 0);
        assert_eq!(encode("Hades II/ü"), "Hades%20II%2F%C3%BC");
    }

    #[test]
    fn steamgriddb_asks_with_the_key_once_per_game() {
        let dir = scratch("grid");
        let net = Net::new(vec![
            ("https://www.steamgriddb.com/api/v2/search/autocomplete/Hades%20II", 200, br#"{"data":[{"id":42}]}"#.to_vec()),
            ("https://www.steamgriddb.com/api/v2/grids/game/42?dimensions=920x430,460x215&types=static", 200, br#"{"data":[]}"#.to_vec()),
            ("https://www.steamgriddb.com/api/v2/heroes/game/42?types=static", 200, br#"{"data":[{"url":"https://cdn2.steamgriddb.com/h.png"}]}"#.to_vec()),
            ("https://cdn2.steamgriddb.com/h.png", 200, PNG.to_vec()),
            ("https://www.steamgriddb.com/api/v2/search/autocomplete/Nothing", 200, br#"{"data":[]}"#.to_vec()),
        ]);
        let get = |u: &str, h: &[&str], l| net.get(u, h, l);
        let mut art = GameArt::default();
        assert_eq!(art.fetch(&get, &dir, " ", "Hades II").unwrap(), None);
        assert!(net.asked.borrow().is_empty(), "no key, no request");
        let saved = art.fetch(&get, &dir, "k ", "Hades II").unwrap().unwrap();
        assert_eq!(saved, dir.join("hadesii.png"));
        assert_eq!(fs::read(&saved).unwrap(), PNG);
        let asked = net.asked.borrow().clone();
        assert_eq!(asked.len(), 4);
        assert!(asked[..3].iter().all(|(_, h)| h.contains(&"Authorization: Bearer k".to_string())));
        assert!(!asked[3].1.iter().any(|h| h.starts_with("Authorization")), "the key never goes to the picture's host");
        // Kept on disk: asked for once.
        assert_eq!(art.fetch(&get, &dir, "k", "Hades II").unwrap(), Some(saved));
        assert_eq!(art.fetch(&get, &dir, "k", "Nothing").unwrap(), None);
        assert_eq!(art.fetch(&get, &dir, "k", "Nothing").unwrap(), None);
        assert_eq!(net.asked.borrow().len(), 5);
        let refused = Net::new(vec![("https://www.steamgriddb.com", 401, Vec::new())]);
        let get = |u: &str, h: &[&str], l| refused.get(u, h, l);
        assert_eq!(GameArt::default().fetch(&get, &dir, "bad", "Celeste").unwrap_err(), "SteamGridDB refused the API key");
    }

    #[test]
    fn wikipedia_takes_the_article_or_a_search_hit_of_the_same_name() {
        let dir = scratch("wiki");
        let page = |title: &str, extra: &str| format!(r#"{{"query":{{"pages":[{{"title":"{title}"{extra}}}]}}}}"#).into_bytes();
        let pic = r#","thumbnail":{"source":"https://upload.wikimedia.org/c.jpg"}"#;
        let net = Net::new(vec![
            ("https://en.wikipedia.org/w/api.php?action=query&format=json&formatversion=2&prop=pageimages%7Cpageprops&ppprop=disambiguation&piprop=thumbnail&pithumbsize=920&pilicense=any&titles=Celeste&redirects=1", 200, page("Celeste", r#","pageprops":{"disambiguation":""}"#)),
            ("https://en.wikipedia.org/w/api.php?action=query&format=json&formatversion=2&prop=pageimages%7Cpageprops&ppprop=disambiguation&piprop=thumbnail&pithumbsize=920&pilicense=any&generator=search&gsrsearch=Celeste%20video%20game", 200, page("Celeste (video game)", pic)),
            ("https://en.wikipedia.org/w/api.php?action=query&format=json&formatversion=2&prop=pageimages%7Cpageprops&ppprop=disambiguation&piprop=thumbnail&pithumbsize=920&pilicense=any&titles=Hades%20II", 200, page("Hades II", r#","missing":true"#)),
            ("https://en.wikipedia.org/w/api.php?action=query&format=json&formatversion=2&prop=pageimages%7Cpageprops&ppprop=disambiguation&piprop=thumbnail&pithumbsize=920&pilicense=any&generator=search&gsrsearch=Hades%20II", 200, page("Hades (video game)", pic)),
            ("https://upload.wikimedia.org/c.jpg", 200, b"\xFF\xD8\xFF\xE0 jpeg".to_vec()),
        ]);
        let get = |u: &str, h: &[&str], l| net.get(u, h, l);
        let mut art = GameArt::default();
        assert_eq!(art.fetch_wikipedia(&get, &dir, "Celeste").unwrap(), Some(dir.join("celeste-wiki.jpg")));
        assert!(net.asked.borrow().iter().all(|(_, h)| h.len() == 1 && h[0].starts_with("User-Agent: Unisic/")));
        // "Hades" is not "Hades II": no picture, and not asked again.
        assert_eq!(art.fetch_wikipedia(&get, &dir, "Hades II").unwrap(), None);
        let asked = net.asked.borrow().len();
        assert_eq!(art.fetch_wikipedia(&get, &dir, "Hades II").unwrap(), None);
        assert_eq!(net.asked.borrow().len(), asked);
    }

    #[test]
    fn launchers_and_desktop_entries_name_the_game() {
        let library = br#"{"library":[{"title":"Other"},{"title":"Hades","app_name":"Min","art_cover":"https://a/c","art_square":"https://a/s"}]}"#;
        assert_eq!(heroic_art_urls(library, "Hades"), ["https://a/c", "https://a/c?h=400&resize=1&w=300", "https://a/s", "https://a/s?h=400&resize=1&w=300"]);
        assert_eq!(heroic_art_urls(br#"{"games":[{"install":{"executable":"bin/HadesLauncher.exe"},"art_cover":"https://a/c"}]}"#, "Hades").len(), 2);
        assert!(heroic_art_urls(library, "Celeste").is_empty());
        assert_eq!(lutris_slug("celeste-1234.yml", "", "Celeste"), "celeste");
        assert_eq!(lutris_slug("my-game-7.yml", "game:\n  exe: '/g/Foo/Foo-Win64-Shipping.exe'\n", "Foo"), "my-game");
        assert_eq!(lutris_slug("my-game-7.yml", "game:\n  exe: /g/Bar.exe\n", "Foo"), "");

        let apps = scratch("apps");
        fs::write(apps.join("a.desktop"), "[Desktop Entry]\nName=Other\nIcon=other\n").unwrap();
        fs::write(apps.join("b.desktop"), "[Desktop Entry]\nName=Hades II\nIcon=steam_icon_1145350\n").unwrap();
        assert_eq!(desktop_icon("HadesII", std::slice::from_ref(&apps)), "steam_icon_1145350");
        assert_eq!(desktop_icon("Celeste", &[apps]), "");

        let svg = scratch("icon").join("i.svg");
        fs::write(&svg, r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="8"><rect width="16" height="8" fill="red"/></svg>"#).unwrap();
        let png = image::load_from_memory(&icon_png(&svg.to_string_lossy()).unwrap()).unwrap();
        assert_eq!((png.width(), png.height()), (256, 128));

        // A filled icon keeps its colours; a line glyph takes the chip's.
        assert_eq!(tinted_png(&icon_png(&svg.to_string_lossy()).unwrap(), 0x102030), None);
        fs::write(&svg, r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="4" fill="black"/></svg>"#).unwrap();
        let line = image::load_from_memory(&tinted_png(&icon_png(&svg.to_string_lossy()).unwrap(), 0x102030).unwrap()).unwrap().into_rgba8();
        assert_eq!((line.get_pixel(0, 0).0, line.get_pixel(0, 255).0), ([0x10, 0x20, 0x30, 255], [0x10, 0x20, 0x30, 0]));
    }

}
