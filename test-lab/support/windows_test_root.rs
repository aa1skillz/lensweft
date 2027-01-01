use std::{
    io::{self, Write},
    ptr::{null, null_mut},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::CRYPT_E_NOT_FOUND,
        Security::Cryptography::{
            CertAddCertificateContextToStore, CertCloseStore, CertCreateCertificateContext,
            CertDeleteCertificateFromStore, CertFindCertificateInStore, CertFreeCertificateContext,
            CertOpenStore, CERT_CONTEXT, CERT_FIND_EXISTING, CERT_STORE_ADD_NEW,
            CERT_STORE_OPEN_EXISTING_FLAG, CERT_STORE_PROV_SYSTEM_W,
            CERT_SYSTEM_STORE_LOCAL_MACHINE, HCERTSTORE, PKCS_7_ASN_ENCODING, X509_ASN_ENCODING,
        },
    },
};

const ENCODING: u32 = X509_ASN_ENCODING | PKCS_7_ASN_ENCODING;

pub struct TestRoot {
    store: HCERTSTORE,
    cert: *const CERT_CONTEXT,
    installed: bool,
}

impl TestRoot {
    pub fn install(der: &[u8]) -> io::Result<Self> {
        assert_eq!(std::env::var("GITHUB_ACTIONS").as_deref(), Ok("true"));
        assert_eq!(
            std::env::var("RUNNER_ENVIRONMENT").as_deref(),
            Ok("github-hosted")
        );

        // SAFETY: the system store provider takes a NUL-terminated wide name.
        let store = unsafe {
            CertOpenStore(
                CERT_STORE_PROV_SYSTEM_W,
                0,
                0,
                CERT_SYSTEM_STORE_LOCAL_MACHINE | CERT_STORE_OPEN_EXISTING_FLAG,
                w!("Root").cast(),
            )
        };
        if store.is_null() {
            return Err(io::Error::last_os_error());
        }
        let mut root = Self {
            store,
            cert: null(),
            installed: false,
        };
        // SAFETY: the input buffer is readable and the API copies the DER.
        root.cert = unsafe {
            CertCreateCertificateContext(ENCODING, der.as_ptr(), der.len().try_into().unwrap())
        };
        if root.cert.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the guard owns the live handle and certificate context.
        if unsafe {
            CertAddCertificateContextToStore(store, root.cert, CERT_STORE_ADD_NEW, null_mut())
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        root.installed = true;
        Ok(root)
    }

    fn find(&self) -> io::Result<Option<*const CERT_CONTEXT>> {
        // SAFETY: the guard owns the live store and the exact DER context to match.
        let found = unsafe {
            CertFindCertificateInStore(
                self.store,
                ENCODING,
                0,
                CERT_FIND_EXISTING,
                self.cert.cast(),
                null(),
            )
        };
        if !found.is_null() {
            return Ok(Some(found));
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(CRYPT_E_NOT_FOUND) {
            return Ok(None);
        }
        Err(error)
    }

    fn remove(&self) -> io::Result<()> {
        if let Some(found) = self.find()? {
            // SAFETY: deletion consumes the context returned by find, including on error.
            if unsafe { CertDeleteCertificateFromStore(found) } == 0 {
                return Err(io::Error::last_os_error());
            }
        }
        if let Some(found) = self.find()? {
            // SAFETY: find returned an owned reference.
            unsafe { CertFreeCertificateContext(found) };
            return Err(io::Error::other("temporary root is still trusted"));
        }
        Ok(())
    }
}

impl Drop for TestRoot {
    fn drop(&mut self) {
        let removed = self.installed.then(|| self.remove());
        // SAFETY: free the owned lookup context and then close its store.
        unsafe {
            if !self.cert.is_null() {
                CertFreeCertificateContext(self.cert);
            }
            CertCloseStore(self.store, 0);
        }
        match removed {
            Some(Ok(())) => {
                let _ = writeln!(
                    io::stderr(),
                    "TLS fixture trust cleanup: removed temporary root"
                );
            }
            Some(Err(error)) if std::thread::panicking() => {
                let _ = writeln!(io::stderr(), "TLS fixture trust cleanup failed: {error}");
            }
            Some(Err(error)) => panic!("TLS fixture trust cleanup failed: {error}"),
            None => {}
        }
    }
}
