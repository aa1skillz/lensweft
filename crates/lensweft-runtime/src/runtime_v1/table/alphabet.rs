//! The order of texts for people: ASCII signs and digits, the letters of the
//! Vietnamese alphabet, then everything else by its code. The letters of the whole text
//! count first and their tones only when they are the same, as in a dictionary:
//! An, Án, Ánh, Ban, Đà Nẵng, Vinh. A mark that is typed on its own counts like
//! the letter that has it. Capital letters do not count here.
use std::{cmp::Ordering, iter::Peekable, ops::RangeInclusive, str::Chars, sync::LazyLock};
use unicase::UniCase;

const LETTERS: &str = "aăâbcdđeêfghijklmnoôơpqrstuưvwxyz";

/// Letters with a mark: the plain letter and all that begin with it, each with
/// the marks of `TONES` in their order. A space stands for none.
const MARKED: [(char, &str); 12] = [
    ('a', "àảãáạ"),
    ('ă', "ằẳẵắặ"),
    ('â', "ầẩẫấậ"),
    ('e', "èẻẽéẹ"),
    ('ê', "ềểễếệ"),
    ('i', "ìỉĩíị"),
    ('o', "òỏõóọ"),
    ('ô', "ồổỗốộ"),
    ('ơ', "ờởỡớợ"),
    ('u', "ùủũúụ"),
    ('ư', "ừửữứự"),
    ('y', "ỳỷỹýỵ"),
];

/// Letters of other languages, which stand after the plain letter.
const FOREIGN: [(char, &str); 7] = [
    ('a', "äåā"),
    ('c', "çćč"),
    ('e', "ëēė"),
    ('i', "ïîī"),
    ('n', "ñńň"),
    ('o', "öøō"),
    ('u', "üûū"),
];

/// Marks on their own, in the order of the tones.
const TONES: [char; 5] = ['\u{300}', '\u{309}', '\u{303}', '\u{301}', '\u{323}'];
const CIRCUMFLEX: char = '\u{302}';
const BREVE: char = '\u{306}';
const HORN: char = '\u{31b}';

/// One letter or sign: its place in the alphabet, then its tone.
#[derive(Clone, Copy)]
struct Letter {
    place: u32,
    tone: u8,
}

/// The first place of the letters, and of what comes after them.
const FIRST: u32 = 0x81;
const OTHER: u32 = 0x100;

fn is_mark(one: char) -> bool {
    TONES.contains(&one) || [CIRCUMFLEX, BREVE, HORN].contains(&one)
}

/// The letters that `FOLDED` knows: Latin ones, and the Vietnamese ones that
/// stand far behind them.
const LATIN: RangeInclusive<u32> = 0xc0..=0x1b0;
const VIETNAMESE: RangeInclusive<u32> = 0x1ea0..=0x1ef9;

/// A capital letter or a small one, as the small plain letter and its tone.
#[derive(Clone, Copy)]
struct Folded {
    small: char,
    plain: char,
    tone: u8,
}

/// Read for every letter of a large table, so it is worked out only once. None
/// for a letter that folds into several.
static FOLDED: LazyLock<Vec<Option<Folded>>> = LazyLock::new(|| {
    let all = LATIN.chain(VIETNAMESE).filter_map(char::from_u32);
    all.map(|one| {
        let folded = folded(one);
        let mut folded = folded.chars();
        let (Some(small), None) = (folded.next(), folded.next()) else {
            return None;
        };
        let (plain, tone) = apart(small);
        Some(Folded { small, plain, tone })
    })
    .collect()
});

fn known(one: char) -> Option<Folded> {
    let one = u32::from(one);
    let at = if LATIN.contains(&one) {
        one - LATIN.start()
    } else if VIETNAMESE.contains(&one) {
        LATIN.end() - LATIN.start() + 1 + one - VIETNAMESE.start()
    } else {
        return None;
    };
    *FOLDED.get(usize::try_from(at).ok()?)?
}

fn folded(one: char) -> String {
    let mut bytes = [0; 4];
    UniCase::new(&*one.encode_utf8(&mut bytes)).to_folded_case()
}

/// The plain letter and the tone of a small letter.
fn apart(one: char) -> (char, u8) {
    let number = |at: usize| u8::try_from(at + 1).unwrap_or(u8::MAX);
    for (letter, with) in MARKED {
        if let Some(at) = with.chars().position(|known| known == one) {
            return (letter, number(at));
        }
    }
    for (letter, with) in FOREIGN {
        if let Some(at) = with.chars().position(|known| known == one) {
            return (letter, number(TONES.len() + at));
        }
    }
    (one, 0)
}

/// The place of each ASCII character.
const ASCII: [u32; 128] = {
    let mut places = [0; 128];
    let mut at = 0;
    while at < places.len() {
        places[at] = at as u32 + 1;
        at += 1;
    }
    let letters = LETTERS.as_bytes();
    let (mut at, mut place) = (0, FIRST);
    while at < letters.len() {
        if letters[at].is_ascii() {
            places[letters[at] as usize] = place;
        }
        // The first byte of every character counts.
        if letters[at] & 0xc0 != 0x80 {
            place += 1;
        }
        at += 1;
    }
    places
};

fn place(letter: char) -> u32 {
    if let Some(place) = ASCII.get(letter as usize) {
        return *place;
    }
    let at = LETTERS.chars().position(|known| known == letter);
    match at.map(u32::try_from) {
        Some(Ok(at)) => FIRST + at,
        _ => OTHER + u32::from(letter),
    }
}

/// The characters without capital letters. It gives the same for two texts
/// exactly when `UniCase` says that they are equal.
struct Small<'t> {
    text: Chars<'t>,
    /// The others of a letter that folds into several.
    more: std::vec::IntoIter<char>,
}

fn small(text: &str) -> Small<'_> {
    Small {
        text: text.chars(),
        more: Vec::new().into_iter(),
    }
}

impl Iterator for Small<'_> {
    type Item = char;

    fn next(&mut self) -> Option<char> {
        if let Some(one) = self.more.next() {
            return Some(one);
        }
        let one = self.text.next()?;
        if one.is_ascii() {
            return Some(one.to_ascii_lowercase());
        }
        if let Some(known) = known(one) {
            return Some(known.small);
        }
        self.more = folded(one).chars().collect::<Vec<_>>().into_iter();
        self.more.next()
    }
}

struct Letters<'t>(Peekable<Small<'t>>);

impl Iterator for Letters<'_> {
    type Item = Letter;

    fn next(&mut self) -> Option<Letter> {
        let one = self.0.next()?;
        let (mut letter, mut tone) = known(one).map_or((one, 0), |one| (one.plain, one.tone));
        while let Some(mark) = self.0.next_if(|next| is_mark(*next)) {
            match (letter, mark) {
                ('a', BREVE) => letter = 'ă',
                ('a', CIRCUMFLEX) => letter = 'â',
                ('e', CIRCUMFLEX) => letter = 'ê',
                ('o', CIRCUMFLEX) => letter = 'ô',
                ('o', HORN) => letter = 'ơ',
                ('u', HORN) => letter = 'ư',
                _ => {
                    let known = TONES.iter().position(|tone| *tone == mark);
                    let known = known.unwrap_or(TONES.len()) + 1;
                    tone = u8::try_from(known).unwrap_or(u8::MAX);
                }
            }
        }
        Some(Letter {
            place: place(letter),
            tone,
        })
    }
}

/// The places of a, e, o and u, which a mark can make another letter.
const CHANGED: [u32; 4] = [
    ASCII[b'a' as usize],
    ASCII[b'e' as usize],
    ASCII[b'o' as usize],
    ASCII[b'u' as usize],
];

fn letters(text: &str) -> Letters<'_> {
    Letters(small(text).peekable())
}

/// Both texts without the letters that they have in common at the start. A mark
/// stays with its letter.
fn different_ends<'t>(a: &'t str, b: &'t str) -> (&'t str, &'t str) {
    // Whole pieces first: long texts often begin alike.
    const PIECE: usize = 8;
    let (pieces, _) = a.as_bytes().as_chunks::<PIECE>();
    let (others, _) = b.as_bytes().as_chunks::<PIECE>();
    let pieces = pieces.iter().zip(others);
    let mut start = PIECE * pieces.take_while(|(a, b)| a == b).count();
    let rest = a.as_bytes()[start..].iter().zip(&b.as_bytes()[start..]);
    start += rest.take_while(|(a, b)| a == b).count();
    while !a.is_char_boundary(start) || !b.is_char_boundary(start) {
        start -= 1;
    }
    let marked = |text: &str| text[start..].chars().next().is_some_and(is_mark);
    if marked(a) || marked(b) {
        let letter = a[..start].char_indices().rfind(|(_, one)| !is_mark(*one));
        start = letter.map_or(0, |(at, _)| at);
    }
    (&a[start..], &b[start..])
}

/// Texts are equal here exactly when they differ in capital letters only.
pub(super) fn compare(a: &str, b: &str) -> Ordering {
    if a == b {
        return Ordering::Equal;
    }
    let (a, b) = different_ends(a, b);
    // Nearly always the first letters say it.
    let first = |text: &str| match text.chars().next() {
        None => Some(0),
        Some(one) if one.is_ascii() => Some(place(one.to_ascii_lowercase())),
        Some(one) => known(one).map(|one| place(one.plain)),
    };
    if let (Some(a), Some(b)) = (first(a), first(b)) {
        // A mark that follows changes a letter, but only one that can have it.
        let alone = |place| !CHANGED.contains(&place);
        if a != b && alone(a) && alone(b) {
            return a.cmp(&b);
        }
    }
    let places = letters(a)
        .map(|one| one.place)
        .cmp(letters(b).map(|one| one.place));
    let tones = || {
        letters(a)
            .map(|one| one.tone)
            .cmp(letters(b).map(|one| one.tone))
    };
    places.then_with(tones).then_with(|| small(a).cmp(small(b)))
}

/// The places of the first letters as a number that never says another order
/// than `compare`. It says nothing after a character outside of the alphabet.
pub(super) fn rank(text: &str) -> u64 {
    let mut rank = 0;
    let mut letters = letters(text);
    let mut outside = false;
    for _ in 0..8 {
        let place = match letters.next() {
            _ if outside => u8::MAX,
            None => 0,
            Some(letter) => u8::try_from(letter.place).unwrap_or(u8::MAX),
        };
        outside |= place == u8::MAX;
        rank = rank << 8 | u64::from(place);
    }
    rank
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_stand_as_in_a_vietnamese_dictionary() {
        let sorted = [
            "",
            " An",
            "#1",
            "10",
            "2",
            "an",
            "Àn",
            "Án",
            "Anh",
            "Ánh",
            "Ăn",
            "Ân",
            "Ba",
            "Dung",
            "Đà Nẵng",
            "Đào",
            "Em",
            "Ếch",
            "Hoa",
            "Hoà",
            "Hoả",
            "Hoã",
            "Hoá",
            "Hoạ",
            "Hoan",
            "Müller",
            "Mz",
            "Oanh",
            "Ông",
            "Ơn",
            "Uyên",
            "Ưng",
            "Vinh",
            "Yên",
            "Zoe",
            "Жан",
            "中",
        ];
        for (at, a) in sorted.iter().enumerate() {
            for (other, b) in sorted.iter().enumerate() {
                assert_eq!(compare(a, b), at.cmp(&other), "{a:?} {b:?}");
                let ranks = rank(a).cmp(&rank(b));
                assert!(ranks.is_eq() || ranks == at.cmp(&other), "{a:?} {b:?}");
            }
        }
    }

    #[test]
    fn every_character_folds_as_everywhere_else() {
        for one in char::MIN..=char::MAX {
            let text = String::from(one);
            assert!(small(&text).eq(folded(one).chars()), "{one:?}");
            // The table says what the lists say, and no two letters share a place.
            let known = letters(&text).next().unwrap();
            let first = folded(one).chars().next().unwrap();
            let (plain, tone) = apart(first);
            assert_eq!((known.place, known.tone), (place(plain), tone), "{one:?}");
        }
        for (at, letter) in LETTERS.chars().enumerate() {
            assert_eq!(place(letter) as usize, FIRST as usize + at);
        }
    }

    /// The short ways give what the whole texts give.
    #[test]
    fn short_ways_change_nothing() {
        let parts = [
            "",
            "a",
            "A",
            "á",
            "Ắ",
            "a\u{306}",
            "a\u{306}\u{301}",
            "\u{301}",
            "\u{302}",
            "o",
            "ß",
            "ss",
            "đ",
            "Đ",
            "1",
            " ",
            "中",
            "İ",
        ];
        let long = parts.iter().flat_map(|a| parts.iter().map(move |b| (a, b)));
        let texts: Vec<_> = long
            .flat_map(|(a, b)| ["", "12345678"].map(|start| format!("{start}{a}{b}")))
            .collect();
        for (a, b) in texts.iter().flat_map(|a| texts.iter().map(move |b| (a, b))) {
            let places = |text| letters(text).map(|one| one.place).collect::<Vec<_>>();
            let tones = |text| letters(text).map(|one| one.tone).collect::<Vec<_>>();
            let whole = |text| (places(text), tones(text), small(text).collect::<Vec<_>>());
            assert_eq!(compare(a, b), whole(a).cmp(&whole(b)), "{a:?} {b:?}");
            let ranks = rank(a).cmp(&rank(b));
            assert!(ranks.is_eq() || ranks == compare(a, b), "{a:?} {b:?}");
        }
    }

    #[test]
    fn marks_on_their_own_and_capital_letters_change_no_place() {
        // The same word, typed on a Mac: every mark after its letter.
        let apart = "D\u{323}u\u{31b}\u{301}a";
        assert_eq!(compare("Đứa", "Đứb"), Ordering::Less);
        let word = "Đư\u{301}a";
        assert_ne!(compare(word, "đứa"), Ordering::Equal);
        for (before, after) in [("Đừa", word), (word, "Đựa"), ("Dừa", apart)] {
            assert_eq!(compare(before, after), Ordering::Less, "{before} {after}");
        }
        for (a, b) in [
            ("ĐÀ NẴNG", "đà nẵng"),
            ("STRASSE", "straße"),
            ("ΣΑΣ", "σας"),
        ] {
            assert_eq!(compare(a, b), Ordering::Equal, "{a} {b}");
            assert_eq!(rank(a), rank(b));
        }
    }
}
