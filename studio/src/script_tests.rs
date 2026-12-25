use std::time::Duration;

use lensweft_script::{Data, Kind, Problem, Script};

use crate::catalog::Locale;

#[test]
fn the_program_runs_a_script_in_its_own_process_and_names_the_line_of_an_error() {
    let run = |code: &str| {
        let script = Script {
            code: code.into(),
            inputs: vec![("n".into(), Data::Whole(2))],
            results: vec![("x".into(), Kind::Whole)],
            time: Duration::from_secs(10),
        };
        super::runner().unwrap().run(&script, || false).outcome
    };
    assert_eq!(run("return { x: input.n * 21 }"), Ok(vec![Data::Whole(42)]));
    let problem = run("\nthrow new Error('no order')").unwrap_err();
    assert_eq!(super::words(&problem, Locale::En), "Line 2: no order");
    assert_eq!(super::words(&problem, Locale::Vi), "Dòng 2: no order");
    let problem = run("return { x: 1, y: 'a' }").unwrap_err();
    let kind = Some(Kind::Text);
    let name = "y".into();
    assert_eq!(problem, Problem::UnknownResult { name, kind });
}
