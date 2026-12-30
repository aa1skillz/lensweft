//! The request through WinHTTP: certificates and proxy are those of Windows.
use crate::{Address, Answer, Limits, WebError, WireAnswer};
use lensweft_connections::{Connection, Host, Secret};
use std::{
    ffi::c_void,
    ptr,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{sync_channel, RecvTimeoutError},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{Foundation::GetLastError, Networking::WinHttp::*};
use zeroize::Zeroizing;

/// How soon a Stop is noticed.
const LOOK: Duration = Duration::from_millis(50);

// Held by the worker until WinHTTP actually returns, even after Stop.
static ACTIVE: AtomicUsize = AtomicUsize::new(0);
struct Slot<'a>(&'a AtomicUsize);

impl<'a> Slot<'a> {
    fn take(active: &'a AtomicUsize) -> Result<Self, WebError> {
        active
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < 16).then_some(n + 1)
            })
            .map_err(|_| WebError::TooManyRequestsEnding)?;
        Ok(Self(active))
    }
}

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

/// Read `address`, with the secret of `connection` if there is one: it is sent only
/// when the address is on the host of the connection, and `Connection::hide` takes
/// it out of the answer.
///
/// After a Stop or at the end of the time the caller goes on at once. The request
/// itself ends a little later on its own thread, and its answer is dropped: WinHTTP
/// does not allow closing a request that another thread waits for.
pub fn get<'a>(
    address: &Address,
    connection: Option<(&'a Connection, &'a Secret)>,
    limits: Limits,
    stopped: &dyn Fn() -> bool,
) -> Result<WireAnswer<'a>, WebError> {
    if stopped() {
        return Err(WebError::Stopped);
    }
    let header = match connection {
        None => None,
        Some((connection, secret)) => {
            let header = connection.header(address.as_str(), secret);
            let header = header.map_err(WebError::Refused)?;
            Some(line(&header.name, header.value()))
        }
    };
    let Some(end) = Instant::now().checked_add(limits.time) else {
        return Err(WebError::TimedOut);
    };
    let left = Arc::new(AtomicBool::new(false));
    let (give, take) = sync_channel(1);
    let slot = Slot::take(&ACTIVE)?;
    let work = {
        let (address, left) = (address.clone(), left.clone());
        move || {
            let _slot = slot;
            let work = Work {
                end,
                bytes: limits.bytes,
                left: &left,
            };
            let _ = give.send(work.run(&address, header));
        }
    };
    let started = thread::Builder::new()
        .name("web request".into())
        .spawn(work);
    if started.is_err() {
        return Err(WebError::NoConnection);
    }
    let result = loop {
        if stopped() {
            break Err(WebError::Stopped);
        }
        let rest = end.saturating_duration_since(Instant::now());
        if rest.is_zero() {
            break Err(WebError::TimedOut);
        }
        match take.recv_timeout(rest.min(LOOK)) {
            Ok(result) => break result,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break Err(WebError::NoConnection),
        }
    };
    left.store(true, Ordering::Release);
    Ok(WireAnswer::new(result?, connection))
}

/// `Name: value`, wiped after use.
fn line(name: &str, value: &str) -> Zeroizing<Vec<u16>> {
    let parts = [name, ": ", value];
    let length = parts.iter().map(|part| part.len()).sum();
    // A text has at most as many UTF-16 units as bytes, so it never grows.
    let mut line = Zeroizing::new(Vec::with_capacity(length));
    parts
        .iter()
        .for_each(|part| line.extend(part.encode_utf16()));
    line
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

struct Handle(*mut c_void);

impl Handle {
    fn new(raw: *mut c_void) -> Result<Self, WebError> {
        if raw.is_null() {
            return Err(last_error());
        }
        Ok(Self(raw))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: it is open, only this thread uses it, and it is closed once.
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// Of the call just before.
fn last_error() -> WebError {
    // SAFETY: it only reads the error of this thread.
    match unsafe { GetLastError() } {
        ERROR_WINHTTP_TIMEOUT => WebError::TimedOut,
        ERROR_WINHTTP_NAME_NOT_RESOLVED => WebError::NoSuchHost,
        ERROR_WINHTTP_CANNOT_CONNECT | ERROR_WINHTTP_CONNECTION_ERROR => WebError::NoConnection,
        ERROR_WINHTTP_CLIENT_AUTH_CERT_NEEDED | ERROR_WINHTTP_CLIENT_AUTH_CERT_NEEDED_PROXY => {
            WebError::ClientCertificate
        }
        ERROR_WINHTTP_SECURE_FAILURE
        | ERROR_WINHTTP_SECURE_INVALID_CA
        | ERROR_WINHTTP_SECURE_INVALID_CERT
        | ERROR_WINHTTP_SECURE_CERT_CN_INVALID
        | ERROR_WINHTTP_SECURE_CERT_DATE_INVALID
        | ERROR_WINHTTP_SECURE_CERT_REVOKED
        | ERROR_WINHTTP_SECURE_CERT_REV_FAILED
        | ERROR_WINHTTP_SECURE_CERT_WRONG_USAGE => WebError::Certificate,
        code => WebError::System(code),
    }
}

fn done(result: i32) -> Result<(), WebError> {
    match result {
        0 => Err(last_error()),
        _ => Ok(()),
    }
}

/// An option that is a number.
fn set(handle: &Handle, option: u32, value: u32) -> Result<(), WebError> {
    let size = size_of::<u32>() as u32;
    // SAFETY: the handle is open, and the buffer is one u32 that is copied.
    done(unsafe { WinHttpSetOption(handle.0, option, (&raw const value).cast(), size) })
}

struct Work<'a> {
    end: Instant,
    bytes: usize,
    left: &'a AtomicBool,
}

impl Work<'_> {
    /// The time that is left, for the next call that waits.
    fn rest(&self) -> Result<i32, WebError> {
        if self.left.load(Ordering::Acquire) {
            return Err(WebError::Stopped);
        }
        let rest = self.end.saturating_duration_since(Instant::now());
        // Zero would mean without an end.
        match i32::try_from(rest.as_millis()).unwrap_or(i32::MAX) {
            0 => Err(WebError::TimedOut),
            rest => Ok(rest),
        }
    }

    fn wait_at_most(&self, handle: &Handle) -> Result<(), WebError> {
        let rest = self.rest()?;
        // SAFETY: the handle is open.
        done(unsafe { WinHttpSetTimeouts(handle.0, rest, connect_timeout(rest), rest, rest) })
    }

    fn run(
        &self,
        address: &Address,
        header: Option<Zeroizing<Vec<u16>>>,
    ) -> Result<Answer, WebError> {
        let signed_in = header.is_some();
        let agent = wide("Lensweft");
        let proxy = WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY;
        // SAFETY: `agent` ends with zero; without a named proxy both are null.
        let session = unsafe { WinHttpOpen(agent.as_ptr(), proxy, ptr::null(), ptr::null(), 0) };
        let session = Handle::new(session)?;
        let protocols = WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3;
        set(&session, WINHTTP_OPTION_SECURE_PROTOCOLS, protocols)?;

        let name = wide(address.host().name());
        // SAFETY: the session is open and `name` ends with zero.
        let server = unsafe { WinHttpConnect(session.0, name.as_ptr(), address.host().port(), 0) };
        let server = Handle::new(server)?;

        let (method, target) = (wide("GET"), wide(&address.target()));
        // The target has only letters that go out as they are.
        let flags = WINHTTP_FLAG_ESCAPE_DISABLE | WINHTTP_FLAG_SECURE;
        #[cfg(test)]
        let flags = if address.plain {
            flags & !WINHTTP_FLAG_SECURE
        } else {
            flags
        };
        // SAFETY: the server is open, both texts end with zero, the rest is left out.
        let request = unsafe {
            WinHttpOpenRequest(
                server.0,
                method.as_ptr(),
                target.as_ptr(),
                ptr::null(),
                ptr::null(),
                ptr::null(),
                flags,
            )
        };
        let request = Handle::new(request)?;
        // No cookies, no signing in with the account of the user, no second address.
        let off = WINHTTP_DISABLE_COOKIES
            | WINHTTP_DISABLE_AUTHENTICATION
            | WINHTTP_DISABLE_REDIRECTS
            | WINHTTP_DISABLE_KEEP_ALIVE;
        set(&request, WINHTTP_OPTION_DISABLE_FEATURE, off)?;
        set(
            &request,
            WINHTTP_OPTION_AUTOLOGON_POLICY,
            WINHTTP_AUTOLOGON_SECURITY_LEVEL_HIGH,
        )?;
        // Keep Windows trust, time and hostname checks. Do not opt into online
        // revocation lookups to additional destinations outside this consent.
        // An answer that breaks off is an error, and not a short answer.
        set(&request, WINHTTP_OPTION_REQUIRE_STREAM_END, 1)?;
        let never = WINHTTP_OPTION_REDIRECT_POLICY_NEVER;
        set(&request, WINHTTP_OPTION_REDIRECT_POLICY, never)?;

        self.wait_at_most(&request)?;
        let (text, length) = header
            .as_ref()
            .map_or((ptr::null(), 0), |line| (line.as_ptr(), line.len() as u32));
        // SAFETY: the request is open, the header has this many units, no body.
        done(unsafe { WinHttpSendRequest(request.0, text, length, ptr::null(), 0, 0, 0) })?;
        drop(header);
        // This wait has its own limit of 90 seconds, whatever the others are.
        let rest = self.rest()? as u32;
        set(&request, WINHTTP_OPTION_RECEIVE_RESPONSE_TIMEOUT, rest)?;
        self.wait_at_most(&request)?;
        // SAFETY: the request was sent.
        done(unsafe { WinHttpReceiveResponse(request.0, ptr::null_mut()) })?;

        let status = status(&request)?;
        let says = |what| text_header(&request, what);
        // These two have no content by their nature.
        let empty = matches!(status, 204 | 304);
        // In pieces the last one says that it is the last, and a length beside
        // that does not count.
        let in_pieces = says(WINHTTP_QUERY_TRANSFER_ENCODING)?.is_some();
        let length = says(WINHTTP_QUERY_CONTENT_LENGTH)?.filter(|_| !empty && !in_pieces);
        let length = match length {
            Some(length) => Some(length.trim().parse().map_err(|_| WebError::UnknownEnd)?),
            None if empty || in_pieces => None,
            None => return Err(WebError::UnknownEnd),
        };
        let packed = says(WINHTTP_QUERY_CONTENT_ENCODING)?;
        if packed.is_some_and(|how| !how.eq_ignore_ascii_case("identity")) {
            return Err(WebError::Packed);
        }
        let redirect = if !signed_in && (300..400).contains(&status) {
            says(WINHTTP_QUERY_LOCATION)
                .ok()
                .flatten()
                .and_then(|to| target_host(&to, address.host()))
        } else {
            None
        };
        let bytes = self.content(&request)?;
        // WinHTTP calls it a success when the server goes away before the end.
        if length.is_some_and(|length: usize| length != bytes.len()) {
            return Err(WebError::NoConnection);
        }
        Ok(Answer {
            status,
            content_type: says(WINHTTP_QUERY_CONTENT_TYPE)?,
            redirect,
            bytes,
        })
    }

    fn content(&self, request: &Handle) -> Result<Vec<u8>, WebError> {
        let mut content = Vec::new();
        let mut part = vec![0_u8; 64 * 1024];
        loop {
            self.wait_at_most(request)?;
            // Only what is there already: a read of more waits until it is full,
            // and a server that sends one byte at a time would hold it for ever.
            let mut there = 0;
            // SAFETY: the call writes one u32.
            done(unsafe { WinHttpQueryDataAvailable(request.0, &mut there) })?;
            let wanted = there.min(part.len() as u32);
            if wanted == 0 {
                return Ok(content);
            }
            let mut length = 0;
            // SAFETY: `part` has room for `wanted` bytes.
            done(unsafe {
                WinHttpReadData(request.0, part.as_mut_ptr().cast(), wanted, &mut length)
            })?;
            let read = &part[..length as usize];
            if read.is_empty() {
                return Err(WebError::NoConnection);
            }
            if content.len() + read.len() > self.bytes {
                return Err(WebError::TooLarge);
            }
            content.extend_from_slice(read);
        }
    }
}

fn connect_timeout(remaining_ms: i32) -> i32 {
    remaining_ms.min(30_000)
}

fn target_host(to: &str, own: &Host) -> Option<Host> {
    if to.starts_with('/') && !to.starts_with("//") {
        return Some(own.clone());
    }
    Host::of(to)
}

fn status(request: &Handle) -> Result<u16, WebError> {
    let (mut status, mut size) = (0_u32, size_of::<u32>() as u32);
    let what = WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER;
    // SAFETY: with this flag the call writes one u32.
    done(unsafe {
        WinHttpQueryHeaders(
            request.0,
            what,
            ptr::null(),
            (&raw mut status).cast(),
            &mut size,
            ptr::null_mut(),
        )
    })?;
    Ok(u16::try_from(status).unwrap_or(0))
}

/// Only an absent header permits a default.
fn text_header(request: &Handle, what: u32) -> Result<Option<String>, WebError> {
    let mut text = vec![0_u16; 4096];
    let mut size = (text.len() * size_of::<u16>()) as u32;
    // SAFETY: `text` has room for `size` bytes.
    let found = unsafe {
        WinHttpQueryHeaders(
            request.0,
            what,
            ptr::null(),
            text.as_mut_ptr().cast(),
            &mut size,
            ptr::null_mut(),
        )
    };
    let units = size as usize / size_of::<u16>();
    if found == 0 {
        return match last_error() {
            WebError::System(ERROR_WINHTTP_HEADER_NOT_FOUND) => Ok(None),
            error => Err(error),
        };
    }
    String::from_utf16(&text[..units])
        .map(Some)
        .map_err(|_| WebError::Packed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lensweft_connections::{ConnectionId, Method, Refused};
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };

    fn get(
        address: &Address,
        pair: Option<(&Connection, &Secret)>,
        limits: Limits,
        stopped: &dyn Fn() -> bool,
    ) -> Result<Answer, WebError> {
        super::get(address, pair, limits, stopped)?.finish(
            |answer| String::from_utf8(answer.bytes.clone()).map_err(|_| WebError::Packed),
            || Ok(()),
        )
    }

    #[test]
    fn stopped_workers_hold_their_slots_until_they_exit() {
        let active = AtomicUsize::new(0);
        let mut workers: Vec<_> = (0..16).map(|_| Slot::take(&active).unwrap()).collect();
        assert!(matches!(
            Slot::take(&active),
            Err(WebError::TooManyRequestsEnding)
        ));
        workers.pop();
        assert!(Slot::take(&active).is_ok());
    }

    #[test]
    fn connect_wait_is_capped_by_both_the_step_and_thirty_seconds() {
        assert_eq!(connect_timeout(250), 250);
        assert_eq!(connect_timeout(300_000), 30_000);
    }

    const LIMITS: Limits = Limits {
        bytes: 1024 * 1024,
        time: Duration::from_secs(20),
    };

    /// A server on this computer that gives `answer` once, after `wait`. It gives
    /// back what it was asked. Without TLS, which only these tests can do.
    fn serve(answer: Vec<u8>, wait: Duration) -> (Address, thread::JoinHandle<String>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut asked = Vec::new();
            let mut part = [0; 1024];
            while !asked.ends_with(b"\r\n\r\n") {
                let length = stream.read(&mut part).unwrap();
                assert_ne!(length, 0);
                asked.extend_from_slice(&part[..length]);
            }
            thread::sleep(wait);
            // The other side may have gone.
            let _ = stream.write_all(&answer);
            String::from_utf8(asked).unwrap()
        });
        let mut address = Address::read(&format!("https://127.0.0.1:{port}/v1?a=%20b")).unwrap();
        address.plain = true;
        (address, server)
    }

    fn answer(head: &str, content: &[u8]) -> Vec<u8> {
        let length = content.len();
        let head = format!("HTTP/1.1 {head}\r\nContent-Length: {length}\r\n\r\n");
        [head.as_bytes(), content].concat()
    }

    fn connection(host: &Host) -> (Connection, Secret) {
        let id = ConnectionId::new("a").unwrap();
        let connection = Connection::new(id, host.clone(), Method::Bearer).unwrap();
        (connection, Secret::new("key-1".to_owned().into()).unwrap())
    }

    #[test]
    fn it_reads_an_answer_and_sends_only_what_it_says() {
        let head = "200 OK\r\nContent-Type: application/json\r\nSet-Cookie: a=b";
        let (address, server) = serve(answer(head, b"{\"a\":1}"), Duration::ZERO);
        let (connection, secret) = connection(address.host());
        let found = get(&address, Some((&connection, &secret)), LIMITS, &|| false).unwrap();
        assert_eq!((found.status, &found.bytes[..]), (200, &b"{\"a\":1}"[..]));
        assert_eq!(found.content_type, None);
        let asked = server.join().unwrap();
        assert!(asked.starts_with("GET /v1?a=%20b HTTP/1.1\r\n"), "{asked}");
        assert!(asked.contains("\r\nAuthorization: Bearer key-1\r\n"));
        assert!(asked.contains("\r\nUser-Agent: Lensweft\r\n"));
        let lines = asked.trim_end().lines().skip(1);
        let mut names: Vec<_> = lines.filter_map(|line| line.split(':').next()).collect();
        names.sort_unstable();
        assert_eq!(names, ["Authorization", "Connection", "Host", "User-Agent"]);
    }

    #[test]
    fn a_secret_for_another_host_is_not_sent() {
        let address = Address::read("https://127.0.0.1:9/").unwrap();
        let (connection, secret) = connection(&Host::read("127.0.0.1:10").unwrap());
        let refused = get(&address, Some((&connection, &secret)), LIMITS, &|| false);
        assert_eq!(refused, Err(WebError::Refused(Refused::OtherHost)));
    }

    #[test]
    fn a_secret_that_the_server_repeats_is_taken_out() {
        let (address, server) = serve(answer("200 OK", b"key-of-anna!"), Duration::ZERO);
        let id = ConnectionId::new("a").unwrap();
        let host = address.host().clone();
        let connection = Connection::new(id, host, Method::Bearer).unwrap();
        let secret = Secret::new("key-of-anna".to_owned().into()).unwrap();
        let found = get(&address, Some((&connection, &secret)), LIMITS, &|| false).unwrap();
        assert_eq!(found.bytes, b"***!");
        assert!(server.join().unwrap().contains("Bearer key-of-anna"));
    }

    #[test]
    fn a_redirect_and_an_error_come_back_as_they_are() {
        for (to, host) in [
            ("https://b.example/x", Host::read("b.example")),
            ("http://b.example/x", None),
        ] {
            let head = format!("302 Found\r\nLocation: {to}");
            let (address, server) = serve(answer(&head, b""), Duration::ZERO);
            let found = get(&address, None, LIMITS, &|| false).unwrap();
            assert_eq!((found.status, found.redirect), (302, host));
            assert!(!server.join().unwrap().contains("Authorization"));
        }
        let head = "401 Unauthorized\r\nWWW-Authenticate: Negotiate";
        let (address, server) = serve(answer(head, b"no"), Duration::ZERO);
        let found = get(&address, None, LIMITS, &|| false).unwrap();
        assert_eq!((found.status, &found.bytes[..]), (401, &b"no"[..]));
        server.join().unwrap();
    }

    #[test]
    fn redirect_status_survives_an_unreadable_location_and_signed_in_omits_it() {
        let long_location = format!("https://b.example/{}", "a".repeat(4096));
        for (location, signed_in) in [
            (long_location.as_str(), false),
            (long_location.as_str(), true),
            ("https://b.example/x", true),
        ] {
            let head = format!("302 Found\r\nLocation: {location}");
            let (address, server) = serve(answer(&head, b""), Duration::ZERO);
            let (connection, secret) = connection(address.host());
            let pair = signed_in.then_some((&connection, &secret));
            let found = get(&address, pair, LIMITS, &|| false).unwrap();
            assert_eq!((found.status, found.redirect), (302, None));
            server.join().unwrap();
        }
    }

    #[test]
    fn an_answer_that_breaks_off_is_no_answer() {
        let found = |head: &str, content: &str| {
            let all = format!("HTTP/1.1 200 OK\r\n{head}\r\n\r\n{content}");
            let (address, _server) = serve(all.into_bytes(), Duration::ZERO);
            get(&address, None, LIMITS, &|| false).map(|answer| answer.bytes)
        };
        let (length, pieces) = ("Content-Length: 10", "Transfer-Encoding: chunked");
        let whole = Ok(b"0123456789".to_vec());
        let cut = [
            found(length, "012345678"),
            found(length, ""),
            found(pieces, "a\r\n01234"),
            found(pieces, "a\r\n0123456789"),
            found(pieces, "a\r\n0123456789\r\n"),
        ];
        assert!(cut.iter().all(Result::is_err), "{cut:?}");
        assert_eq!(found(length, "0123456789"), whole);
        assert_eq!(found(pieces, "a\r\n0123456789\r\n0\r\n\r\n"), whole);
    }

    #[test]
    fn an_answer_without_an_end_or_packed_is_refused() {
        for (head, error) in [
            ("Content-Type: text/plain", WebError::UnknownEnd),
            (
                "Content-Length: 1\r\nContent-Encoding: gzip",
                WebError::Packed,
            ),
        ] {
            let all = format!("HTTP/1.1 200 OK\r\n{head}\r\n\r\na");
            let (address, _server) = serve(all.into_bytes(), Duration::ZERO);
            assert_eq!(get(&address, None, LIMITS, &|| false), Err(error));
        }
    }

    #[test]
    fn size_time_and_stop_end_it() {
        let limits = Limits {
            bytes: 10,
            ..LIMITS
        };
        let ten = answer("200 OK", &[b'a'; 10]);
        let (address, _server) = serve(ten, Duration::ZERO);
        assert_eq!(
            get(&address, None, limits, &|| false).unwrap().bytes.len(),
            10
        );
        let eleven = answer("200 OK", &[b'a'; 11]);
        let (address, _server) = serve(eleven, Duration::ZERO);
        let found = get(&address, None, limits, &|| false);
        assert_eq!(found, Err(WebError::TooLarge));

        let late = Duration::from_secs(8);
        let since = Instant::now();
        let limits = Limits {
            time: Duration::from_millis(500),
            ..LIMITS
        };
        let (address, _server) = serve(answer("200 OK", b""), late);
        let found = get(&address, None, limits, &|| false);
        assert_eq!(found, Err(WebError::TimedOut));
        let (address, _server) = serve(answer("200 OK", b""), late);
        let begun = Instant::now();
        let stop = || begun.elapsed() > Duration::from_millis(300);
        let found = get(&address, None, LIMITS, &stop);
        assert_eq!(found, Err(WebError::Stopped));
        assert!(since.elapsed() < late);
    }

    #[test]
    fn a_server_without_tls_is_refused() {
        let (mut address, _server) = serve(answer("200 OK", b""), Duration::ZERO);
        address.plain = false;
        let limits = Limits {
            time: Duration::from_secs(5),
            ..LIMITS
        };
        assert!(get(&address, None, limits, &|| false).is_err());
    }
}
