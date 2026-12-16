// The key of a catalogue entry, shared by the build script and the lookup.

pub const SEP: char = '\u{1f}';

/// FNV-1a, 64 bits. The build fails when two catalogue keys share a hash.
pub fn hash(key: impl Iterator<Item = u8>) -> u64 {
    key.fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3))
}

/// The key of a source whose translation depends on its context (a QML file or a class
/// of the original) and on the comment of qsTr's second argument.
pub fn in_context<'a>(context: &'a str, comment: &'a str, source: &'a str) -> impl Iterator<Item = u8> + 'a {
    let sep = || std::iter::once(SEP as u8);
    context.bytes().chain(sep()).chain(comment.bytes()).chain(sep()).chain(source.bytes())
}
