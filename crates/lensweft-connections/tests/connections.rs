use lensweft_connections::*;

fn id(text: &str) -> ConnectionId {
    ConnectionId::new(text).unwrap()
}

fn secret(text: &str) -> Secret {
    Secret::new(text.to_owned().into()).unwrap()
}

fn connection(host: &str, method: Method) -> Connection {
    Connection::new(id("invoices"), Host::read(host).unwrap(), method).unwrap()
}

fn refused(connection: &Connection, address: &str) -> Option<Refused> {
    connection.header(address, &secret("key")).err()
}

#[test]
fn a_secret_goes_only_to_the_host_it_was_made_for() {
    let api = connection("api.example.com", Method::Bearer);
    for address in [
        "https://api.example.com",
        "https://api.example.com/v1/orders?from=@evil.example",
        "HTTPS://API.Example.com:443/#a",
        "https://api.example.com?x=https://evil.example",
    ] {
        assert_eq!(refused(&api, address), None, "{address}");
    }
    for address in [
        "https://evil.example/api.example.com",
        "https://api.example.com.evil.example/",
        "https://evil-api.example.com/",
        "https://example.com/",
        "https://api.example.com:8443/",
        "https://evil.example?https://api.example.com",
        "https://evil.example#api.example.com",
    ] {
        assert_eq!(
            refused(&api, address),
            Some(Refused::OtherHost),
            "{address}"
        );
    }
    let other_port = connection("api.example.com:8443", Method::Bearer);
    assert_eq!(refused(&other_port, "https://api.example.com:8443/a"), None);
    let plain = refused(&other_port, "https://api.example.com/a");
    assert_eq!(plain, Some(Refused::OtherHost));
}

#[test]
fn an_address_that_can_be_read_in_two_ways_is_refused() {
    let api = connection("api.example.com", Method::Bearer);
    for address in [
        "",
        "https:/",
        "https://",
        "http://api.example.com/",
        "//api.example.com/",
        " https://api.example.com/",
        "https:\\\\api.example.com\\",
        "https:///api.example.com/",
        "https://api.example.com\\@evil.example/",
        "https://api.example.com@evil.example/",
        "https://user:word@api.example.com/",
        "https://api.example.com%2eevil.example/",
        "https://api.example.com./",
        "https://api..example.com/",
        "https://api.example.com:/",
        "https://api.example.com:0443/",
        "https://api.example.com:+443/",
        "https://api.example.com:65536/",
        "https://api.example.com:443:1/",
        "https://api.ex\u{0430}mple.com/",
        "https://api.example.com\u{3002}evil.example/",
        "https://api.exa\tmple.com/",
        "https://api.example.com/\r\nHost: evil.example",
        "https://127.1/",
        "https://2130706433/",
        "https://0x7f.0.0.0x1/",
        "https://127.0.0.01/",
        "https://[::1]/",
        "\u{e9}https://api.example.com/",
    ] {
        assert_eq!(
            refused(&api, address),
            Some(Refused::Address),
            "{address:?}"
        );
    }
    assert_eq!(Host::read("127.0.0.1").unwrap().to_string(), "127.0.0.1");
    let shown = Host::read("API.example.com:8443").unwrap().to_string();
    assert_eq!(shown, "api.example.com:8443");
}

#[test]
fn each_method_has_its_header() {
    let address = "https://api.example.com/";
    let header = |method, word: &str| {
        let connection = connection("api.example.com", method);
        let header = connection.header(address, &secret(word)).ok().unwrap();
        (header.name.clone(), header.value().to_owned())
    };
    let expected = |name: &str, value: &str| (name.to_owned(), value.to_owned());
    let bearer = header(Method::Bearer, "abc");
    assert_eq!(bearer, expected("Authorization", "Bearer abc"));
    let user = "Aladdin".to_owned();
    let basic = header(Method::Basic { user }, "open sesame");
    let coded = "Basic QWxhZGRpbjpvcGVuIHNlc2FtZQ==";
    assert_eq!(basic, expected("Authorization", coded));
    let key = header(Method::BasicKey, "abc");
    assert_eq!(key, expected("Authorization", "Basic YWJjOg=="));
    let name = "X-Api-Key".to_owned();
    let own = header(Method::Header { name }, "abc");
    assert_eq!(own, expected("X-Api-Key", "abc"));
}

#[test]
fn a_letter_that_programs_send_differently_is_refused() {
    let refused = |method, word: &str| {
        let connection = connection("api.example.com", method);
        let header = connection.header("https://api.example.com/", &secret(word));
        header.err() == Some(Refused::Secret)
    };
    let own = || Method::Header {
        name: "Authorization".into(),
    };
    assert!(!refused(own(), "Token abc"));
    for word in ["kh\u{f3}a", "abc ", " abc"] {
        assert!(refused(own(), word) && refused(Method::Bearer, word));
    }
    let user = String::from("an");
    assert!(!refused(Method::Basic { user }, "kh\u{f3}a: "));
    assert!(refused(Method::BasicKey, "a:b"));
}

#[test]
fn what_would_change_the_request_is_refused() {
    let new = |method| {
        let host = Host::read("api.example.com").unwrap();
        Connection::new(id("a"), host, method).is_some()
    };
    let header = |name: &str| new(Method::Header { name: name.into() });
    assert!(header("X-Api-Key") && header("Authorization"));
    for name in [
        "",
        "Host",
        "content-LENGTH",
        "Transfer-Encoding",
        "Proxy-Authorization",
        "Cookie",
        "X Key",
        "X:Key",
        "X\r\nHost",
        "Kh\u{f3}a",
    ] {
        assert!(!header(name), "{name:?}");
    }
    let basic = |user: &str| new(Method::Basic { user: user.into() });
    assert!(basic("an") && basic(""));
    assert!(!basic("an:b") && !basic("an\n"));

    let secret = |text: String| Secret::new(text.into()).is_some();
    assert!(secret("m\u{1ead}t kh\u{1ea9}u".into()));
    assert!(!secret(String::new()));
    assert!(!secret("a\r\nHost: evil.example".into()));
    assert!(secret("a".repeat(MAX_SECRET_BYTES)));
    assert!(!secret("a".repeat(MAX_SECRET_BYTES + 1)));

    for text in ["", "A", "a b", "a/b", "a*", "\u{e9}"] {
        assert!(ConnectionId::new(text).is_none(), "{text:?}");
    }
}

/// Every store does the same with a connection that nobody else uses.
fn keeps_changes_and_removes(store: &dyn SecretStore, id: &ConnectionId) {
    let new = |host: &str, method: Method| {
        Connection::new(id.clone(), Host::read(host).unwrap(), method).unwrap()
    };
    let bearer = new("api.example.com", Method::Bearer);
    let kept = |connection: &Connection| {
        let address = format!("https://{}/", connection.host());
        let header = |secret: Secret| {
            let header = connection.header(&address, &secret);
            header.ok().unwrap().value().to_owned()
        };
        store.read(connection).map(header)
    };
    assert_eq!(store.remove(id), Ok(()));
    store.write(&bearer, &secret("first")).unwrap();
    assert_eq!(kept(&bearer).unwrap(), "Bearer first");
    let long = "k".repeat(MAX_SECRET_BYTES);
    store.write(&bearer, &secret(&long)).unwrap();
    assert_eq!(kept(&bearer).unwrap(), format!("Bearer {long}"));

    // The same ID with something else changed does not get it.
    let user = |user: &str| Method::Basic { user: user.into() };
    let header = |name: &str| Method::Header { name: name.into() };
    let host = "api.example.com";
    for other in [
        new("evil.example", Method::Bearer),
        new("api.example.com:8443", Method::Bearer),
        new(host, user("")),
        new(host, Method::BasicKey),
        new(host, header("X-Key")),
    ] {
        assert_eq!(kept(&other), Err(StoreError::OtherConnection), "{other:?}");
    }
    // The longest binding, and one that is only the start of another.
    let an = new(host, user(&"\u{1ead}".repeat(42)));
    store.write(&an, &secret("m\u{1ead}t")).unwrap();
    assert!(kept(&an).unwrap().starts_with("Basic "));
    for other in ["\u{1ead}".repeat(41), "\u{1ead}".repeat(42) + "a"] {
        let other = new(host, user(&other));
        assert_eq!(kept(&other), Err(StoreError::OtherConnection));
    }
    assert_eq!(kept(&bearer), Err(StoreError::OtherConnection));
    assert_eq!(store.remove(id), Ok(()));
    assert_eq!(kept(&an), Err(StoreError::Missing));
}

#[test]
fn the_store_for_tests_keeps_changes_and_removes() {
    keeps_changes_and_removes(&MemoryStore::default(), &id("a"));
}

#[cfg(windows)]
#[test]
fn the_store_of_windows_keeps_changes_and_removes() {
    struct Cleaned(ConnectionId);
    impl Drop for Cleaned {
        fn drop(&mut self) {
            let _ = WindowsStore.remove(&self.0);
        }
    }
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    let (process, now) = (std::process::id(), now.unwrap().as_nanos());
    let own = id(&format!("only-for-a-test-{process}-{now}"));
    let host = Host::read("api.example.com").unwrap();
    let connection = Connection::new(own.clone(), host, Method::Bearer).unwrap();
    // Only then is it ours to take away.
    let there = WindowsStore.read(&connection).err();
    assert_eq!(there, Some(StoreError::Missing));
    let own = Cleaned(own);
    keeps_changes_and_removes(&WindowsStore, &own.0);
}
