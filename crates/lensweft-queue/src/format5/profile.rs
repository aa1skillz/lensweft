//! Format 5 configuration: the qualified production profile and the deployment paths.
//!
//! Every Format 5 behaviour switch was a process environment variable (`F4D_*`) in the
//! test lab. A production build never reads the environment for them. It answers each
//! name from [`PRODUCTION`], the strict-only line qualified for F4 (D23 incremental
//! admission observation, D35 authenticated checkpoint fence with a mandatory freshness
//! witness, D30 key archive with key audit v2, R7 compressed sealed images, R7 five
//! percent live-WAL bound, R6 one-read relational pipeline and parallel strict hash, R4
//! lineage binding and write-ahead anchor intent), and the two deployment paths from
//! [`install_deployment`]. A name not in the table reads as unset, which is the
//! reference behaviour of that switch.
//!
//! The `format5-lab-env` feature (tests and the qualification harness only) reads the
//! process environment instead, so the regression suites can run every reference
//! profile. With `F4D_PROFILE=production` in that environment, a switch the environment
//! leaves unset reads its [`PRODUCTION`] value, so the suites and the qualification run
//! the production table itself rather than a copy of it (`tests/format5_profile.rs`).

use super::DError;
use std::ffi::OsString;
use std::path::PathBuf;
use std::sync::OnceLock;

/// The qualified production profile. Thread counts are fixed at 4 (deployment
/// requirement D26: at least four CPUs available to an epoch start).
pub const PRODUCTION: &[(&str, &str)] = &[
    ("F4D_JOURNAL", "wal"),
    ("F4D_AUTOVACUUM", "incremental"),
    ("F4D_PAGE_SIZE", "2048"),
    ("F4D_LINEAGE", "1"),
    ("F4D_ANCHOR_INTENT", "1"),
    ("F4D_CKPT_FENCE", "1"),
    ("F4D_FENCE_AUTH", "1"),
    ("F4D_FENCE_WITNESS_REQUIRED", "1"),
    ("F4D_WAL_BOUND_PCT", "5"),
    ("F4D_SEG_ZSTD", "9"),
    ("F4D_KEY_ARCHIVE", "1"),
    ("F4D_KEY_AUDIT", "v2"),
    ("F4D_OBS", "inc"),
    ("F4D_EPOCH_PIPE", "1"),
    ("F4D_REL", "v2"),
    ("F4D_REL_THREADS", "4"),
    ("F4D_HASH_THREADS", "4"),
    ("F4D_SQLITE_MEMSTATUS", "0"),
];

/// Where the fence key and the freshness witness live. Both must be outside the queue
/// directory (a copy of the queue directory must not carry its own authority).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Deployment {
    /// At least 32 bytes of secret key material, readable by the coordinator only.
    pub fence_key_file: PathBuf,
    /// The directory of the freshness witnesses (D35), written by the coordinator: one
    /// witness file per store, named from the store directory's canonical path.
    pub fence_witness_dir: PathBuf,
}

static DEPLOYMENT: OnceLock<Deployment> = OnceLock::new();

/// Install the deployment paths once per process, before the first Format 5 store is
/// created or opened. A second call with the same paths is accepted; different paths
/// are refused (a process serves one deployment).
pub fn install_deployment(d: Deployment) -> Result<(), DError> {
    for (what, p) in [
        ("fence key", &d.fence_key_file),
        ("witness directory", &d.fence_witness_dir),
    ] {
        if !p.is_absolute() {
            return Err(DError::Attestation(format!("{what} path must be absolute")));
        }
    }
    let got = DEPLOYMENT.get_or_init(|| d.clone());
    if *got != d {
        return Err(DError::Attestation(
            "a different Format 5 deployment is already installed".into(),
        ));
    }
    Ok(())
}

/// The installed deployment, if any.
pub fn deployment() -> Option<&'static Deployment> {
    DEPLOYMENT.get()
}

/// Whether this build reads the lab environment (feature `format5-lab-env`).
pub const LAB_ENV: bool = cfg!(feature = "format5-lab-env");

fn production(name: &str) -> Option<OsString> {
    match name {
        "F4D_FENCE_KEY_FILE" => deployment().map(|d| d.fence_key_file.clone().into_os_string()),
        "F4D_FENCE_WITNESS_DIR" => {
            deployment().map(|d| d.fence_witness_dir.clone().into_os_string())
        }
        _ => PRODUCTION
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| OsString::from(v)),
    }
}

/// Lab environment only: `F4D_PROFILE=production` fills unset switches from the table.
fn lab_production() -> bool {
    LAB_ENV && std::env::var("F4D_PROFILE").as_deref() == Ok("production")
}

/// `std::env::var` for a Format 5 switch name.
pub(crate) fn var(name: &str) -> Result<String, std::env::VarError> {
    if LAB_ENV {
        return match std::env::var(name) {
            Err(std::env::VarError::NotPresent) if lab_production() => production_value(name)
                .map(str::to_owned)
                .ok_or(std::env::VarError::NotPresent),
            other => other,
        };
    }
    match production(name) {
        Some(v) => v.into_string().map_err(std::env::VarError::NotUnicode),
        None => Err(std::env::VarError::NotPresent),
    }
}

/// `std::env::var_os` for a Format 5 switch name.
pub(crate) fn var_os(name: &str) -> Option<OsString> {
    if LAB_ENV {
        return std::env::var_os(name).or_else(|| {
            lab_production()
                .then(|| production_value(name).map(OsString::from))
                .flatten()
        });
    }
    production(name)
}

/// True when the named switch reads exactly `value`.
pub(crate) fn is(name: &str, value: &str) -> bool {
    var(name).as_deref() == Ok(value)
}

/// The value a switch has in this build under the current profile (None: unset). For
/// harnesses and reports; the store reads switches through the crate-private readers.
pub fn effective(name: &str) -> Option<String> {
    var(name).ok()
}

/// The value the production profile gives a switch (None: unset).
pub fn production_value(name: &str) -> Option<&'static str> {
    PRODUCTION.iter().find(|(k, _)| *k == name).map(|(_, v)| *v)
}
