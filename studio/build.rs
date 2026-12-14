#[path = "locales/compiler.rs"]
mod i18n;
use std::{env, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=assets/system.log.json");
    let spec: serde_json::Value = serde_json::from_str(include_str!("assets/system.log.json"))
        .expect("valid R3 action definition");
    let field = &spec["fields"][0];
    assert_eq!(field["key"], "message");
    assert_eq!(field["direction"], "inputs");
    assert_eq!(spec["id"], "system.log");
    assert_eq!(spec["version"], 1);
    assert_eq!(field["type"], "Text");
    assert_eq!(field["required"], true);
    assert_eq!(spec["icon"], "terminal");
    let metadata = format!(
        "pub const LOG_ID: &str = {:?};\npub const LOG_NAME: &str = {:?};\npub const LOG_SEARCH_TERMS: &[&str] = &{:?};\npub const MESSAGE_LABEL: &str = {:?};\npub const LOG_VERSION: u32 = {};\npub const LOG_VI: &str = {:?};\npub const MESSAGE_VI: &str = {:?};\n",
        spec["id"].as_str().expect("R3 action ID"),
        spec["title"]["en-US"].as_str().expect("R3 action name"),
        spec["aliases"]
            .as_array()
            .expect("R3 action aliases")
            .iter()
            .map(|alias| alias.as_str().expect("R3 action alias"))
            .chain([
                spec["title"]["vi-VN"]
                    .as_str()
                    .expect("R3 Vietnamese action name"),
                spec["help"]["en-US"].as_str().expect("R3 action hint"),
                spec["help"]["vi-VN"]
                    .as_str()
                    .expect("R3 Vietnamese action hint"),
            ])
            .collect::<Vec<_>>(),
        field["label"]["en-US"].as_str().expect("R3 field label"),
        spec["version"].as_u64().expect("R3 action version"),
        spec["title"]["vi-VN"].as_str().unwrap(),
        field["label"]["vi-VN"].as_str().unwrap(),
    );
    let out = env::var_os("OUT_DIR").expect("Cargo OUT_DIR");
    println!("cargo:rerun-if-changed=locales/compiler.rs");
    println!("cargo:rerun-if-changed=locales/en.json");
    println!("cargo:rerun-if-changed=locales/vi.json");
    let messages = i18n::compile(
        &fs::read_to_string("locales/en.json").expect("read English resources"),
        &fs::read_to_string("locales/vi.json").expect("read Vietnamese resources"),
    )
    .expect("valid Studio translation resources");
    fs::write(Path::new(&out).join("messages.rs"), messages).expect("write Studio resources");
    fs::write(Path::new(&out).join("log_metadata.rs"), metadata).expect("write action metadata");

    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=assets/lensweft.ico");
        println!("cargo:rerun-if-changed=assets/studio.rc");
        // gpui_platform already links GPUI's PerMonitorV2 application manifest.
        embed_resource::compile(
            "assets/studio.rc",
            embed_resource::ParamsIncludeDirs(["assets"]),
        )
        .manifest_required()
        .expect("embed the Studio application icon");
    }
}
