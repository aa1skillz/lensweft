use super::*;

fn parts(first: &str, second: &str) -> [String; 2] {
    let [a, b] = marks(first, second);
    [first[a].to_owned(), second[b].to_owned()]
}

#[test]
fn only_the_letters_that_differ_are_marked() {
    for (first, second, one, two) in [
        ("2634817", "2634818", "7", "8"),
        ("2634859", "2634860", "59", "60"),
        ("Riverside Food Hall", "Riverside Food Halls", "", "s"),
        ("Khu A, Bắc Ninh", "Khu B, Bắc Ninh", "A", "B"),
        ("K-01 ", "K-01", " ", ""),
        ("Halls Halls", "Halls", "Halls Halls", "Halls"),
    ] {
        assert_eq!(parts(first, second), [one, two], "{first} / {second}");
    }
}

#[test]
fn a_vietnamese_letter_and_its_marks_are_one_character() {
    // One code point against another, and a letter with a mark of its own.
    assert_eq!(parts("Bến Thành", "Bên Thành"), ["ế", "ê"]);
    let apart = "Be\u{302}\u{301}n Thành";
    assert_eq!(parts(apart, "Bên Thành"), ["e\u{302}\u{301}", "ê"]);
    // The same letter, written in two ways, is still a difference to show.
    assert_eq!(parts(apart, "Bến Thành"), ["e\u{302}\u{301}", "ế"]);
}

#[test]
fn a_value_that_differs_in_most_letters_is_marked_whole() {
    assert_eq!(parts("Hải Phòng", "Hà Nội"), ["Hải Phòng", "Hà Nội"]);
    assert_eq!(parts("", "gọi trước"), ["", "gọi trước"]);
    // The engine could not read either, so they differ with the same letters.
    assert_eq!(parts("n/a", "n/a"), ["n/a", "n/a"]);
}

#[test]
fn a_difference_far_inside_a_long_text_comes_into_sight() {
    let first = "Giao hàng tại kho số 3, đường Trần Hưng Đạo, trước 9 giờ";
    let second = "Giao hàng tại kho số 3, đường Trần Hưng Đạo, trước 8 giờ";
    let [mark, _] = marks(first, second);
    let (text, mark) = reveal(first, mark, &|_, _| false);
    assert_eq!((&text[mark], text.as_str()), ("9", "…, trước 9 giờ"));
    // What fits stays as it is.
    let [mark, _] = marks(first, second);
    let whole = reveal(first, mark.clone(), &|_, _| true);
    assert_eq!(whole, (first.to_owned(), mark));
}

#[test]
fn a_kind_without_rows_and_equal_rows_left_out_are_no_choice() {
    let mut facts = Facts {
        step: Id::new("compare").unwrap(),
        tables: ["One".into(), "Two".into()],
        keys: Vec::new(),
        pairs: Vec::new(),
        rows: Vec::new(),
        nth: Vec::new(),
        counts: [3, 0, 2, 5],
        left_out: true,
    };
    let kinds = |facts: &Facts| facts.kinds().map(|(state, _)| state).collect::<Vec<_>>();
    assert_eq!(kinds(&facts), [RowState::Different, RowState::OnlySecond]);
    facts.left_out = false;
    assert_eq!(kinds(&facts).last(), Some(&RowState::Same));
    assert!(!facts.unmatched());
    facts.counts = [0, 5, 3, 0];
    assert!(facts.unmatched());
    // An empty table is no question of the column.
    facts.counts = [0, 5, 0, 0];
    assert!(!facts.unmatched());
    let say = |state| facts.state_words(state, Locale::Vi);
    assert_eq!(say(RowState::OnlySecond), "Chỉ có ở Two");
}

#[test]
fn thousands_stand_apart_only_in_numbers() {
    for (text, shown) in [
        ("2634817", "2\u{2009}634\u{2009}817"),
        ("-25000", "-25\u{2009}000"),
        ("120000", "120\u{2009}000"),
        // Short ones, codes, dates and texts stay as the table has them.
        ("9999", "9999"),
        ("0012345", "0012345"),
        ("2026-12-31", "2026-12-31"),
        ("12345.60", "12345.60"),
        ("A12345", "A12345"),
        ("", ""),
        ("-", "-"),
    ] {
        assert_eq!(gaps(text.to_owned()), shown, "{text}");
    }
}

#[test]
fn a_long_value_says_that_it_goes_on_and_shows_where_it_differs() {
    // Every letter has a mark of its own, so it is two signs and one character.
    let same = "e\u{301}".repeat(LOOKED_AT);
    let clean_pair = |a: &str, b: &str| shown_pair(a, b, true).map(|one| one.text);
    let [first, second] = clean_pair(&format!("{same}A tail"), &format!("{same}B tail"));
    assert_ne!(first, second);
    for (text, end) in [(&first, "A tail"), (&second, "B tail")] {
        assert!(
            text.starts_with("…e\u{301}") && text.ends_with(end),
            "{text}"
        );
        assert!(text.chars().count() < 60);
    }
    let [mark, _] = marks(&first, &second);
    assert_eq!(&first[mark], "A");
    // Alone it is cut between two characters, and says so.
    let alone = clean(&format!("a{same}"));
    assert!(alone.ends_with("e\u{301}…") && alone.chars().count() == LOOKED_AT);
    // What goes on after the difference says so too, and what fits is whole.
    let [first, second] = clean_pair(&format!("A{same}"), &format!("B{same}"));
    assert!(first.starts_with('A') && second.starts_with('B'));
    assert!(first.ends_with('…') && second.ends_with('…'));
    assert_eq!(clean_pair("1.0", "1"), ["1.0", "1"]);
    // One text is the beginning of the other.
    let [first, second] = clean_pair(&same, &format!("{same}!"));
    assert_eq!(format!("{first}!"), second);
}

#[test]
fn a_difference_without_ink_has_a_sign() {
    let shown = |a: &str, b: &str| shown_pair(a, b, true).map(|one| (one.text, one.hidden));
    for (first, second, one, two) in [
        ("a\tb", "a b", "a→b", "a·b"),
        ("K-01 ", "K-01", "K-01·", "K-01"),
        ("K-01", "K-01\u{a0}", "K-01", "K-01NBSP"),
        ("\u{200f}A", "\u{200e}A", "RLMA", "LRMA"),
        ("\u{202e}A", "\u{2066}A", "RLOA", "LRIA"),
        ("a\u{200b}b", "ab", "aZWSPb", "ab"),
        ("a\u{7}b", "a b", "aU+0007b", "a·b"),
        // The tab is the first difference, and there are more.
        ("a\tb x", "a b y", "a→b x", "a·b y"),
        // One more blank than the other has.
        ("a  b", "a b", "a ·b", "a b"),
        // Each side for itself, whatever the other one has there.
        ("a\tX", "aY", "a→X", "aY"),
        ("a b", "axb", "a·b", "axb"),
        ("Food", "Food Hall", "Food", "Food·Hall"),
        // After the whole letter, and not between it and its accent.
        ("e\u{301}", "e\u{301} x", "e\u{301}", "e\u{301}·x"),
        ("a\u{200d}", "a", "aZWJ", "a"),
    ] {
        let [(a, _), (b, _)] = shown(first, second);
        assert_eq!([a.as_str(), &b], [one, two], "{first:?} / {second:?}");
    }
    let [(_, tab), (_, none)] = shown("a\tX", "aY");
    assert_eq!((tab.as_str(), none.as_str()), ("\t", ""));
    // What can be seen explains itself.
    for (first, second) in [
        ("a b", "a c"),
        ("", "x"),
        ("e", "e\u{301} x"),
        // A blank with an accent has ink, whatever stands beside the accent.
        ("a \u{301}", "ax\u{301}"),
        ("a \u{301}b", "a \u{300}b"),
    ] {
        let [(a, x), (b, y)] = shown(first, second);
        assert_eq!([a.as_str(), &b, &x, &y], [first, second, "", ""]);
    }
    // The engine takes them for equal, so nothing is to be explained.
    let [one, two] = shown_pair("a\tb", "a b", false);
    assert_eq!((one.text, two.text), ("a b".into(), "a b".into()));
}

/// The other side can have the sign itself in its text. The two never look the
/// same, also for someone who does not see the colours.
#[test]
fn a_sign_never_looks_like_the_same_letters_of_a_text() {
    for (hidden, letters) in [
        ("a\tb", "a→b"),
        ("a b", "a·b"),
        ("a\nb", "a↵b"),
        ("a\u{200f}b", "aRLMb"),
    ] {
        let looks = shown_pair(hidden, letters, true).map(|one| {
            let mark = Some(1..one.text.len() - 1);
            let line = Line {
                text: one.text,
                mark,
                signs: one.signs,
                hidden: one.hidden,
            };
            let looks = looks(&line, gpui::black(), gpui::white());
            assert_eq!(line.text, letters);
            let [(at, look)] = &looks[..] else {
                panic!("one part of it differs: {looks:?}");
            };
            assert_eq!(at, &(1..letters.len() - 1));
            *look
        });
        assert!(looks[0].underline.is_some() && looks[1].underline.is_none());
        assert_ne!(looks[0].font_weight, looks[1].font_weight);
    }
}

#[test]
fn a_sign_far_inside_a_long_text_is_in_sight_and_keeps_its_place() {
    let same = "word ".repeat(LOOKED_AT);
    let both = [format!("{same}x\ty"), format!("{same}x y")];
    for (one, sign) in shown_pair(&both[0], &both[1], true).iter().zip(["→", "·"]) {
        assert!(one.text.starts_with('…') && one.text.chars().count() < 60);
        assert_eq!(&one.text[one.signs.clone()], sign, "{}", one.text);
    }
}
