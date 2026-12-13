//! Synthetic host for the example and integration tests only.
use lensweft_runtime::{csv, GrantKey, PinnedFile, ReadGrant, ReadRequest};
use lensweft_wait::{Deadline, StopSignal};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, time::Duration};

pub fn read_fixture(bytes: &[u8]) -> csv::DataTable {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("fixture.csv");
    fs::write(&path, bytes).unwrap();
    let path = path.canonicalize().unwrap();
    let scope = path
        .to_str()
        .unwrap()
        .trim_start_matches(r"\\?\")
        .to_owned();
    let pin = PinnedFile::new(fs::File::open(&path).unwrap(), scope.clone(), bytes).unwrap();
    let workflow = serde_json::to_vec(&json!({
        "schema_version": 1, "workflow_id": "demo", "name": "B02", "revision": 1,
        "variables": [{"id":"result","name":"Result","type":"DataTable","scope":"output"}],
        "resources": [], "subflows": [], "layout": {"positions":{}},
        "body": [{
            "id":"read", "kind":"action", "action":"csv.read", "version":1,
            "inputs": {
                "path":{"kind":"literal","value":{"type":"FilePath","value":scope}},
                "encoding":{"kind":"literal","value":{"type":"Text","value":"utf-8"}},
                "delimiter":{"kind":"literal","value":{"type":"Text","value":","}}
            },
            "outputs":{"table":"result"}
        }]
    }))
    .unwrap();
    let key = GrantKey {
        revision_hash: Sha256::digest(&workflow).into(),
        profile_id: "demo".into(),
        capability: "file.read".into(),
        scope,
        resource_digest: pin.resource_digest(),
    };
    let grant = ReadGrant::from_authority(key, pin).unwrap();
    let control = StopSignal::default().control();
    let request = ReadRequest {
        workflow: &workflow,
        profile_id: "demo",
        path_input: None,
        grant: Some(&grant),
        deadline: Deadline::after(Duration::from_secs(30)).unwrap(),
        control: &control,
    };
    let mut slot = None;
    csv::execute(request, &mut slot).unwrap();
    slot.unwrap().value
}
