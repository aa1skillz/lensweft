use super::*;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use windows_sys::{
    core::w,
    Win32::{
        Security::{Cryptography::*, WinTrust::*},
        Storage::FileSystem::*,
        System::{Registry::*, RestartManager::*},
    },
};

fn policy(v: &Vendor, mut query: impl FnMut(HKEY, *const u16, u32) -> u32) -> Result<()> {
    let key = match v {
        Vendor::Edge => w!("SOFTWARE\\Policies\\Microsoft\\Edge"),
        #[cfg(test)]
        Vendor::Chrome => w!("SOFTWARE\\Policies\\Google\\Chrome"),
    };
    for hive in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        for view in [RRF_SUBKEY_WOW6464KEY, RRF_SUBKEY_WOW6432KEY] {
            if query(hive, key, view) != ERROR_FILE_NOT_FOUND {
                return Err(Error::Launch);
            }
        }
    }
    Ok(())
}

pub(super) fn no_override(v: &Vendor) -> Result<()> {
    // SAFETY: constant terminated keys; presence only, never read the value.
    for name in [
        w!("UserDataDir"),
        w!("ProxySettings"),
        w!("ProxyMode"),
        w!("ProxyServer"),
        w!("ProxyBypassList"),
        w!("ProxyPacUrl"),
        w!("WebRtcIPHandling"),
        w!("QuicAllowed"),
    ] {
        policy(v, |h, k, flags| unsafe {
            RegGetValueW(
                h,
                k,
                name,
                flags | RRF_RT_ANY | RRF_NOEXPAND,
                null_mut(),
                null_mut(),
                null_mut(),
            )
        })?;
    }
    Ok(())
}

fn accepted(v: &Vendor, org: &str, major: u32) -> bool {
    // Conservative spike floor, not a vendor qualification list.
    major >= 136
        && org
            == match v {
                Vendor::Edge => "Microsoft Corporation",
                #[cfg(test)]
                Vendor::Chrome => "Google LLC",
            }
}

pub(super) fn pin(v: &Vendor, exe: &Path) -> Result<(Vec<File>, u32)> {
    let mut files = Vec::new();
    for path in exe
        .ancestors()
        .take_while(|p| p.parent().is_some())
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        let f = File::options()
            .read(true)
            .share_mode(if path == exe {
                FILE_SHARE_READ
            } else {
                FILE_SHARE_READ | FILE_SHARE_WRITE
            })
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
            .open(path)
            .map_err(|_| Error::Launch)?;
        if f.metadata().map_err(|_| Error::Launch)?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT
            != 0
        {
            return Err(Error::Launch);
        }
        files.push(f);
    }
    let name: Vec<_> = exe.as_os_str().encode_wide().chain([0]).collect();
    let mut file = WINTRUST_FILE_INFO {
        cbStruct: size_of::<WINTRUST_FILE_INFO>() as _,
        pcwszFilePath: name.as_ptr(),
        hFile: files.last().ok_or(Error::Launch)?.as_raw_handle(),
        ..Default::default()
    };
    let mut data = WINTRUST_DATA {
        cbStruct: size_of::<WINTRUST_DATA>() as _,
        dwUIChoice: WTD_UI_NONE,
        dwUnionChoice: WTD_CHOICE_FILE,
        Anonymous: WINTRUST_DATA_0 { pFile: &mut file },
        dwStateAction: WTD_STATEACTION_VERIFY,
        dwProvFlags: WTD_CACHE_ONLY_URL_RETRIEVAL,
        ..Default::default()
    };
    let mut action = WINTRUST_ACTION_GENERIC_VERIFY_V2;
    let mut revocation = Err(Error::Launch);
    let major;
    let mut org = [0u16; 128];
    // SAFETY: all WinTrust pointers are borrowed only until STATEACTION_CLOSE.
    unsafe {
        let ptr = (&raw mut data).cast();
        let ok = WinVerifyTrust(INVALID_HANDLE_VALUE, &mut action, ptr) == 0;
        let n = if ok && !data.hWVTStateData.is_null() {
            let provider = WTHelperProvDataFromStateData(data.hWVTStateData);
            provider
                .as_mut()
                .and_then(|p| WTHelperGetProvSignerFromChain(p, 0, 0, 0).as_mut())
                .and_then(|s| WTHelperGetProvCertFromChain(s, 0).as_ref())
                .filter(|c| {
                    if let Some(cert) = c.pCert.as_ref() {
                        revocation = check_signer(cert);
                    }
                    revocation.is_ok()
                })
                .map_or(0, |c| {
                    CertGetNameStringW(
                        c.pCert,
                        CERT_NAME_ATTR_TYPE,
                        0,
                        szOID_ORGANIZATION_NAME.cast(),
                        org.as_mut_ptr(),
                        org.len() as _,
                    )
                })
        } else {
            0
        };
        data.dwStateAction = WTD_STATEACTION_CLOSE;
        WinVerifyTrust(INVALID_HANDLE_VALUE, &mut action, (&raw mut data).cast());
        revocation?;
        if n < 2 || n as usize >= org.len() {
            return Err(Error::Launch);
        }
        let publisher = String::from_utf16(&org[..n as usize - 1]).map_err(|_| Error::Launch)?;
        let size = GetFileVersionInfoSizeW(name.as_ptr(), null_mut());
        if !(1..=1048576).contains(&size) {
            return Err(Error::Launch);
        }
        let mut buffer = vec![0u32; (size as usize).div_ceil(4)];
        let mut info = null_mut();
        let mut len = 0;
        check(GetFileVersionInfoW(
            name.as_ptr(),
            0,
            size,
            buffer.as_mut_ptr().cast(),
        ))?;
        check(VerQueryValueW(
            buffer.as_ptr().cast(),
            w!("\\"),
            &mut info,
            &mut len,
        ))?;
        if info.is_null() || (len as usize) < size_of::<VS_FIXEDFILEINFO>() {
            return Err(Error::Launch);
        }
        let version = info.cast::<VS_FIXEDFILEINFO>().read_unaligned();
        major = version.dwFileVersionMS >> 16;
        if version.dwSignature != 0xfeef04bd || !accepted(v, &publisher, major) {
            return Err(Error::Launch);
        }
    }
    Ok((files, major))
}

fn same_process(entry: &RM_UNIQUE_PROCESS, pid: u32, created: FILETIME) -> bool {
    entry.dwProcessId == pid
        && entry.ProcessStartTime.dwLowDateTime == created.dwLowDateTime
        && entry.ProcessStartTime.dwHighDateTime == created.dwHighDateTime
}

// Restart Manager identifies a process by PID and creation time together.
pub(super) fn owns_history(profile: &Path, pid: u32, created: FILETIME) -> bool {
    let file = profile.join("Default").join("History");
    if !file.is_file() {
        return false;
    }
    let name: Vec<_> = file.as_os_str().encode_wide().chain([0]).collect();
    let mut key = [0u16; 33];
    let mut session = 0;
    let mut apps = [RM_PROCESS_INFO::default(); 16];
    let mut count = apps.len() as u32;
    let (mut needed, mut reason) = (0, 0);
    // SAFETY: RM receives one live path and a bounded process array. Query only.
    unsafe {
        if RmStartSession(&mut session, 0, key.as_mut_ptr()) != ERROR_SUCCESS {
            return false;
        }
        let ok = RmRegisterResources(session, 1, &name.as_ptr(), 0, null(), 0, null())
            == ERROR_SUCCESS
            && RmGetList(
                session,
                &mut needed,
                &mut count,
                apps.as_mut_ptr(),
                &mut reason,
            ) == ERROR_SUCCESS
            && apps
                .iter()
                .take(count as usize)
                .any(|app| same_process(&app.Process, pid, created));
        RmEndSession(session);
        ok
    }
}

#[test]
fn policy_seam_and_profile_mismatch() {
    for v in [Vendor::Edge, Vendor::Chrome] {
        for target in 0..4 {
            let mut i = 0;
            assert_eq!(
                policy(&v, |_, _, _| {
                    i += 1;
                    if i == target + 1 {
                        ERROR_SUCCESS
                    } else {
                        ERROR_FILE_NOT_FOUND
                    }
                }),
                Err(Error::Launch)
            );
        }
        assert!(policy(&v, |_, _, _| ERROR_ACCESS_DENIED).is_err());
    }
    assert!(!owns_history(
        tempfile::tempdir().unwrap().path(),
        std::process::id(),
        FILETIME::default()
    ));
}
#[test]
fn unsigned_wrong_publisher_and_old_version_are_refused() {
    assert!(pin(&Vendor::Edge, &std::env::current_exe().unwrap()).is_err());
    assert!(!accepted(&Vendor::Chrome, "Microsoft Corporation", 150));
    assert!(!accepted(&Vendor::Edge, "Microsoft Corporation", 135));
}

#[test]
fn recycled_pid_is_not_the_browser() {
    let mut entry = RM_UNIQUE_PROCESS {
        dwProcessId: 42,
        ProcessStartTime: FILETIME {
            dwHighDateTime: 1,
            dwLowDateTime: 2,
        },
    };
    let started = entry.ProcessStartTime;
    assert!(same_process(&entry, 42, started));
    entry.ProcessStartTime.dwLowDateTime += 1;
    assert!(!same_process(&entry, 42, started));
}

use crate::revocation::{verify, Status};

fn check_signer(cert: &CERT_CONTEXT) -> Result<()> {
    let cached = signer_check(cert, true);
    if cached != Status::Unknown {
        return cached.result();
    }
    // SAFETY: the duplicate has its own reference, independent of WinTrust
    // state closure. Only the worker uses it and releases it even on timeout.
    let owned = unsafe { CertDuplicateCertificateContext(cert) };
    if owned.is_null() {
        return Err(Error::RevocationUnknown);
    }
    let address = owned.expose_provenance();
    verify(cached, Duration::from_secs(10), move || unsafe {
        let ptr = std::ptr::with_exposed_provenance::<CERT_CONTEXT>(address);
        let status = signer_check(&*ptr, false);
        CertFreeCertificateContext(ptr);
        status
    })
}

fn signer_check(cert: &CERT_CONTEXT, offline: bool) -> Status {
    let flags = if offline {
        CERT_CHAIN_CACHE_ONLY_URL_RETRIEVAL | CERT_CHAIN_REVOCATION_CHECK_CACHE_ONLY
    } else {
        CERT_CHAIN_REVOCATION_ACCUMULATIVE_TIMEOUT
    };
    let params = CERT_CHAIN_PARA {
        cbSize: size_of::<CERT_CHAIN_PARA>() as u32,
        dwUrlRetrievalTimeout: 10000,
        ..Default::default()
    };
    let mut chain = null_mut();
    // SAFETY: the caller holds the signer reference throughout this call.
    // Free the separately acquired chain exactly once.
    unsafe {
        if CertGetCertificateChain(
            null_mut(),
            cert,
            null(),
            cert.hCertStore,
            &params,
            flags | CERT_CHAIN_REVOCATION_CHECK_CHAIN_EXCLUDE_ROOT,
            null(),
            &mut chain,
        ) == 0
            || chain.is_null()
        {
            return Status::Unknown;
        }
        let status = (*chain).TrustStatus.dwErrorStatus;
        CertFreeCertificateChain(chain);
        if status & CERT_TRUST_IS_REVOKED != 0 {
            Status::Revoked
        } else if status & (CERT_TRUST_REVOCATION_STATUS_UNKNOWN | CERT_TRUST_IS_OFFLINE_REVOCATION)
            != 0
        {
            Status::Unknown
        } else {
            Status::Good
        }
    }
}
