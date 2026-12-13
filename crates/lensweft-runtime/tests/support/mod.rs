//! Synthetic host fixture shared by scoped reads and the Studio preview test.
use lensweft_runtime::*;
use lensweft_wait::{Deadline, StopSignal, WaitControl};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File},
    path::PathBuf,
    time::Duration,
};

pub(super) struct Fixture {
    _temp: tempfile::TempDir,
    pub(super) path: PathBuf,
    pub(super) scope: String,
    pub(super) bytes: Vec<u8>,
    pub(super) control: WaitControl,
}

impl Fixture {
    pub(super) fn new(bytes: &[u8]) -> Self {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("Đơn 📑.txt");
        fs::write(&path, bytes).unwrap();
        let path = path.canonicalize().unwrap();
        let scope = path
            .to_str()
            .unwrap()
            .trim_start_matches(r"\\?\")
            .to_owned();
        Self {
            _temp: temp,
            path,
            scope,
            bytes: bytes.to_owned(),
            control: StopSignal::default().control(),
        }
    }
    pub(super) fn doc(&self, action: &str) -> serde_json::Value {
        let mut inputs =
            json!({"path":{"kind":"literal","value":{"type":"FilePath","value":self.scope}}});
        if action != "file.checksum" {
            inputs["encoding"] = json!({"kind":"literal","value":{"type":"Text","value":"utf-8"}});
        }
        let (field, ty) = match action {
            "file.checksum" => ("sha256", "Text"),
            "file.read_text" => ("text", "Text"),
            "csv.read" => {
                inputs["delimiter"] = json!({"kind":"literal","value":{"type":"Text","value":","}});
                ("table", "DataTable")
            }
            _ => unreachable!(),
        };
        json!({
            "schema_version":1,"workflow_id":"demo","name":"Read","revision":7,
            "variables":[{"id":"result","name":"Result","type":ty,"scope":"output"},
                         {"id":"src","name":"Source","type":"FilePath","scope":"input"}],
            "resources":[],"subflows":[],"layout":{"positions":{}},
            "body":[{"id":"read","kind":"action","action":action,"version":1,"inputs":inputs,"outputs":{(field):"result"}}]
        })
    }
    pub(super) fn wire(&self, action: &str) -> Vec<u8> {
        serde_json::to_vec(&self.doc(action)).unwrap()
    }
    pub(super) fn file(&self) -> File {
        File::open(&self.path).unwrap()
    }
    pub(super) fn pin(&self) -> PinnedFile {
        PinnedFile::new(self.file(), self.scope.clone(), &self.bytes).unwrap()
    }
    pub(super) fn key(&self, wire: &[u8]) -> GrantKey {
        GrantKey {
            revision_hash: Sha256::digest(wire).into(),
            profile_id: "test".into(),
            capability: "file.read".into(),
            scope: self.scope.clone(),
            resource_digest: self.pin().resource_digest(),
        }
    }
    pub(super) fn grant(&self, wire: &[u8]) -> ReadGrant {
        ReadGrant::from_authority(self.key(wire), self.pin()).unwrap()
    }
    pub(super) fn request<'a>(&'a self, wire: &'a [u8], grant: &'a ReadGrant) -> ReadRequest<'a> {
        ReadRequest {
            workflow: wire,
            profile_id: "test",
            path_input: None,
            grant: Some(grant),
            deadline: Deadline::after(Duration::from_secs(30)).unwrap(),
            control: &self.control,
        }
    }
}
