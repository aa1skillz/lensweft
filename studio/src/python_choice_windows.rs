//! Read Windows installation metadata without invoking a launcher or interpreter.
use lensweft_runtime::runtime_v1::{PinnedPython, PythonFailure, PythonHost, PythonInterpreter};
use lensweft_script::python::{StartupError, check_base};
use std::{
    ffi::OsString,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS},
        Storage::FileSystem::{
            FILE_VER_GET_NEUTRAL, GetFileVersionInfoExW, GetFileVersionInfoSizeExW,
            VS_FFI_SIGNATURE, VS_FIXEDFILEINFO, VerQueryValueW,
        },
        System::Registry::{
            HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_64KEY, RRF_RT_REG_SZ,
            RegCloseKey, RegEnumKeyExW, RegGetValueW, RegOpenKeyExW,
        },
    },
    core::w,
};

pub(in crate::studio) fn pin(path: PathBuf) -> Result<PinnedPython, PythonFailure> {
    check_base(&path).map_err(|error| match error {
        StartupError::VirtualEnvironment => PythonFailure::VirtualEnvironment,
        StartupError::Unverified => PythonFailure::Refused,
    })?;
    let release = version(&path).ok_or(PythonFailure::Refused)?;
    let pinned = PinnedPython::select(path, release, &|| false)?;
    // Read the version again while the runtime holds the image and its parents.
    if version(&pinned.interpreter().path) != Some(release) {
        return Err(PythonFailure::Refused);
    }
    Ok(pinned)
}

pub(super) fn inspect(path: PathBuf) -> Result<PythonInterpreter, PythonFailure> {
    pin(path).map(|pinned| pinned.interpreter().clone())
}

pub(super) fn installed() -> Vec<PythonInterpreter> {
    let mut interpreters: Vec<PythonInterpreter> = Vec::new();
    // PEP 514 registrations are hints. The exact executable is validated below.
    for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let Some(root) = Key::open(hive, &wide(r"Software\Python")) else {
            continue;
        };
        for company in root.children() {
            let official = company.eq_ignore_ascii_case("PythonCore");
            if company.eq_ignore_ascii_case("PyLauncher") {
                continue;
            }
            let Some(company) = Key::open(root.0, &wide(company)) else {
                continue;
            };
            for tag in company.children() {
                let key = wide(Path::new(&tag).join("InstallPath").as_os_str());
                let Some(install) = Key::open(company.0, &key) else {
                    continue;
                };
                // Launch only the base executable with the engine's fixed arguments.
                match install.string(w!("ExecutableArguments")) {
                    Ok(None) => {}
                    Ok(Some(args)) if args.is_empty() => {}
                    _ => continue,
                }
                let path = match install.string(w!("ExecutablePath")) {
                    Ok(Some(path)) if !path.is_empty() => PathBuf::from(path),
                    Ok(None) if official => {
                        let Ok(Some(dir)) = install.string(null()) else {
                            continue;
                        };
                        PathBuf::from(dir).join("python.exe")
                    }
                    _ => continue,
                };
                if let Ok(interpreter) = inspect(path)
                    && !interpreters.iter().any(|one| one == &interpreter)
                {
                    interpreters.push(interpreter);
                }
            }
        }
    }
    interpreters.sort_by(|a, b| b.version.cmp(&a.version).then(a.path.cmp(&b.path)));
    interpreters
}

fn wide(text: impl AsRef<std::ffi::OsStr>) -> Vec<u16> {
    text.as_ref().encode_wide().chain([0]).collect()
}

fn version(path: &Path) -> Option<[u8; 3]> {
    let path = wide(path.as_os_str());
    // SAFETY: the validated absolute path is NUL-terminated. Each output
    // buffer remains live for the whole Win32 call and is sized in bytes.
    let info = unsafe {
        let flags = FILE_VER_GET_NEUTRAL;
        let mut ignored = 0;
        let size = GetFileVersionInfoSizeExW(flags, path.as_ptr(), &mut ignored);
        if !(1..=64 * 1024).contains(&size) {
            return None;
        }
        let mut data = vec![0u32; (size as usize).div_ceil(size_of::<u32>())];
        if GetFileVersionInfoExW(flags, path.as_ptr(), 0, size, data.as_mut_ptr().cast()) == 0 {
            return None;
        }
        let mut found = null_mut();
        let mut len = 0;
        if VerQueryValueW(data.as_ptr().cast(), w!("\\"), &mut found, &mut len) == 0
            || found.is_null()
            || (len as usize) < size_of::<VS_FIXEDFILEINFO>()
        {
            return None;
        }
        found.cast::<VS_FIXEDFILEINFO>().read_unaligned()
    };
    if info.dwSignature != VS_FFI_SIGNATURE as u32 {
        return None;
    }
    let major = info.dwFileVersionMS >> 16;
    let minor = info.dwFileVersionMS & 0xffff;
    // CPython's PCbuild/python.props encodes the micro release in FIELD3.
    let patch = (info.dwFileVersionLS >> 16) / 1000;
    (major == 3 && minor >= 11).then_some([3, minor.try_into().ok()?, patch.try_into().ok()?])
}

struct Key(HKEY);

impl Key {
    fn open(parent: HKEY, name: &[u16]) -> Option<Self> {
        let mut result = null_mut();
        // SAFETY: parent is live and name is NUL-terminated.
        let status = unsafe {
            RegOpenKeyExW(
                parent,
                name.as_ptr(),
                0,
                KEY_READ | KEY_WOW64_64KEY,
                &mut result,
            )
        };
        if status == ERROR_SUCCESS {
            Some(Self(result))
        } else {
            None
        }
    }

    fn children(&self) -> impl Iterator<Item = OsString> + use<'_> {
        (0..).map_while(|index| {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            // SAFETY: name is a writable buffer of len UTF-16 units.
            let status = unsafe {
                RegEnumKeyExW(
                    self.0,
                    index,
                    name.as_mut_ptr(),
                    &mut len,
                    null(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                )
            };
            match status {
                ERROR_SUCCESS => Some(OsString::from_wide(&name[..len as usize])),
                _ => None,
            }
        })
    }

    fn string(&self, field: *const u16) -> Result<Option<OsString>, ()> {
        let mut text = vec![0u16; 32_768];
        let mut bytes = (text.len() * size_of::<u16>()) as u32;
        // SAFETY: field is a static NUL-terminated string or null for the default
        // value, and text is writable for bytes.
        let status = unsafe {
            RegGetValueW(
                self.0,
                null(),
                field,
                RRF_RT_REG_SZ,
                null_mut(),
                text.as_mut_ptr().cast(),
                &mut bytes,
            )
        };
        match status {
            ERROR_FILE_NOT_FOUND => Ok(None),
            ERROR_SUCCESS if bytes >= 2 && bytes.is_multiple_of(2) => {
                let text = &text[..bytes as usize / 2 - 1];
                if text.contains(&0) {
                    return Err(());
                }
                Ok(Some(OsString::from_wide(text)))
            }
            _ => Err(()),
        }
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: this handle was opened by Key and is closed once here.
        unsafe { RegCloseKey(self.0) };
    }
}
