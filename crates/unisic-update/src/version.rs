// VersionCompare.h: release-tag comparison for the update checker.

/// "v0.5.1b" is ([0, 5, 1], "b"): a leading v or V goes, the dotted numbers are the
/// version, whatever follows them is the pre-release suffix. None without a number.
fn numeric_part(s: &str) -> Option<(Vec<u64>, &str)> {
    let t = s.trim();
    let t = t.strip_prefix(['v', 'V']).unwrap_or(t);
    let mut numbers = Vec::new();
    let mut rest = t;
    loop {
        let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let Ok(n) = rest[..digits].parse() else { break };
        numbers.push(n);
        rest = &rest[digits..];
        // A dot belongs to the version only with a number after it.
        match rest.strip_prefix('.') {
            Some(after) if after.starts_with(|c: char| c.is_ascii_digit()) => rest = after,
            _ => break,
        }
    }
    if numbers.is_empty() { None } else { Some((numbers, rest)) }
}

/// A suffix as a word and a number, either optional: "-test8" is ("test", 8).
fn suffix_parts(suffix: &str) -> Option<(String, u64)> {
    let lower = suffix.to_lowercase();
    let separator = |c: char| matches!(c, '-' | '.' | '_');
    let rest = lower.strip_prefix(separator).unwrap_or(&lower);
    let word: String = rest.chars().take_while(char::is_ascii_alphabetic).collect();
    let rest = &rest[word.len()..];
    let rest = rest.strip_prefix(separator).unwrap_or(rest);
    if !rest.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some((word, rest.parse().unwrap_or(0)))
}

/// alpha < beta < rc; any other word ("test", the tester builds) ranks with beta, and
/// within one rank the higher number wins (no number counts as 0).
fn suffix_newer(remote: &str, local: &str) -> bool {
    let rank = |word: &str| match word {
        "a" | "alpha" => 1,
        "rc" => 3,
        _ => 2,
    };
    let (Some((r_word, r_n)), Some((l_word, l_n))) = (suffix_parts(remote), suffix_parts(local)) else { return false };
    if rank(&r_word) != rank(&l_word) {
        return rank(&r_word) > rank(&l_word);
    }
    r_n > l_n
}

/// True when `remote` supersedes the running `local`. Equal numbers: a final release
/// supersedes a prerelease ("0.5.1b" upgrades to "0.5.1"), never the reverse, and between
/// two prereleases the suffix decides. An unparsable remote is never an update.
pub fn is_newer(remote: &str, local: &str) -> bool {
    let Some((r, r_suffix)) = numeric_part(remote) else { return false };
    let (l, l_suffix) = numeric_part(local).unwrap_or_default();
    if r != l {
        return r > l;
    }
    if l_suffix.is_empty() {
        return false;
    }
    r_suffix.is_empty() || suffix_newer(r_suffix, l_suffix)
}

/// The smoke test's "version compare" step.
pub fn check() -> bool {
    is_newer("0.5.2", "0.5.1") && !is_newer("v0.5.1", "0.5.1") && is_newer("0.5.1", "0.5.1b") && !is_newer("0.5.0", "0.5.1")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_higher_number_is_newer_and_the_tag_prefix_does_not_count() {
        assert!(check());
        assert!(is_newer("v0.10.0", "0.9.9"));
        assert!(is_newer("1.2.0", "1.2"));
        assert!(!is_newer("1.2", "1.2.0"));
        assert!(!is_newer("", "0.1.0"));
        assert!(!is_newer("latest", "0.1.0"));
        assert!(is_newer("0.1.0", "junk"));
    }

    #[test]
    fn a_final_release_supersedes_its_prereleases_and_never_the_reverse() {
        assert!(is_newer("0.5.1", "0.5.1b"));
        assert!(!is_newer("0.5.1b", "0.5.1"));
        assert!(!is_newer("0.5.1-rc1", "0.5.1"));
    }

    #[test]
    fn between_two_prereleases_the_suffix_decides() {
        assert!(is_newer("0.8.10-test8", "0.8.10-test7"));
        assert!(!is_newer("0.8.10-test7", "0.8.10-test7"));
        assert!(is_newer("0.5.1b2", "0.5.1b"));
        assert!(is_newer("0.5.1-rc1", "0.5.1-beta9"));
        assert!(is_newer("0.5.1-test1", "0.5.1-alpha3"));
        assert!(!is_newer("0.5.1-alpha4", "0.5.1-beta"));
        // A suffix the pattern does not read is never newer.
        assert!(!is_newer("0.5.1-rc1+build", "0.5.1-rc0"));
    }
}
