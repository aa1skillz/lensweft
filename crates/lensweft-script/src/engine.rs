//! The worker's side: one script, then the process ends.
use crate::{Cell, Data, Kind, Problem, Said, Script, Table};
use crate::{MAX_DATA_BYTES, MAX_LOGS, MAX_LOG_CHARS, MAX_MEMORY, MAX_WHOLE};
use rquickjs::{
    context::EvalOptions, function::Rest, prelude::Func, Array, Context, Ctx, Error, Function,
    Object, Promise, Runtime, Value,
};
use std::{
    cell::Cell as Slot,
    io::{BufRead, Read, Write},
    process::exit,
    sync::{
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc, Arc,
    },
    time::Instant,
};

pub(crate) const WORKER: &str = "--lensweft-script-worker";
const FILE: &str = "script.js";
const JS_STACK: usize = 512 * 1024;
const THREAD_STACK: usize = 8 * 1024 * 1024;

/// Does the work of the worker and ends the process, if this process was started
/// as one. Call it first in `main`.
pub fn worker_if_asked() {
    if std::env::args_os().nth(1).is_some_and(|arg| arg == WORKER) {
        work();
        exit(0);
    }
}

fn say(said: &Said) {
    let mut line = serde_json::to_vec(said).unwrap_or_default();
    line.push(b'\n');
    let mut out = std::io::stdout().lock();
    if out.write_all(&line).and_then(|()| out.flush()).is_err() {
        exit(1); // Nobody listens.
    }
}

fn work() {
    let (send, script) = mpsc::channel();
    std::thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        let mut line = Vec::new();
        let most = 2 * MAX_DATA_BYTES as u64;
        let read = (&mut input).take(most).read_until(b'\n', &mut line);
        if read.is_err() || send.send(line).is_err() {
            exit(1);
        }
        // The app holds this open. Its end is the end of the app or of its wait.
        let _ = std::io::copy(&mut input, &mut std::io::sink());
        exit(1);
    });
    let Some(script) = script
        .recv()
        .ok()
        .and_then(|line| serde_json::from_slice::<Script>(&line).ok())
    else {
        exit(1);
    };
    let done = std::thread::Builder::new()
        .stack_size(THREAD_STACK)
        .spawn(move || say(&Said::End(evaluate(&script))))
        .map(|thread| thread.join());
    if !matches!(done, Ok(Ok(()))) {
        exit(1);
    }
}

fn evaluate(script: &Script) -> Result<Vec<Data>, Problem> {
    let late = Arc::new(AtomicBool::new(false));
    let start = || {
        let runtime = Runtime::new()?;
        let context = Context::full(&runtime)?;
        Ok::<_, Error>((runtime, context))
    };
    let (runtime, context) = start().map_err(|_| Problem::Broken)?;
    runtime.set_memory_limit(MAX_MEMORY);
    runtime.set_max_stack_size(JS_STACK);
    let end = Instant::now() + script.time;
    let flag = late.clone();
    runtime.set_interrupt_handler(Some(Box::new(move || {
        let over = Instant::now() >= end;
        flag.fetch_or(over, Relaxed);
        over
    })));
    let outcome = context.with(|ctx| run(&ctx, script));
    if late.load(Relaxed) {
        return Err(Problem::TimeLimit);
    }
    outcome
}

fn run(ctx: &Ctx<'_>, script: &Script) -> Result<Vec<Data>, Problem> {
    let threw = |error| problem(ctx, error, false);
    add_console(ctx).map_err(threw)?;
    let input = Object::new(ctx.clone()).map_err(threw)?;
    for (name, data) in &script.inputs {
        let value = give(ctx, data).map_err(threw)?;
        input
            .prop(
                name.as_str(),
                rquickjs::object::Property::from(value)
                    .enumerable()
                    .writable(),
            )
            .map_err(threw)?;
    }
    // The first line of the person's code is line 2 here. See `problem`.
    let code = format!("(async function (input) {{\n{}\n}})", script.code);
    let mut options = EvalOptions::default();
    options.strict = true;
    options.filename = Some(FILE.into());
    let main: Function = ctx
        .eval_with_options(code, options)
        .map_err(|error| problem(ctx, error, true))?;
    let promise: Promise = main.call((input,)).map_err(threw)?;
    let given: Value = promise.finish().map_err(|error| match error {
        Error::WouldBlock => Problem::NeverEnds,
        error => threw(error),
    })?;
    take_results(ctx, given, &script.results)
}

/// The names of `console` that write to the log of the run.
fn add_console(ctx: &Ctx<'_>) -> rquickjs::Result<()> {
    let console = Object::new(ctx.clone())?;
    let lines = std::rc::Rc::new(Slot::new(0_usize));
    for name in ["log", "info", "warn", "error", "debug"] {
        let lines = lines.clone();
        let log = writer(move |ctx, parts| {
            let count = lines.get();
            if count > MAX_LOGS {
                return Ok(());
            }
            lines.set(count + 1);
            if count == MAX_LOGS {
                say(&Said::LogsCut);
                return Ok(());
            }
            let mut line = String::new();
            for part in parts.0 {
                if !line.is_empty() {
                    line.push(' ');
                }
                line.push_str(&shown(&ctx, part)?);
                // What is held here is outside the memory limit of the script.
                if line.len() > 4 * MAX_LOG_CHARS {
                    break;
                }
            }
            if let Some((at, _)) = line.char_indices().nth(MAX_LOG_CHARS) {
                line.truncate(at);
                say(&Said::LogsCut);
            }
            say(&Said::Log(line));
            Ok(())
        });
        console.set(name, Func::from(log))?;
    }
    ctx.globals().set("console", console)
}

/// Ties the values of a call to its context, which a closure alone does not.
fn writer<F>(write: F) -> F
where
    F: for<'js> Fn(Ctx<'js>, Rest<Value<'js>>) -> rquickjs::Result<()>,
{
    write
}

/// A value as `console` shows it: text as it is, other data as JSON.
fn shown<'js>(ctx: &Ctx<'js>, value: Value<'js>) -> rquickjs::Result<String> {
    if value.is_object() && !value.is_function() && !value.is_error() {
        if let Some(text) = ctx.json_stringify(value.clone())? {
            return text.to_string_lossy();
        }
    }
    as_text(ctx, value)
}

/// What `String(value)` gives. Only to show it: half a character becomes a mark.
fn as_text<'js>(ctx: &Ctx<'js>, value: Value<'js>) -> rquickjs::Result<String> {
    if let Some(text) = value.as_string() {
        return text.to_string_lossy();
    }
    let string: Function = ctx.globals().get("String")?;
    let text: rquickjs::String = string.call((value,))?;
    text.to_string_lossy()
}

fn give<'js>(ctx: &Ctx<'js>, data: &Data) -> rquickjs::Result<Value<'js>> {
    use rquickjs::IntoJs;
    match data {
        Data::Text(text) | Data::Date(text) => text.as_str().into_js(ctx),
        // `Runner` lets only exact ones through.
        Data::Whole(number) => (*number as f64).into_js(ctx),
        Data::YesNo(value) => value.into_js(ctx),
        Data::Json(text) => ctx.json_parse(text.as_str()),
        Data::List(parts) => {
            let list = Array::new(ctx.clone())?;
            for (at, part) in parts.iter().enumerate() {
                list.set(at, part.as_str())?;
            }
            Ok(list.into_value())
        }
        Data::Table(table) => {
            let rows = Array::new(ctx.clone())?;
            let names: Vec<_> = table
                .columns
                .iter()
                .map(|name| rquickjs::Atom::from_str(ctx.clone(), name))
                .collect::<Result<_, _>>()?;
            for (at, cells) in table.rows.iter().enumerate() {
                let row = Object::new(ctx.clone())?;
                for (name, cell) in names.iter().zip(cells) {
                    let cell = match cell {
                        Cell::Text(text) => text.as_str().into_js(ctx),
                        Cell::Whole(number) => (*number as f64).into_js(ctx),
                        Cell::YesNo(value) => value.into_js(ctx),
                    }?;
                    // Also a column named `__proto__` is only a column.
                    let cell = rquickjs::object::Property::from(cell);
                    row.prop(name.clone(), cell.enumerable().writable().configurable())?;
                }
                rows.set(at, row)?;
            }
            Ok(rows.into_value())
        }
    }
}

fn take_results<'js>(
    ctx: &Ctx<'js>,
    given: Value<'js>,
    results: &[(String, Kind)],
) -> Result<Vec<Data>, Problem> {
    let given = match given.into_object() {
        Some(given) if !given.is_array() && !given.is_function() => given,
        // Nothing to give is no mistake when nothing is asked for.
        None if results.is_empty() => return Ok(Vec::new()),
        _ => return Err(Problem::NoResults),
    };
    let threw = |error| problem(ctx, error, false);
    for name in given.keys::<String>() {
        let name = name.map_err(threw)?;
        if !results.iter().any(|(known, _)| *known == name) {
            let value = given.get::<_, Value>(name.as_str()).map_err(threw)?;
            let kind = fitting(ctx, &value).map_err(threw)?;
            return Err(Problem::UnknownResult { name, kind });
        }
    }
    let mut left = MAX_DATA_BYTES;
    results
        .iter()
        .map(|(name, kind)| {
            let value: Value = given.get(name.as_str()).map_err(threw)?;
            if value.is_undefined() {
                return Err(Problem::MissingResult(name.clone()));
            }
            take(ctx, name, *kind, value, &mut left)
        })
        .collect()
}

/// Takes the size of this text, with a little for its place, from what is left.
fn charge(left: &mut usize, bytes: usize) -> Result<(), Problem> {
    *left = left.checked_sub(bytes + 8).ok_or(Problem::TooMuchData)?;
    Ok(())
}

fn take<'js>(
    ctx: &Ctx<'js>,
    name: &str,
    kind: Kind,
    value: Value<'js>,
    left: &mut usize,
) -> Result<Data, Problem> {
    let threw = |error| problem(ctx, error, false);
    let wrong = || Problem::WrongKind(name.into());
    let data = match kind {
        Kind::Text => {
            let text = value.as_string().ok_or_else(wrong)?;
            let text = text.to_string().map_err(threw)?;
            charge(left, text.len())?;
            Data::Text(text)
        }
        Kind::YesNo => Data::YesNo(value.as_bool().ok_or_else(wrong)?),
        Kind::Whole => {
            let number = value.as_number().ok_or_else(wrong)?;
            if number.fract() == 0.0 && number.abs() > MAX_WHOLE as f64 {
                return Err(Problem::InexactNumber(name.into()));
            }
            Data::Whole(whole(number).ok_or_else(wrong)?)
        }
        Kind::Date => {
            let text = day(ctx, &value).map_err(threw)?.ok_or_else(wrong)?;
            Data::Date(text)
        }
        Kind::List => {
            let list = value.into_array().ok_or_else(wrong)?;
            let mut parts = Vec::new();
            for part in list.iter::<Value>() {
                let part = part.map_err(threw)?;
                let part = part.as_string().ok_or_else(wrong)?;
                let part = part.to_string().map_err(threw)?;
                charge(left, part.len())?;
                parts.push(part);
            }
            Data::List(parts)
        }
        Kind::Table => {
            let rows = value.into_array().ok_or_else(wrong)?;
            Data::Table(take_table(ctx, name, &rows, left)?)
        }
        Kind::Json => {
            let text = ctx.json_stringify(value).map_err(threw)?;
            let text = text.ok_or_else(wrong)?.to_string().map_err(threw)?;
            charge(left, text.len())?;
            Data::Json(text)
        }
    };
    Ok(data)
}

fn whole(number: f64) -> Option<i64> {
    (number.fract() == 0.0 && number.abs() <= MAX_WHOLE as f64).then_some(number as i64)
}

/// `2027-08-02`, from this text or from a `Date` at midnight UTC.
/// The kind that a person most likely wants for a value without a declared one.
fn fitting<'js>(ctx: &Ctx<'js>, value: &Value<'js>) -> rquickjs::Result<Option<Kind>> {
    if value.is_undefined() || value.is_null() || value.is_function() {
        return Ok(None);
    }
    if value.is_bool() {
        return Ok(Some(Kind::YesNo));
    }
    if let Some(number) = value.as_number() {
        return Ok(Some(match number.fract() == 0.0 {
            true => Kind::Whole,
            false => Kind::Text,
        }));
    }
    if value.is_string() {
        return Ok(Some(Kind::Text));
    }
    if date_text(ctx, value)?.is_some() {
        return Ok(Some(Kind::Date));
    }
    let Some(items) = value.as_array() else {
        return Ok(Some(Kind::Json));
    };
    let Some(first) = items.iter::<Value>().next().transpose()? else {
        return Ok(Some(Kind::Table)); // No rows is the usual reason.
    };
    Ok(Some(match first.is_string() {
        true => Kind::List,
        false if first.is_object() && !first.is_array() => Kind::Table,
        false => Kind::Json,
    }))
}

fn day<'js>(ctx: &Ctx<'js>, value: &Value<'js>) -> rquickjs::Result<Option<String>> {
    let text = match date_text(ctx, value)? {
        Some(text) => text,
        None => match value.as_string() {
            Some(text) => text.to_string()?,
            None => return Ok(None),
        },
    };
    let shape = text.len() == 10
        && text.bytes().enumerate().all(|(at, byte)| match at {
            4 | 7 => byte == b'-',
            _ => byte.is_ascii_digit(),
        });
    Ok(shape.then_some(text))
}

/// The text of a `Date`: only the day when it is midnight UTC.
fn date_text<'js>(ctx: &Ctx<'js>, value: &Value<'js>) -> rquickjs::Result<Option<String>> {
    let Some(object) = value.as_object() else {
        return Ok(None);
    };
    let date: Object = ctx.globals().get("Date")?;
    if !object.is_instance_of(&date) {
        return Ok(None);
    }
    let format: Function = object.get("toISOString")?;
    let text: String = format.call((rquickjs::prelude::This(object.clone()),))?;
    let only_day = text.strip_suffix("T00:00:00.000Z").map(str::to_owned);
    Ok(Some(only_day.unwrap_or(text)))
}

/// The columns are the names in the rows, in the order in which they first come.
fn take_table<'js>(
    ctx: &Ctx<'js>,
    result: &str,
    given: &Array<'js>,
    left: &mut usize,
) -> Result<Table, Problem> {
    let threw = |error| problem(ctx, error, false);
    let mut columns: Vec<String> = Vec::new();
    let mut places = std::collections::HashMap::new();
    let mut rows = Vec::new();
    for (at, row) in given.iter::<Value>().enumerate() {
        let wrong = |column: &str| Problem::WrongCell {
            result: result.into(),
            row: at + 1,
            column: column.into(),
        };
        let row = row.map_err(threw)?;
        let row = match row.as_object() {
            Some(row) if !row.is_array() && !row.is_function() => row,
            _ => return Err(wrong("")),
        };
        let mut cells = vec![Cell::Text(String::new()); columns.len()];
        for entry in row.props::<String, Value>() {
            let (name, value) = entry.map_err(threw)?;
            let cell = take_cell(ctx, value).map_err(threw)?;
            let cell = cell.ok_or_else(|| wrong(&name))?;
            // One long text can be in every cell, so each copy counts at once.
            if let Cell::Text(text) = &cell {
                charge(left, text.len())?;
            }
            if !places.contains_key(&name) {
                charge(left, 2 * name.len())?;
            }
            let place = *places.entry(name).or_insert_with_key(|name| {
                columns.push(name.clone());
                columns.len() - 1
            });
            if cells.len() <= place {
                cells.resize(place + 1, Cell::Text(String::new()));
            }
            cells[place] = cell;
        }
        // Also the empty cells that this row gets below.
        charge(left, 16 * columns.len())?;
        rows.push(cells);
    }
    for cells in &mut rows {
        charge(left, 16 * (columns.len() - cells.len()))?;
        cells.resize(columns.len(), Cell::Text(String::new()));
    }
    Ok(Table { columns, rows })
}

/// Nothing is an empty cell; a number with a fraction is its text.
fn take_cell<'js>(ctx: &Ctx<'js>, value: Value<'js>) -> rquickjs::Result<Option<Cell>> {
    if value.is_null() || value.is_undefined() {
        return Ok(Some(Cell::Text(String::new())));
    }
    if let Some(value) = value.as_bool() {
        return Ok(Some(Cell::YesNo(value)));
    }
    if let Some(number) = value.as_number() {
        if let Some(number) = whole(number) {
            return Ok(Some(Cell::Whole(number)));
        }
        if !number.is_finite() {
            return Ok(None);
        }
        return as_text(ctx, value).map(|text| Some(Cell::Text(text)));
    }
    if let Some(text) = value.as_string() {
        return text.to_string().map(|text| Some(Cell::Text(text)));
    }
    Ok(date_text(ctx, &value)?.map(Cell::Text))
}

fn problem(ctx: &Ctx<'_>, error: Error, reading: bool) -> Problem {
    match error {
        Error::Exception => {}
        Error::Utf8(_) => return Problem::HalfCharacter,
        _ => return Problem::Broken,
    }
    let thrown = ctx.catch();
    let (mut message, mut line) = (String::new(), None);
    if let Some(exception) = thrown.as_exception() {
        message = exception.message().unwrap_or_default();
        line = exception.stack().as_deref().and_then(line_in);
        if message == "out of memory" {
            return Problem::MemoryLimit;
        }
        if let Ok(Some(name)) = exception.as_object().get::<_, Option<String>>("name") {
            message = format!("{name}: {message}");
        }
    } else if let Ok(text) = as_text(ctx, thrown) {
        message = text;
    }
    let _ = ctx.catch(); // Of the text above, if any.
    if let Some((at, _)) = message.char_indices().nth(MAX_LOG_CHARS) {
        message.truncate(at);
    }
    if reading {
        Problem::Syntax { message, line }
    } else {
        Problem::Threw { message, line }
    }
}

/// The line of the person's own code that the first place in this stack names.
fn line_in(stack: &str) -> Option<u32> {
    let place = stack.split(FILE).nth(1)?.strip_prefix(':')?;
    let digits = place.split(|c: char| !c.is_ascii_digit()).next()?;
    digits
        .parse::<u32>()
        .ok()?
        .checked_sub(1)
        .filter(|&line| line > 0)
}
