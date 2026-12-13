//! Test-only module of the log-trace host. No path is opened.
use super::{check_wait, Refusal};
use lensweft_catalog::{resolve, Effect, FieldType, Kind, Role};
use lensweft_editor::{
    workflow::{decode, OpenedWorkflow},
    Action, Id, Input, Node,
};
use lensweft_wait::{Deadline, WaitControl};
use sha2::{Digest, Sha256};

mod tests;

const PATH: &str = r"C:\fixture\Đơn.txt";
const LIMIT: usize = 4096;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Grant<'a> {
    revision_hash: [u8; 32],
    profile: &'a str,
    capability: &'a str,
    scope: &'a str,
    resource_digest: [u8; 32],
}

// The fixture supplies an opaque identity independently of the bytes.
// This models a replaced resource, even when the content is identical.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Source<'a> {
    identity: u64,
    bytes: &'a [u8],
}

struct Fixture<'a> {
    pinned: Source<'a>,
    verified_local: bool,
    profile: &'a str,
    allowed: Option<Grant<'a>>,
    input: Option<(Id, Input)>,
    bound: Option<(Id, Id, String)>,
}

impl Source<'_> {
    fn digest(self) -> [u8; 32] {
        let mut hash = Sha256::new();
        hash.update(self.identity.to_le_bytes());
        hash.update(self.bytes);
        hash.finalize().into()
    }
}

struct Prepared<'a> {
    slot: &'a mut Option<(Id, Id, String)>,
    result: (Id, Id, String),
    deadline: Deadline,
    control: &'a WaitControl,
}

impl Prepared<'_> {
    fn bind(self) -> Result<(), Refusal> {
        check_wait(self.deadline, self.control)?;
        *self.slot = Some(self.result);
        Ok(())
    }
}

impl Fixture<'_> {
    fn prepare<'a>(
        &'a mut self,
        wire: &[u8],
        observed: Source<'_>,
        deadline: Deadline,
        control: &'a WaitControl,
    ) -> Result<Prepared<'a>, Refusal> {
        let poll = || check_wait(deadline, control);
        poll()?;
        if self.bound.is_some() {
            return Err(Refusal::Full);
        }
        let Ok(OpenedWorkflow::Editable(draft)) = decode(wire) else {
            return Err(Refusal::InvalidInput);
        };
        let [Node::Action {
            id,
            action: step @ Action::Catalog(node),
        }] = draft.editor().document().body()
        else {
            return Err(Refusal::Unsupported);
        };
        let entry = resolve(step.id(), Some(step.version())).map_err(|_| Refusal::Unsupported)?;
        let Kind::Action(action) = &entry.kind else {
            return Err(Refusal::Unsupported);
        };
        if action.effect != Effect::Read || action.capabilities != ["file.read"] {
            return Err(Refusal::Capability);
        }
        let fields = action
            .fields
            .iter()
            .map(|f| (f.key, &f.role, &f.ty, f.required));
        let path = ("path", &Role::Input, &FieldType::FilePath, true);
        let bindings = node.bindings();
        let output = match (entry.id, action.version) {
            ("file.checksum", 1)
                if fields
                    .clone()
                    .eq([path, ("sha256", &Role::Output, &FieldType::Text, true)]) =>
            {
                "sha256"
            }
            ("file.read_text", 1)
                if fields.clone().eq([
                    path,
                    ("encoding", &Role::Input, &FieldType::Text, false),
                    ("text", &Role::Output, &FieldType::Text, true),
                ]) =>
            {
                if !matches!(bindings.inputs.get("encoding"), Some(Input::Text(s)) if s == "utf-8")
                {
                    return Err(Refusal::Unsupported);
                }
                "text"
            }
            _ => return Err(Refusal::Unsupported),
        };
        let destination = bindings.outputs.get(output).ok_or(Refusal::InvalidInput)?;
        let path = match (bindings.inputs.get("path"), &self.input) {
            (Some(Input::FilePath(path)), None) => path,
            (Some(Input::Variable(key)), Some((source, Input::FilePath(path))))
                if key == source =>
            {
                path
            }
            _ => return Err(Refusal::InvalidInput),
        };
        if path != PATH || !self.verified_local || self.profile.is_empty() {
            return Err(Refusal::Capability);
        }
        if self.pinned.bytes.len().max(observed.bytes.len()) > LIMIT {
            return Err(Refusal::InvalidInput);
        }
        let required = Grant {
            revision_hash: Sha256::digest(wire).into(),
            profile: self.profile,
            capability: "file.read",
            scope: PATH,
            resource_digest: self.pinned.digest(),
        };
        if self.allowed != Some(required) || observed != self.pinned {
            return Err(Refusal::Capability);
        }
        poll()?;
        let value = if output == "sha256" {
            let mut hash = Sha256::new();
            for chunk in observed.bytes.chunks(256) {
                poll()?;
                hash.update(chunk);
            }
            format!("{:x}", hash.finalize())
        } else {
            std::str::from_utf8(observed.bytes)
                .map_err(|_| Refusal::InvalidInput)?
                .to_owned()
        };
        Ok(Prepared {
            slot: &mut self.bound,
            result: (id.clone(), destination.clone(), value),
            deadline,
            control,
        })
    }
}
