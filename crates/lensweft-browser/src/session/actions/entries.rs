use super::*;

const LIMIT: usize = 16384;

fn encode(out: &mut Vec<u8>, text: &[u8]) -> Result<()> {
    const HEX: &[u8] = b"0123456789ABCDEF";
    for (i, &b) in text.iter().enumerate() {
        if out.len() + 6 > LIMIT {
            return Err(Error::Limit);
        }
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => out.push(b),
            b' ' => out.push(b'+'),
            b'\r' => out.extend_from_slice(b"%0D%0A"),
            b'\n' if i > 0 && text[i - 1] == b'\r' => {}
            b'\n' => out.extend_from_slice(b"%0D%0A"),
            _ => out.extend_from_slice(&[b'%', HEX[(b >> 4) as usize], HEX[(b & 15) as usize]]),
        }
    }
    Ok(())
}

// The Fetch gate compares the paused body byte for byte with this packet.
pub(super) fn check_save(button: &Value, body: &Packet, form: &SaveForm) -> Result<()> {
    let (fields, submit) = form;
    if attr(button, "name") != Some(submit) {
        return Err(Error::WrongControl);
    }
    for (name, value) in fields {
        let mut key = Vec::new();
        encode(&mut key, name.as_bytes())?;
        let mut expected = Vec::new();
        encode(&mut expected, value.as_bytes())?;
        let mut matches = body.0.split(|b| *b == b'&').filter_map(|pair| {
            let idx = pair.iter().position(|b| *b == b'=')?;
            (pair[..idx] == key).then_some(&pair[idx + 1..])
        });
        if matches.next() != Some(expected.as_slice()) || matches.next().is_some() {
            return Err(Error::WrongControl);
        }
    }
    Ok(())
}

pub(super) fn validate(n: &Value) -> Result<()> {
    if ["form", "dirname", "contenteditable"]
        .iter()
        .any(|a| attr(n, a).is_some())
    {
        return Err(Error::WrongControl);
    }
    for c in children(n)? {
        validate(c)?
    }
    Ok(())
}

struct Entries<'a> {
    snapshot: &'a Value,
    edits: &'a std::collections::BTreeMap<u64, String>,
    remaining_edits: std::collections::BTreeSet<u64>,
    button: u64,
    password: Option<(u64, &'a Secret)>,
    out: Packet,
}
impl Entries<'_> {
    fn walk(&mut self, n: &Value) -> Result<()> {
        let tag = identifier(&n["nodeName"])?;
        if matches!(tag, "#text" | "#comment") {
            return Ok(());
        }
        if matches!(
            tag,
            "FORM" | "LABEL" | "DIV" | "SPAN" | "P" | "BR" | "A" | "IMG" | "SCRIPT"
        ) {
            for c in children(n)? {
                self.walk(c)?
            }
            return Ok(());
        }
        let id = positive(&n["backendNodeId"])?;
        let kind = attr(n, "type").unwrap_or(if tag == "BUTTON" { "submit" } else { "text" });
        if attr(n, "disabled").is_some() {
            return Err(Error::WrongControl);
        }
        let value = match (tag, kind) {
            ("BUTTON" | "INPUT", "submit") if id != self.button => return Ok(()),
            ("BUTTON" | "INPUT", "submit") => attr(n, "value").unwrap_or("").as_bytes(),
            ("INPUT", "password") => {
                let (expected, secret) = self.password.take().ok_or(Error::WrongControl)?;
                if expected != id {
                    return Err(Error::Changed);
                }
                &secret.0
            }
            ("INPUT", "hidden") => attr(n, "value").unwrap_or("").as_bytes(),
            ("INPUT", "text" | "search" | "email") | ("TEXTAREA", _) => {
                live_value(self.snapshot, n)?.as_bytes()
            }
            ("SELECT", _) if attr(n, "multiple").is_none() => {
                let nodes = &one(&self.snapshot["documents"])?["nodes"];
                let mut selected = None;
                for o in children(n)? {
                    if o["nodeName"] != "OPTION" || attr(o, "disabled").is_some() {
                        return Err(Error::WrongControl);
                    }
                    let i = index(&nodes["backendNodeId"], positive(&o["backendNodeId"])?)?;
                    if index(&nodes["optionSelected"]["index"], i as u64).is_ok() {
                        if selected.is_some() {
                            return Err(Error::Changed);
                        }
                        selected = attr(o, "value");
                    }
                }
                selected.ok_or(Error::WrongControl)?.as_bytes()
            }
            _ => return Err(Error::WrongControl),
        };
        if self.edits.get(&id).is_some_and(|v| v.as_bytes() != value) {
            return Err(Error::Changed);
        }
        let name = attr(n, "name").unwrap_or("");
        if name.eq_ignore_ascii_case("_charset_") {
            return Err(Error::WrongControl);
        }
        if name.is_empty() {
            return if kind == "submit" {
                Ok(())
            } else {
                Err(Error::WrongControl)
            };
        }
        if !self.out.0.is_empty() {
            self.out.0.push(b'&')
        }
        encode(&mut self.out.0, name.as_bytes())?;
        self.out.0.push(b'=');
        encode(&mut self.out.0, value)?;
        self.remaining_edits.remove(&id);
        Ok(())
    }
}

impl Session {
    pub(super) fn entries(
        &mut self,
        button: &Value,
        password: Option<(u64, &Secret)>,
        end: Instant,
    ) -> Result<Packet> {
        let snapshot = self.call(
            "DOMSnapshot.captureSnapshot",
            json!({"computedStyles":[]}),
            end,
        )?;
        let form = self.form.as_ref().ok_or(Error::WrongControl)?;
        if attr(form, "enctype").unwrap_or("application/x-www-form-urlencoded")
            != "application/x-www-form-urlencoded"
        {
            return Err(Error::WrongControl);
        }
        let mut entries = Entries {
            snapshot: &snapshot,
            edits: &self.edits,
            remaining_edits: self.edits.keys().copied().collect(),
            button: positive(&button["backendNodeId"])?,
            password,
            out: Packet(Vec::with_capacity(LIMIT)),
        };
        entries.walk(form)?;
        if entries.password.is_some() || !entries.remaining_edits.is_empty() {
            return Err(Error::Changed);
        }
        Ok(entries.out)
    }
}

#[test]
fn encoding_and_external_controls() {
    let mut bytes = vec![];
    encode(&mut bytes, "a +\r\nb\né".as_bytes()).unwrap();
    assert!(bytes == b"a+%2B%0D%0Ab%0D%0A%C3%A9");
    assert_eq!(
        validate(&json!({"attributes":["form","x"]})),
        Err(Error::WrongControl)
    );
}

#[test]
fn another_field_cannot_substitute_for_the_order() {
    let button = json!({"attributes":["name","modify"]});
    let form = (
        [("id".into(), "7".into()), ("category".into(), "7".into())].into(),
        "modify".into(),
    );
    let wrong = Packet(b"id=8&category=7&modify=yes".to_vec());
    assert_eq!(check_save(&button, &wrong, &form), Err(Error::WrongControl));
    let right = Packet(b"id=7&category=7&modify=yes".to_vec());
    assert_eq!(check_save(&button, &right, &form), Ok(()));
}
