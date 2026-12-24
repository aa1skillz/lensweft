//! Exact work on UTF-8 texts. Places and lengths are counted in characters
//! (Unicode scalar values).
use super::{
    Answer, Argument, Argument::*, Arguments, Given, Limit, Needs, Problem, Recipe, Sample,
    MAX_BYTES,
};
use lensweft_catalog::{TEXT_FORMAT_ID, TEXT_FORMAT_PIECES_VERSION};

pub(super) const RECIPES: &[Recipe] = &[
    Recipe {
        id: TEXT_FORMAT_ID,
        version: TEXT_FORMAT_PIECES_VERSION,
        needs: Needs::Nothing,
        limits: &[],
        early: None,
        // The pieces are together already.
        work: |given| {
            given
                .text("pieces")
                .map(|text| Answer::Text(text.to_owned()))
        },
        samples: &[
            gives(&[Text("Đơn 7, 24/12")], Given::Text("Đơn 7, 24/12")),
            gives(&[Text("{name}")], Given::Text("{name}")),
        ],
    },
    Recipe {
        id: "text.substring",
        version: 1,
        needs: Needs::Nothing,
        limits: &[("start", Limit::Count), ("count", Limit::Count)],
        early: Some(substring_fits),
        work: |given| {
            substring_fits(given)?;
            let (start, count) = (given.count("start")?, given.count("count")?);
            let text = given.text("text")?.chars().skip(start).take(count);
            Ok(Answer::Text(text.collect()))
        },
        samples: &[
            gives(
                &[Text("Tiếng Việt"), Integer(6), Integer(4)],
                Given::Text("Việt"),
            ),
            gives(&[Text("ab"), Integer(2), Integer(0)], Given::Text("")),
            fails(&[Text("ab"), Integer(1), Integer(2)], Problem::Invalid),
            fails(&[Text("ab"), Integer(-1), Integer(1)], Problem::Invalid),
            fails(&[Text("ab"), Integer(0), Integer(8193)], Problem::Limit),
        ],
    },
    Recipe {
        id: "text.index_of",
        version: 1,
        needs: Needs::Nothing,
        limits: &[("needle", Limit::NotEmpty)],
        early: None,
        work: |given| {
            let text = given.text("text")?;
            let place = text.find(given.text("needle")?);
            let characters = place.map_or(-1, |place| text[..place].chars().count() as i64);
            Ok(Answer::Integer(characters))
        },
        samples: &[
            gives(&[Text("đơn số 7"), Text("số")], Given::Integer(4)),
            gives(&[Text("abc"), Text("x")], Given::Integer(-1)),
            fails(&[Text("abc"), Text("")], Problem::Invalid),
        ],
    },
    Recipe {
        id: "text.repeat",
        version: 1,
        needs: Needs::Nothing,
        limits: &[("count", Limit::Count)],
        early: None,
        work: |given| {
            let (text, count) = (given.text("text")?, given.count("count")?);
            fits(text.len().checked_mul(count))?;
            Ok(Answer::Text(text.repeat(count)))
        },
        samples: &[
            gives(&[Text("ab"), Integer(3)], Given::Text("ababab")),
            gives(&[Text("ab"), Integer(0)], Given::Text("")),
            fails(&[Text("ab"), Integer(4097)], Problem::Limit),
            fails(&[Text("ab"), Integer(-1)], Problem::Invalid),
        ],
    },
    Recipe {
        id: "text.pad",
        version: 1,
        needs: Needs::Nothing,
        limits: &[("width", Limit::Count), ("pad", Limit::OneCharacter)],
        early: None,
        work: |given| {
            let (text, pad) = (given.text("text")?, given.text("pad")?);
            let missing = given.count("width")?.saturating_sub(text.chars().count());
            let size = pad.len().checked_mul(missing);
            fits(size.and_then(|size| size.checked_add(text.len())))?;
            let pad = pad.repeat(missing);
            Ok(Answer::Text(match given.text("side")? {
                "left" => pad + text,
                _ => text.to_owned() + &pad,
            }))
        },
        samples: &[
            gives(
                &[Text("7"), Integer(3), Text("0"), Text("left")],
                Given::Text("007"),
            ),
            gives(
                &[Text("7"), Integer(3), Text("ế"), Text("right")],
                Given::Text("7ếế"),
            ),
            gives(
                &[Text("long"), Integer(2), Text("0"), Text("left")],
                Given::Text("long"),
            ),
            fails(
                &[Text("7"), Integer(3), Text("ab"), Text("left")],
                Problem::Invalid,
            ),
            fails(
                &[Text("7"), Integer(3), Text("0"), Text("middle")],
                Problem::Invalid,
            ),
            fails(
                &[Text(""), Integer(8192), Text("ế"), Text("left")],
                Problem::Limit,
            ),
        ],
    },
    Recipe {
        id: "text.count",
        version: 1,
        needs: Needs::Nothing,
        limits: &[("needle", Limit::NotEmpty)],
        early: None,
        work: |given| {
            let found = given.text("text")?.matches(given.text("needle")?).count();
            Ok(Answer::Integer(found as i64))
        },
        samples: &[
            gives(&[Text("aaaa"), Text("aa")], Given::Integer(2)),
            gives(&[Text(""), Text("a")], Given::Integer(0)),
            fails(&[Text("a"), Text("")], Problem::Invalid),
        ],
    },
];

const fn gives(inputs: &'static [Argument<'static>], answer: Given) -> Sample {
    Sample {
        inputs,
        gives: Ok(answer),
    }
}

const fn fails(inputs: &'static [Argument<'static>], problem: Problem) -> Sample {
    Sample {
        inputs,
        gives: Err(problem),
    }
}

/// Known before a long text is made.
fn fits(size: Option<usize>) -> Result<(), Problem> {
    match size {
        Some(size) if size <= MAX_BYTES => Ok(()),
        _ => Err(Problem::Limit),
    }
}

/// The part lies inside the text, as far as the inputs are known.
fn substring_fits(given: &Arguments<'_>) -> Result<(), Problem> {
    let text = given.text("text");
    let length = text.map_or(MAX_BYTES, |text| text.chars().count());
    let start = given.count("start").unwrap_or(0);
    let count = given.count("count").unwrap_or(0);
    match start <= length && count <= length - start {
        true => Ok(()),
        false => Err(Problem::Invalid),
    }
}
