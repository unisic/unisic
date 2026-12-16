# Sticker catalogue

`catalog.json` lists every fully-qualified emoji of Unicode 17.0 in Unicode's order with its
group and its five skin tones; `names.en.json` holds, in the same order, each one's English
name and search words, and `names.de.json` to `names.zh_CN.json` the same in the interface's
other languages. All are copied unmodified from the original Unisic's
`third_party/twemoji`, where `update.py` generates them from Unicode's `emoji-test.txt`
(https://unicode.org/Public/17.0.0/emoji/emoji-test.txt) and the CLDR 48.0.0 annotations
(https://github.com/unicode-org/cldr-json). All are under the Unicode License v3, full text
in `LICENSE.unicode`.

`twemoji.gz` is the art: every `.svg` of the original's `third_party/twemoji`, which are
`assets/svg/<name>` of the Twemoji v17.0.3 tag (https://github.com/jdecked/twemoji)
unmodified, packed as `name NUL svg NUL ...` and gzipped. A name is the emoji's code points
in lowercase hex joined with `-`. Graphics copyright (c) 2014-2021 Twitter and (c)
2022-present Jason Sofonia & Justine De Caires, licensed under CC BY 4.0, full text in
`LICENSE.twemoji`. To pack it again from a directory of those files:

    python3 -c "import os,gzip,sys; d=sys.argv[1]; open('twemoji.gz','wb').write(gzip.compress(b''.join(n[:-4].encode()+b'\\0'+open(os.path.join(d,n),'rb').read().strip()+b'\\0' for n in sorted(os.listdir(d)) if n.endswith('.svg')),9,mtime=0))" DIR
