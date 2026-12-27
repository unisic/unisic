//! Finds what Auto-redact should cover in recognized text. Port of `findSensitiveText`
//! (src/editor/SensitiveText.cpp), detector for detector.

use fancy_regex::Regex;
use std::sync::LazyLock;

/// One stretch of text to cover.
///
/// `start` and `len` count chars (Unicode scalar values) of the text given to [`find`], not bytes.
/// The original counts UTF-16 units because QString does; nothing in it depends on that width, and
/// the two only differ past the BMP, where no detector matches anyway.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    pub start: usize,
    pub len: usize,
    /// `secret`, `email`, `iban`, `card`, `mac`, `ip` or `number`.
    pub kind: &'static str,
}

// QRegularExpression without UseUnicodeProperties keeps \d, \w, \s and \b ASCII, while the regex
// crates make them Unicode. So they are spelled out: D for \d, W for \w, S for \s, and \b becomes
// a look-around on W.
macro_rules! re {
    ($name:ident, $pattern:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| {
            let p = $pattern
                .replace("{D}", "0-9")
                .replace("{W}", "A-Za-z0-9_")
                .replace("{S}", r" \t\n\x0B\x0C\r")
                .replace("{B<}", "(?<![A-Za-z0-9_])")
                .replace("{B>}", "(?![A-Za-z0-9_])");
            Regex::new(&p).expect("built-in pattern")
        });
    };
}

re!(URL_CREDS, r"[A-Za-z][A-Za-z0-9+.-]*://[^{S}:/@]+:([^{S}/@]+)@");
// An underscore before the label is a boundary too, unlike in \b and in the original: DB_PASSWORD
// and GITHUB_TOKEN are how .env files and shell exports write it.
re!(
    KEY_VALUE,
    r#"(?<![A-Za-z0-9])(?i:(?:pass(?:word|wd)?|pwd|secret(?:[_-]?key)?|token|api[_-]?key|access[_-]?key|client[_-]?secret)["']?[{S}]*[:=][{S}]*["']?([^{S}"',;]{3,}))"#
);
re!(BEARER, r"{B<}(?i:bearer[{S}]+([A-Za-z0-9._~+/=-]{8,}))");
re!(
    KNOWN_TOKEN,
    r"{B<}(?:gh[pousr]_[A-Za-z0-9]{20,}|github_pat_[A-Za-z0-9_]{20,}|glpat-[A-Za-z0-9_-]{20,}|sk-[A-Za-z0-9_-]{20,}|AKIA[0-9A-Z]{16}|xox[abposr]-[A-Za-z0-9-]{10,}|AIza[0-9A-Za-z_-]{35})"
);
re!(JWT, r"{B<}eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}");
// Any other key-shaped run: 32+ characters mixing upper case, lower case and digits.
// Lower-case hex (git hashes, UUIDs) stays visible.
re!(LONG_KEY, r"(?<![A-Za-z0-9+/=_-])[A-Za-z0-9+/=_-]{32,}(?![A-Za-z0-9+/=_-])");
re!(EMAIL, r"[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}");
// Group 1 is the match without its 1-3 character tail: when the whole fails the checksum, a
// currency after the number ("... 2874 PLN") was swallowed as that tail, and the second pass
// tries the IBAN without it.
re!(IBAN, r"{B<}([A-Z]{2}[{D}]{2}(?: ?[A-Z0-9]{4}){2,7})(?: ?[A-Z0-9]{1,3})?{B>}");
// The whole grouped run or nothing: a 26-digit account number must not pass as the card hiding
// in its first 16 digits. The original's one look-behind with two lengths is split in two.
re!(CARD, r"(?<![{D}][ -])(?<![{D}-])[{D}](?:[ -]?[{D}]){12,18}(?![{D}-]|[ -][{D}])");
re!(MAC, r"{B<}[0-9A-Fa-f]{2}([:-])[0-9A-Fa-f]{2}(?:\1[0-9A-Fa-f]{2}){4}{B>}");
// No octet range check and a space allowed beside a dot: OCR reads a 0 as 6 or 8 and splits
// "166.66" into two words, and an address left visible over one misread digit costs more than a
// version number covered.
re!(IPV4, r"(?<![{D}.])[{D}]{1,3}(?: ?\. ?[{D}]{1,3}){3}(?:/[{D}]{1,2})?(?![{D}]|\.[{D}])");
re!(IPV6, r"(?<![0-9A-Fa-f:.])(?:[0-9A-Fa-f]{0,4}:){2,7}[0-9A-Fa-f]{0,4}(?![0-9A-Fa-f:])");
// Phone and account numbers: nine or more digits, grouped by spaces, dashes or brackets, an
// optional leading +.
// shortcut: a row of short table numbers ("100 200 300") reads as one, upgrade to a layout-aware
// rule if the review list stops being enough.
re!(NUMBER, r"(?<![{W}.,+])\+?\(?[{D}](?:[ ()-]{0,2}[{D}]){8,}(?![{W}]|[.,][{D}])");
re!(DATE, r"[{D}]{4}-[{D}]{2}-[{D}]{2}");
re!(TOKEN, r"(?<![!-~])[!-~]{10,64}(?![!-~])");

fn luhn_valid(s: &str) -> bool {
    let mut sum = 0;
    let mut dbl = false;
    for c in s.chars().rev() {
        let Some(mut d) = c.to_digit(10) else { continue };
        if dbl {
            d *= 2;
            if d > 9 {
                d -= 9;
            }
        }
        sum += d;
        dbl = !dbl;
    }
    sum % 10 == 0
}

// ISO 13616: the first four characters move to the end, letters become 10..35, and the whole
// number leaves 1 modulo 97.
fn iban_valid(s: &str) -> bool {
    let compact: Vec<u8> = s.bytes().filter(|b| *b != b' ').collect();
    if compact.len() < 15 || compact.len() > 34 {
        return false;
    }
    let mut rem = 0u32;
    for &c in compact[4..].iter().chain(&compact[..4]) {
        let v = if c.is_ascii_digit() { (c - b'0') as u32 } else { (c - b'A') as u32 + 10 };
        rem = (if v > 9 { rem * 100 } else { rem * 10 } + v) % 97;
    }
    rem == 1
}

fn mixed_case_and_digits(s: &str) -> bool {
    s.bytes().any(|c| c.is_ascii_uppercase())
        && s.bytes().any(|c| c.is_ascii_lowercase())
        && s.bytes().any(|c| c.is_ascii_digit())
}

// A clock (12:30:05) fits the pattern too; the address parser turns it away.
fn ipv6_valid(s: &str) -> bool {
    s.split(':').filter(|p| !p.is_empty()).count() >= 2 && s.parse::<std::net::Ipv6Addr>().is_ok()
}

// A date and time ("2026-11-09 01") reaches nine digits too and is left alone.
fn not_a_date(s: &str) -> bool {
    !DATE.is_match(s).unwrap_or(false)
}

const UP: usize = 0;
const LOW: usize = 1;
const DIG: usize = 2;
const SYM: usize = 3;

// Only ever asked about printable ASCII: the token pattern and the pieces beside it admit no more.
fn char_class(c: char) -> usize {
    if c.is_ascii_uppercase() {
        UP
    } else if c.is_ascii_lowercase() {
        LOW
    } else if c.is_ascii_digit() {
        DIG
    } else {
        SYM
    }
}

fn printable_ascii(c: char) -> bool {
    c > '\u{20}' && c < '\u{7f}'
}

// A piece OCR split off a password at a misread glyph: short and as mixed as one ("MqtBN63=",
// 5 runs of one class), unlike a word or label beside it ("Copy", "(copied)").
fn password_piece(s: &[char]) -> bool {
    if s.len() < 3 || s.len() > 24 {
        return false;
    }
    let mut runs = 0;
    let mut prev = usize::MAX;
    for &c in s {
        let k = char_class(c);
        runs += (k != prev) as i32;
        prev = k;
    }
    runs >= 4
}

// A password from a generator (Bitwarden, KeePassXC, a browser) has no label to anchor on; the
// order of its characters gives it away. In ordinary text a letter is mostly followed by a letter
// of the same case, in a random string each class (upper, lower, digit, symbol) is as likely as
// its share of the alphabet. Each step scores log2(random odds / ordinary odds) and the mean must
// lean clearly random. The table was measured by the original on ~100k tokens of code, docs and
// terminal output against 12k generated passwords.
// shortcut: misses lowercase-and-digit and Apple-style passwords ("abcdef-ghIjk1-lmnop2" reads as
// words), upgrade to a character-pair model if those misses get reported.
fn random_looking(s: &[char]) -> bool {
    // How often each class follows another in that corpus, [from][to].
    const ORDINARY: [[f64; 4]; 4] = [
        [0.242, 0.704, 0.020, 0.035],
        [0.045, 0.821, 0.014, 0.121],
        [0.032, 0.216, 0.549, 0.202],
        [0.078, 0.422, 0.091, 0.409],
    ];
    const ALPHABET: [i32; 4] = [26, 26, 10, 12];
    if s.windows(3).any(|w| w == [':', '/', '/']) {
        return false;
    }
    let mut cls: Vec<usize> = Vec::with_capacity(s.len());
    let mut present = [false; 4];
    let (mut letters, mut run, mut longest_run) = (0usize, 0, 0);
    let mut hex_only = true;
    for (i, &c) in s.iter().enumerate() {
        let k = char_class(c);
        // A version or a decimal ("v1.2.3-beta4").
        if k == DIG && i >= 2 && s[i - 1] == '.' && cls[i - 2] == DIG {
            return false;
        }
        run = if cls.last() == Some(&k) { run + 1 } else { 1 };
        longest_run = longest_run.max(run);
        cls.push(k);
        present[k] = true;
        letters += (k <= LOW) as usize;
        if k != SYM && !c.is_ascii_hexdigit() {
            hex_only = false;
        }
    }
    // A word or a number (6+ of one class in a row), a date (hardly any letters), hex (hashes,
    // IPv6, colors).
    if present.iter().filter(|p| **p).count() < 3 || longest_run > 5 || letters * 4 < s.len() || hex_only {
        return false;
    }
    let size: i32 = (0..4).filter(|k| present[*k]).map(|k| ALPHABET[k]).sum();
    let score: f64 = cls
        .windows(2)
        .map(|w| (ALPHABET[w[1]] as f64 / size as f64 / ORDINARY[w[0]][w[1]]).log2())
        .sum();
    score / (cls.len() - 1) as f64 >= 0.4
}

/// Every match in `text`, ascending by start, never overlapping: where two detectors claim the
/// same characters the earlier, more specific one wins (a card number is not also a long number).
/// Offsets are char indices, see [`Match`].
pub fn find(text: &str) -> Vec<Match> {
    let mut out: Vec<Match> = Vec::new();
    let char_at = |byte: usize| text[..byte].chars().count();
    fn overlaps(out: &[Match], s: usize, len: usize) -> bool {
        out.iter().any(|m| s < m.start + m.len && m.start < s + len)
    }
    // `group` picks the part to cover: the password of a URL, the value after "token:", the whole
    // match otherwise. `valid` vets what the pattern alone cannot (a checksum, a date).
    let mut scan = |re: &Regex, kind: &'static str, group: usize, valid: Option<fn(&str) -> bool>| {
        for caps in re.captures_iter(text) {
            // A pattern that ran out of backtracking budget finds nothing more.
            let Ok(caps) = caps else { break };
            let Some(m) = caps.get(group) else { continue };
            let (s, len) = (char_at(m.start()), m.as_str().chars().count());
            if len == 0 || overlaps(&out, s, len) || valid.is_some_and(|v| !v(m.as_str())) {
                continue;
            }
            out.push(Match { start: s, len, kind });
        }
    };

    // Secrets first: an e-mail-looking "pass@host" inside a URL is a password.
    scan(&URL_CREDS, "secret", 1, None);
    scan(&KEY_VALUE, "secret", 1, None);
    scan(&BEARER, "secret", 1, None);
    scan(&KNOWN_TOKEN, "secret", 0, None);
    scan(&JWT, "secret", 0, None);
    scan(&LONG_KEY, "secret", 0, Some(mixed_case_and_digits));
    scan(&EMAIL, "email", 0, None);
    scan(&IBAN, "iban", 0, Some(iban_valid));
    scan(&IBAN, "iban", 1, Some(iban_valid));
    scan(&CARD, "card", 0, Some(luhn_valid));
    scan(&MAC, "mac", 0, None);
    scan(&IPV4, "ip", 0, None);
    scan(&IPV6, "ip", 0, Some(ipv6_valid));
    scan(&NUMBER, "number", 0, Some(not_a_date));

    // Last, so an address, a card or an e-mail inside the token keeps its kind. OCR splits a
    // colored password at a misread glyph ("&rK58W&41j20Fz7 MqtBN63="): the pieces one space away
    // join it, or the tail stays readable beside the bar. Three a side at most.
    let chars: Vec<char> = text.chars().collect();
    for m in TOKEN.find_iter(text) {
        let Ok(m) = m else { break };
        let mut s = char_at(m.start());
        let mut e = s + m.as_str().chars().count();
        if overlaps(&out, s, e - s) || !random_looking(&chars[s..e]) {
            continue;
        }
        for _ in 0..3 {
            if !(e + 1 < chars.len() && chars[e] == ' ') {
                break;
            }
            let mut p = e + 1;
            while p < chars.len() && printable_ascii(chars[p]) {
                p += 1;
            }
            if !password_piece(&chars[e + 1..p]) || overlaps(&out, e + 1, p - e - 1) {
                break;
            }
            e = p;
        }
        for _ in 0..3 {
            if !(s >= 2 && chars[s - 1] == ' ') {
                break;
            }
            let mut q = s - 1;
            while q > 0 && printable_ascii(chars[q - 1]) {
                q -= 1;
            }
            if !password_piece(&chars[q..s - 1]) || overlaps(&out, q, s - 1 - q) {
                break;
            }
            s = q;
        }
        out.push(Match { start: s, len: e - s, kind: "secret" });
    }

    out.sort_by_key(|m| m.start);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn got(text: &str) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        find(text)
            .iter()
            .map(|m| format!("{}:{}", m.kind, chars[m.start..m.start + m.len].iter().collect::<String>()))
            .collect()
    }

    // The original's cases (tests/AnnotationCanvasTest.cpp, sensitiveTextFindsWhatToCover): each
    // input lists what must be covered, as "kind:text", in order.
    #[test]
    fn finds_what_the_original_covers() {
        let cases: &[(&str, &[&str])] = &[
            ("mail me: jan.kowalski@example.com now", &["email:jan.kowalski@example.com"]),
            ("server 192.168.1.20 and 10.0.0.1/24", &["ip:192.168.1.20", "ip:10.0.0.1/24"]),
            // As OCR reads them: a misread digit past 255, a space split off.
            ("89.193.132.262 and 166 .66.122.127", &["ip:89.193.132.262", "ip:166 .66.122.127"]),
            ("build 1.2.3.4.5", &[]),
            ("link fe80::1ff:fe23:4567:890a up", &["ip:fe80::1ff:fe23:4567:890a"]),
            ("at 12:30:05 and 2026-11-09 01:46:37", &[]),
            ("ether aa:bb:cc:dd:ee:ff", &["mac:aa:bb:cc:dd:ee:ff"]),
            ("card 4111 1111 1111 1111", &["card:4111 1111 1111 1111"]),
            // Fails Luhn: still covered, as a long number.
            ("card 4111 1111 1111 1112", &["number:4111 1111 1111 1112"]),
            ("IBAN PL61 1090 1014 0000 0712 1981 2874", &["iban:PL61 1090 1014 0000 0712 1981 2874"]),
            // A currency after it is not part of the number.
            ("IBAN PL61 1090 1014 0000 0712 1981 2874 PLN", &["iban:PL61 1090 1014 0000 0712 1981 2874"]),
            // An account number without the country code: all 26 digits, never only the
            // card-length start of it.
            ("nr 61 1090 1014 0000 0712 1981 2874", &["number:61 1090 1014 0000 0712 1981 2874"]),
            ("call +48 123 456 789", &["number:+48 123 456 789"]),
            ("code 1234 5678", &[]),
            ("password: hunter22", &["secret:hunter22"]),
            ("https://bob:s3cret@host.example/x", &["secret:s3cret"]),
            (
                "token ghp_abcdefghijklmnopqrstuvwxyz0123456789",
                &["secret:ghp_abcdefghijklmnopqrstuvwxyz0123456789"],
            ),
            ("commit 3f2a9c1e5b7d4f6a8c0e2b4d6f8a0c2e4b6d8f0a", &[]),
            ("key AbCdEf0123456789GhIjKlMnOpQrStUv", &["secret:AbCdEf0123456789GhIjKlMnOpQrStUv"]),
            // Unlabeled generator passwords, the first with the icon beside it read as a glyph.
            ("&r^K58W&41j#0Fz7mqtBN63# \u{53e3}", &["secret:&r^K58W&41j#0Fz7mqtBN63#"]),
            ("Xk3mP9qLw2Rt7v", &["secret:Xk3mP9qLw2Rt7v"]),
            ("pin q7#Rt2!vL9@x ok", &["secret:q7#Rt2!vL9@x"]),
            // The same password split at a misread glyph: the piece joins it, the button beside
            // it does not.
            ("&rK58W&41j20Fz7 MqtBN63= Copy", &["secret:&rK58W&41j20Fz7 MqtBN63="]),
            ("(copied) &rK5 8W&41j20Fz7MqtBN63=", &["secret:&rK5 8W&41j20Fz7MqtBN63="]),
            // Ordinary tokens of the same length stay visible.
            ("Ctrl+Shift+F12 m_ocrWordsBaseKey AppContext2 iPhone15Pro --lang=en-US", &[]),
            ("2026-11-15T23:16:22 x86_64-linux-gnu v1.2.3-beta4 qt6-qtbase-devel", &[]),
            ("/home/dean/Projects/unisic IMG_20240512_1234.jpg unisic-0.8.10-x86_64.AppImage", &[]),
            ("color \"#C8ACD6\", A-Z a-z 0-9 !@#$%^&*", &[]),
        ];
        for (text, want) in cases {
            assert_eq!(got(text), *want, "{text}");
        }
    }

    #[test]
    fn more_secrets() {
        assert_eq!(got("Authorization: Bearer abc.DEF_123-xyz"), ["secret:abc.DEF_123-xyz"]);
        assert_eq!(got("API_KEY = 'q1w2e3'"), ["secret:q1w2e3"]);
        assert_eq!(got("aws AKIAIOSFODNN7EXAMPLE x"), ["secret:AKIAIOSFODNN7EXAMPLE"]);
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.dBjftJeZ4CVPmB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(got(&format!("jwt {jwt}")), [format!("secret:{jwt}")]);
        // "compass:" is not "pass:", the word boundary holds.
        assert!(got("compass: north").is_empty());
    }

    // A label at the end of a variable's name, as every .env file and shell export has them.
    #[test]
    fn labels_behind_an_underscore() {
        assert_eq!(got("DB_PASSWORD=Kx9-demo-Qz74Lw"), ["secret:Kx9-demo-Qz74Lw"]);
        assert_eq!(got("DB_PASSWORD=hunter22"), ["secret:hunter22"]);
        assert_eq!(got("export MYSQL_ROOT_PASSWORD='hunter22'"), ["secret:hunter22"]);
        assert_eq!(got("db_pass: hunter22"), ["secret:hunter22"]);
        assert_eq!(got("STRIPE_API_KEY=q1w2e3"), ["secret:q1w2e3"]);
        assert_eq!(got("AWS_SECRET_ACCESS_KEY=q1w2e3"), ["secret:q1w2e3"]);
        assert_eq!(got("GITHUB_TOKEN=q1w2e3"), ["secret:q1w2e3"]);
        // Only the name's last word counts, and a word that merely ends like one does not.
        assert!(got("DB_PASSWORD_FILE=none").is_empty());
        assert!(got("SHIP_COMPASS=north").is_empty());
    }

    // SECRET_KEY, alone or behind a prefix.
    #[test]
    fn secret_key_labels() {
        assert_eq!(got("SECRET_KEY=q1w2e3"), ["secret:q1w2e3"]);
        assert_eq!(got("STRIPE_SECRET_KEY=q1w2e3"), ["secret:q1w2e3"]);
        assert_eq!(got("secretKey: \"q1w2e3\""), ["secret:q1w2e3"]);
        // Django's settings.py, whose keys mix in signs: all of it, not the part before a sign.
        assert_eq!(got("SECRET_KEY = 'django-insecure-4k#v(9&x=z'"), ["secret:django-insecure-4k#v(9&x=z"]);
        assert!(got("SECRET_KEYBOARD=q1w2e3").is_empty());
    }

    #[test]
    fn negatives() {
        assert!(got("on 2026-11-09 at noon").is_empty()); // a date
        assert!(got("released 2026-11-09 01").is_empty()); // date and hour: nine digits
        assert!(got("version 10.2.3 and 0.16.2").is_empty());
        assert!(got("total 1,234,567.89").is_empty());
        assert!(got("IBAN PL61 1090 1014 0000 0712 1981 2875") != ["iban:PL61 1090 1014 0000 0712 1981 2875"]);
        assert!(got("ether aa:bb-cc:dd:ee:ff").iter().all(|m| !m.starts_with("mac")));
    }

    #[test]
    fn checksums() {
        assert!(luhn_valid("4111111111111111"));
        assert!(!luhn_valid("4111111111111112"));
        assert!(iban_valid("GB82 WEST 1234 5698 7654 32"));
        assert!(!iban_valid("GB82 WEST 1234 5698 7654 33"));
        assert!(!iban_valid("GB82WEST"));
        assert!(ipv6_valid("2001:db8::1"));
        assert!(!ipv6_valid("12:30:05"));
        assert!(!ipv6_valid("::"));
    }

    #[test]
    fn random_looking_tells_passwords_from_words() {
        let r = |s: &str| random_looking(&s.chars().collect::<Vec<_>>());
        assert!(r("Xk3mP9qLw2Rt7v"));
        assert!(r("q7#Rt2!vL9@x"));
        assert!(!r("AppContext2"));
        assert!(!r("v1.2.3-beta4"));
        assert!(!r("https://Ab1.c"));
        assert!(!r("#C8ACD6FF00aa")); // hex
    }

    #[test]
    fn offsets_are_chars_not_bytes() {
        // Two-byte and four-byte characters before the match.
        let m = find("zażółć \u{1F600} a@b.io");
        assert_eq!(m, [Match { start: 9, len: 6, kind: "email" }]);
    }

    #[test]
    fn matches_never_overlap_and_are_sorted() {
        let m = find("a@b.io 10.0.0.1 password: hunter22 4111 1111 1111 1111");
        assert_eq!(m.len(), 4);
        for w in m.windows(2) {
            assert!(w[0].start + w[0].len <= w[1].start);
        }
    }
}
