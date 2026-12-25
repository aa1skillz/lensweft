use super::*;
use lensweft_catalog::{resolve, Choices, Effect, FieldType, Kind, Role};

fn lookup(name: &str) -> Option<(Id, Scalar)> {
    let (id, ty) = match name {
        "Customer" => ("v1", Scalar::Text),
        "Số lượng" => ("v2", Scalar::Integer),
        "Due [day]" => ("v3", Scalar::Date),
        "Paid" => ("v4", Scalar::Boolean),
        "Rows" => ("v5", Scalar::DataTable),
        _ => return None,
    };
    Some((Id::new(id).unwrap(), ty))
}

fn name(id: &Id) -> String {
    let name = match id.as_str() {
        "v1" => "Customer",
        "v2" => "Số lượng",
        "v3" => "Due [day]",
        "v4" => "Paid",
        id => panic!("{id}"),
    };
    name.to_owned()
}

fn read(text: &str) -> Result<Formula, Mistake> {
    Formula::read(text, &lookup)
}

#[test]
fn a_formula_is_written_as_it_was_meant_and_read_back_the_same() {
    use Scalar::{Boolean, Date, Integer, Text};

    for (typed, shown, ty) in [
        ("=upper( [Customer] )", "UPPER([Customer])", Text),
        ("[Số lượng]*2+1", "[Số lượng] * 2 + 1", Integer),
        ("2*([Số lượng]+1)", "2 * ([Số lượng] + 1)", Integer),
        ("10-3-2", "10 - 3 - 2", Integer),
        ("10-(3-2)", "10 - (3 - 2)", Integer),
        ("-(2+3)*-4", "-(2 + 3) * -4", Integer),
        ("- -4", "--4", Integer),
        ("-(4)", "-(4)", Integer),
        ("-9223372036854775808", "-9223372036854775808", Integer),
        (
            r#""Đơn ""gấp"" "&[Customer]&" "&1+2"#,
            r#""Đơn ""gấp"" " & [Customer] & " " & 1 + 2"#,
            Text,
        ),
        // Vietnamese Excel has the semicolon between the values.
        (
            "IF([Số lượng]>=10;\"nhiều\";\"ít\")",
            "IF([Số lượng] >= 10, \"nhiều\", \"ít\")",
            Text,
        ),
        (
            "TEXT(TODAY()+7,\"DD/mm/yyyy\")",
            "TEXT(TODAY() + 7, \"dd/MM/yyyy\")",
            Text,
        ),
        ("[Due [day]]]-TODAY()", "[Due [day]]] - TODAY()", Integer),
        ("[Due [day]]]-30", "[Due [day]]] - 30", Date),
        (
            "and([Paid],not(FALSE),1<2)",
            "AND([Paid], NOT(FALSE), 1 < 2)",
            Boolean,
        ),
        ("min(3)", "MIN(3)", Integer),
    ] {
        let formula = read(typed).unwrap_or_else(|mistake| panic!("{typed}: {mistake:?}"));
        assert_eq!(formula.ty(), ty, "{typed}");
        assert_eq!(formula.write(&name), shown);
        assert_eq!(read(shown).as_ref(), Ok(&formula));
        let saved = formula.setting().unwrap();
        assert_eq!(Formula::from_setting(&saved).as_ref(), Some(&formula));
    }
}

#[test]
fn a_mistake_is_shown_where_it_is() {
    use What::*;

    for (typed, at, what) in [
        ("", 0, Missing),
        ("=1+", 3, Missing),
        ("1 2", 2, Unexpected),
        ("1,5", 1, Unexpected),
        ("1.5", 0, Number),
        ("5%", 0, Number),
        ("99999999999999999999", 0, Number),
        ("6/2", 1, Unexpected),
        ("\"open", 0, Unclosed),
        ("LEN(\"a\"", 0, Unclosed),
        ("(1", 0, Unclosed),
        ("(1]", 2, Unexpected),
        ("[Customer", 0, Unclosed),
        ("1 + [Nobody]", 4, UnknownVariable),
        ("Customer", 0, Unexpected),
        // Its result is another one in Excel.
        ("PROPER([Customer])", 0, UnknownFunction),
        ("MOD(1,2)", 0, UnknownFunction),
        ("LEN(5)", 0, Inputs(Function::Length)),
        ("LEN()", 0, Inputs(Function::Length)),
        ("UPPER(\"a\",\"b\")", 0, Inputs(Function::Upper)),
        ("[Rows]&\"\"", 6, Inputs(Function::Join)),
        // There is no action that compares yes and no.
        ("(1<2)=[Paid]", 5, Inputs(Function::Equal)),
        // A day in a text needs the way to write it.
        ("\"on \"&TODAY()", 5, Inputs(Function::Join)),
        ("TEXT(TODAY(),\"dddd\")", 13, DayPattern),
        ("TEXT(TODAY(),[Customer])", 13, DayPattern),
        // Excel keeps the space.
        ("TEXT(TODAY(),\" dd/MM/yyyy\")", 13, DayPattern),
        ("IF([Paid],1,\"no\")", 0, Inputs(Function::If)),
    ] {
        assert_eq!(read(typed), Err(Mistake { at, what }), "{typed}");
    }
    let deep = |count: usize| format!("{}1{}", "(".repeat(count), ")".repeat(count));
    assert!(read(&deep(MAX_DEPTH - 1)).is_ok());
    assert_eq!(read(&deep(MAX_DEPTH)).unwrap_err().what, TooLong);
    // One tree for each sign: a long row of them is deep as well.
    let deepest = read(&["1"; MAX_DEPTH].join("+")).unwrap();
    let saved = deepest.setting().unwrap();
    assert_eq!(Formula::from_setting(&saved), Some(deepest));
    let long = ["1"; MAX_DEPTH + 1].join("+");
    assert_eq!(read(&long).unwrap_err().what, TooLong);
    let signs = ["1"; MAX_SOURCE / 2].join("+");
    assert_eq!(read(&signs).unwrap_err().what, TooLong);
    let row = ["[Customer]"; 100].join("&");
    assert!(read(&row).unwrap().setting().is_ok());
    let wide = format!("MAX({})", ["1"; MAX_PARTS].join(","));
    assert_eq!(read(&wide).unwrap_err().what, TooLong);
    assert_eq!(read(&"Đ".repeat(MAX_SOURCE)).unwrap_err().what, TooLong);
}

#[test]
fn a_saved_formula_is_taken_only_as_it_is_written_here() {
    let setting = |json: Value| JsonLiteral::from_projected(json!({ "formula": json })).unwrap();
    let call = |function: &str, inputs: Value| {
        setting(json!({"kind": "call", "function": function, "inputs": inputs}))
    };
    let text = json!({"kind": "text", "text": "a"});
    assert!(Formula::from_setting(&call("UPPER", json!([text]))).is_some());
    for wrong in [
        call("upper", json!([text])),
        call(
            "TEXT",
            json!([{"kind": "variable", "id": "d", "type": "Date"}]),
        ),
        call("UPPER", json!([])),
        call("UPPER", json!([{"kind": "integer", "integer": 1}])),
        setting(json!({"kind": "integer", "integer": 1.5})),
        setting(json!({"kind": "variable", "id": "t", "type": "DataTable"})),
        setting(json!({"kind": "text", "text": "a", "more": 1})),
    ] {
        assert_eq!(Formula::from_setting(&wrong), None, "{wrong:?}");
    }
}

#[test]
fn the_variables_are_found_and_can_get_other_ids() {
    let mut formula = read("IF([Paid],[Customer],LOWER([Customer]))").unwrap();
    let ids = |formula: &Formula| {
        let variables = formula.variables().into_iter();
        variables
            .map(|(id, ty)| (id.as_str().to_owned(), ty))
            .collect::<Vec<_>>()
    };
    let text = |id: &str| (id.to_owned(), Scalar::Text);
    let paid = ("v4".to_owned(), Scalar::Boolean);
    assert_eq!(ids(&formula), [paid.clone(), text("v1"), text("v1")]);
    formula.rebind(|id| {
        if id.as_str() == "v1" {
            *id = Id::new("other").unwrap();
        }
    });
    assert_eq!(ids(&formula), [paid, text("other"), text("other")]);
}

/// Every action behind a function is in the catalog with these inputs and this
/// output, and has no effect.
#[test]
fn each_function_stands_on_an_action_of_the_catalog() {
    let types = [Scalar::Text, Scalar::Integer, Scalar::Boolean, Scalar::Date];
    let mut lists = vec![vec![]];
    for length in 0..3 {
        let longer = lists.iter().filter(|list: &&Vec<_>| list.len() == length);
        let longer = longer.flat_map(|list| types.map(|ty| [list.as_slice(), &[ty]].concat()));
        let longer: Vec<_> = longer.collect();
        lists.extend(longer);
    }
    let plain = |ty: &FieldType| match ty {
        FieldType::Text => Scalar::Text,
        FieldType::Integer => Scalar::Integer,
        FieldType::Boolean => Scalar::Boolean,
        FieldType::Date => Scalar::Date,
        other => panic!("{other:?}"),
    };
    for function in Function::ALL {
        let mut worked = false;
        for inputs in &lists {
            let Some(gives) = function.gives(inputs) else {
                continue;
            };
            let folded = matches!(function, F::Least | F::Most);
            if folded && inputs.len() != 2 {
                continue;
            }
            worked = true;
            let Some(work) = function.work(inputs) else {
                let own = [
                    F::Join,
                    F::If,
                    F::And,
                    F::Or,
                    F::Not,
                    F::Trim,
                    F::Left,
                    F::Right,
                    F::Middle,
                    F::MakeDate,
                    F::Weekday,
                ]
                .contains(&function);
                assert!(own || matches!(function, F::DateText(_)), "{function:?}");
                continue;
            };
            let entry = resolve(work.action, Some(work.version)).unwrap();
            let Kind::Action(action) = &entry.kind else {
                panic!("{}", work.action);
            };
            assert!(action.effect == Effect::Pure || function == F::Today);
            let find = |role: Role, wanted: &str| {
                let mut all = action.fields.iter();
                all.find(|one| one.role == role && one.key == wanted)
            };
            assert_eq!(work.inputs.len(), inputs.len(), "{function:?}");
            for (name, given) in work.inputs.iter().zip(inputs) {
                assert_eq!(plain(&find(Role::Input, name).unwrap().ty), *given);
            }
            if let Some((name, value)) = work.setting {
                assert!(match &find(Role::Input, name).unwrap().choices {
                    Choices::Known(known) => known.contains(&value),
                    _ => (name, value) == ("unit", "day"),
                });
            }
            let settings = usize::from(work.setting.is_some());
            let all = action.fields.iter().filter(|one| one.role == Role::Input);
            assert_eq!(all.count(), inputs.len() + settings);
            assert_eq!(plain(&find(Role::Output, work.output).unwrap().ty), gives);
        }
        assert!(worked, "{function:?}");
    }
}

/// A new formula step and its new variable are one edit, and nothing but the two
/// steps that the forms write goes this way.
#[test]
fn a_new_formula_and_its_new_variable_are_one_edit() {
    use crate::{
        workflow::{decode, OpenedWorkflow},
        Bindings, Command, Input, InsertionSlot, PriorTextTarget, Scope, Variable,
    };

    let wire = serde_json::json!({
        "schema_version":1,"workflow_id":"demo","name":"Formula","revision":3,
        "variables":[
            {"id":"v1","name":"Customer","type":"Text","scope":"input"},
            {"id":"v2","name":"Số lượng","type":"Integer","scope":"input"},
            {"id":"v5","name":"Rows","type":"DataTable","scope":"input"},
            {"id":"late","name":"Late","type":"Text","scope":"local"}
        ],
        "resources":[],"subflows":[],"layout":{"positions":{}},"body":[]
    });
    let OpenedWorkflow::Editable(mut draft) = decode(wire.to_string().as_bytes()).unwrap() else {
        panic!("the workflow opens");
    };
    let before = draft.to_bytes().unwrap();
    let id = |name: &str| Id::new(name).unwrap();
    let formula = read("LEFT([Customer], [Số lượng])").unwrap();
    let new = |ty| Variable {
        id: id("short"),
        name: "Short".into(),
        ty,
        scope: Scope::Local,
    };
    let document = draft.editor().document();
    let slot = InsertionSlot {
        workflow: document.id().clone(),
        revision: document.revision(),
        scope: Vec::new(),
        left: None,
        right: None,
    };
    let offered = draft
        .editor()
        .sources_of_step(FORMULA_STEP, PriorTextTarget::Insert(&slot))
        .unwrap();
    // No table, and no variable that nothing made yet.
    assert_eq!(offered, [&id("v1"), &id("v2")]);

    let write = |step, to: &str, variables| Command::WriteStep {
        step,
        workflow: slot.workflow.clone(),
        revision: slot.revision,
        slot: Some(slot.clone()),
        node_id: id("fresh"),
        bindings: Bindings {
            inputs: [(
                "formula".to_owned(),
                Input::Json(formula.setting().unwrap()),
            )]
            .into(),
            outputs: [("value".to_owned(), id(to))].into(),
        },
        variables,
    };
    for refused in [
        write(("var.set", 2), "short", vec![new(Scalar::Text)]),
        write(FORMULA_STEP, "short", vec![new(Scalar::Integer)]),
        write(FORMULA_STEP, "short", vec![new(Scalar::DataTable)]),
        write(FORMULA_STEP, "short", vec![]),
        write(FORMULA_STEP, "v1", vec![]),
    ] {
        assert!(draft.dispatch(refused).is_err());
        assert_eq!(draft.to_bytes().unwrap(), before);
    }
    let depth = draft.editor().undo_depth();
    draft
        .dispatch(write(FORMULA_STEP, "short", vec![new(Scalar::Text)]))
        .unwrap();
    assert_eq!(draft.editor().undo_depth(), depth + 1);
    assert_eq!(draft.editor().document().variables().len(), 5);
    assert!(matches!(
        decode(&draft.to_bytes().unwrap()),
        Ok(OpenedWorkflow::Editable(_))
    ));
}
