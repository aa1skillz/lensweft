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

#[test]
fn a_secret_that_comes_back_is_hidden() {
    let hide = |method: Method, key: &str, answer: &str| {
        let hidden = connection("api.example.com", method).hide(&secret(key), answer.into());
        String::from_utf8(hidden).unwrap()
    };
    let bearer = || Method::Bearer;
    let key = "k/9\"x\\7Z";
    for (answer, expected) in [
        ("", ""),
        ("[1,2]", "[1,2]"),
        ("k/9\"x\\7Z", "***"),
        ("ak/9\"x\\7Zk/9\"x\\7Zb", "a******b"),
        (r#"{"got":"Bearer k/9\"x\\7Z"}"#, r#"{"got":"Bearer ***"}"#),
        (r#"{"got":"k\/9\"x\\7Z","n":1}"#, r#"{"got":"***","n":1}"#),
        (r#"\u006b/9\u0022x\u005C7Z!"#, "***!"),
        ("k/9\"x\\7", "k/9\"x\\7"),
    ] {
        assert_eq!(hide(bearer(), key, answer), expected, "{answer}");
    }
    assert_eq!(
        hide(bearer(), "a b+/é", "a+b%2b%2F%C3%a9 a%20b%2B%2f%c3%A9"),
        "*** ***"
    );
    assert_eq!(hide(Method::BasicKey, "x", "eDo%3d %65Do%3D"), "*** ***");
    // As Go and Python write them.
    let basic = || Method::Basic { user: "a".into() };
    let answer = r#"["a\u0026b\u003cé1","a&b<\u00e91\ud83d\ude00"]"#;
    assert_eq!(
        hide(basic(), "a&b<é1", answer),
        r#"["***","***\ud83d\ude00"]"#
    );
    assert_eq!(
        hide(basic(), "a&b<é1😀", answer),
        r#"["a\u0026b\u003cé1","***"]"#
    );
    // "anna:secret1" and "secret1:"
    let basic = Method::Basic {
        user: "anna".into(),
    };
    let answer = "Basic YW5uYTpzZWNyZXQx or secret1 for anna";
    assert_eq!(hide(basic, "secret1", answer), "Basic *** or *** for anna");
    let answer = "c2VjcmV0MTo=";
    assert_eq!(hide(Method::BasicKey, "secret1", answer), "***");
    // A very short one would be found in words.
    assert_eq!(hide(bearer(), "order", "orders"), "***s");
    assert_eq!(hide(bearer(), "x", r"x \u0078 eA=="), "*** *** ***");
    assert_eq!(hide(Method::BasicKey, "x", "eDo="), "***");
    assert_eq!(hide(bearer(), r"\u005c", r"\u005c"), "***");
}

#[test]
fn a_long_echo_scan_can_be_stopped_without_returning_partial_text() {
    let connection = connection("api.example.com", Method::Bearer);
    let mut polls = 0;
    let result = connection.hide_checked(&secret("aaaaab"), vec![b'a'; 8192], || {
        polls += 1;
        if polls == 2 {
            Err("stop")
        } else {
            Ok(())
        }
    });
    assert_eq!(result, Err("stop"));
}

#[test]
fn credential_echoes_can_mix_json_and_url_escapes() {
    let api = connection("api.example.com", Method::Bearer);
    for (key, echo) in [
        (
            "ab/cd+ef==",
            r#"{"url":"https:\/\/api.example.com\/?key=ab\/cd%2Bef%3D%3D"}"#,
        ),
        (
            "p&q r",
            r#"{"url":"https:\/\/api.example.com\/?key=p\u0026q%20r"}"#,
        ),
    ] {
        assert_eq!(
            api.hide(&secret(key), echo.as_bytes().to_vec()),
            br#"{"url":"https:\/\/api.example.com\/?key=***"}"#,
        );
    }
}

#[test]
fn basic_echoes_include_unpadded_and_url_safe_payloads() {
    let api = connection("api.example.com", Method::Basic { user: "a".into() });
    let key = secret("🿿a");
    let echoes = b"YTrwn7+/YQ YTrwn7-_YQ== YTrwn7-_YQ";
    assert_eq!(api.hide(&key, echoes.to_vec()), b"*** *** ***");
}

#[test]
fn bearer_and_header_echoes_include_all_four_base64_forms() {
    let key = secret("🿿");
    let echoes = b"8J+/vw== 8J+/vw 8J-_vw== 8J-_vw";
    for method in [
        Method::Bearer,
        Method::Header {
            name: "X-Key".into(),
        },
    ] {
        let api = connection("fixture.example.invalid", method);
        assert_eq!(api.hide(&key, echoes.to_vec()), b"*** *** *** ***");
    }
}

#[test]
fn replacing_a_key_invalidates_the_reviewed_connection_even_with_the_same_value() {
    let store = MemoryStore::default();
    let saved = SavedConnection::new(
        connection("one.example.invalid", Method::Bearer),
        "Orders".into(),
    )
    .unwrap();
    store.save(&saved, Some(&secret("fixture"))).unwrap();
    let before = store.list().unwrap().pop().unwrap();
    assert!(store.read(before.connection()).is_ok());
    store.save(&before, Some(&secret("fixture"))).unwrap();
    assert_eq!(
        store.read(before.connection()).err(),
        Some(StoreError::OtherConnection)
    );
    let after = store.list().unwrap().pop().unwrap();
    assert!(store.read(after.connection()).is_ok());
}

#[test]
fn stale_rename_cannot_rebind_another_servers_key() {
    let store = MemoryStore::default();
    let saved = SavedConnection::new(
        connection("one.example.invalid", Method::Bearer),
        "Orders".into(),
    )
    .unwrap();
    store.save(&saved, Some(&secret("fixture"))).unwrap();
    let before = store.list().unwrap().pop().unwrap();
    let rename = SavedConnection::new(before.connection().clone(), "Renamed".into()).unwrap();
    let other = connection("two.example.invalid", Method::Bearer);
    store.write(&other, &secret("other-fixture")).unwrap();
    assert_eq!(store.save(&rename, None), Err(StoreError::OtherConnection));
    assert!(store.read(&other).is_ok());
    assert!(store.read(before.connection()).is_err());
}

#[test]
fn rename_keeps_the_version_but_stale_edits_are_refused() {
    let store = MemoryStore::default();
    let saved = SavedConnection::new(
        connection("one.example.invalid", Method::Bearer),
        "Orders".into(),
    )
    .unwrap();
    store.save(&saved, Some(&secret("fixture"))).unwrap();
    let before = store.list().unwrap().pop().unwrap();
    let rename = SavedConnection::new(before.connection().clone(), "Renamed".into()).unwrap();
    store.save(&rename, None).unwrap();
    assert_eq!(
        store.list().unwrap().as_slice(),
        std::slice::from_ref(&rename)
    );
    assert!(store.read(before.connection()).is_ok());
    store.save(&rename, Some(&secret("next"))).unwrap();
    assert_eq!(store.save(&before, None), Err(StoreError::OtherConnection));
    assert_eq!(
        store.remove_saved(&before),
        Err(StoreError::OtherConnection)
    );
    let after = store.list().unwrap().pop().unwrap();
    assert_eq!(after.name(), "Renamed");
    store.remove_saved(&after).unwrap();
    assert!(store.list().unwrap().is_empty());
}
