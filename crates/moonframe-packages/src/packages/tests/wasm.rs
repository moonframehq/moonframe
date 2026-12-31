use {
    crate::packages::{
        install,
        tests::{commit, counter, repo, yes},
        update,
    },
    std::fs,
};

pub(in crate::packages) const WASM_CRATE: &str = "[package]\nname = 'test-provider'\nversion = '0.1.0'\nedition = '2024'\n[lib]\ncrate-type = ['cdylib']\n[workspace]\n";

/// A real provider with pinned dependencies, portable to a temporary repository.
pub(in crate::packages) fn wasm_source() -> String {
    include_str!("../../../../../app/providers/system/src/lib.rs")
        .replace("../../../wit/provider.wit", "provider.wit")
}
pub(in crate::packages) const WASM_MANIFEST: &str =
    include_str!("../../../../../app/providers/system/Cargo.toml");
pub(in crate::packages) const WASM_LOCK: &str =
    include_str!("../../../../../app/providers/system/Cargo.lock");
pub(in crate::packages) const WIT: &str = include_str!("../../../../../wit/provider.wit");

#[test]
fn a_package_rejects_malformed_wasm_and_native_binaries() {
    let dir = tempfile::tempdir().unwrap();
    let user = dir.path().join("user");
    let provider = "kind = \"wasm\"\n";
    let remote = repo(dir.path(), "meter", &[
        ("mods/meter/main.luau", &counter("load")),
        ("providers/load/provider.toml", provider),
        ("providers/load/provider.wasm", "\0asm"),
    ]);
    let problem = install(&user, remote.to_str().unwrap(), &yes).unwrap_err();
    assert!(
        problem.contains("providers/load/provider.wasm"),
        "{problem}"
    );

    // Nor an executable a process could run, under any name.
    fs::remove_file(remote.join("providers/load/provider.wasm")).unwrap();
    commit(
        &remote,
        &[
            (
                "providers/load/provider.toml",
                "kind = \"process\"\ncommand = [\"./tool\"]\n",
            ),
            ("providers/load/tool", "\u{7f}ELF\0\0\0"),
        ],
        "Tool",
    );
    let problem = install(&user, remote.to_str().unwrap(), &yes).unwrap_err();
    assert!(problem.contains("providers/load/tool"), "{problem}");
    assert!(!user.join("packages/local/meter").exists());

    // Nor one named like an image.
    fs::rename(remote.join("providers/load/tool"), remote.join("icon.png")).unwrap();
    commit(&remote, &[], "Disguised");
    let problem = install(&user, remote.to_str().unwrap(), &yes).unwrap_err();
    assert!(problem.contains("icon.png"), "{problem}");

    // Source, and images, are fine; a wasm crate is built, as the user.
    fs::write(remote.join("icon.png"), b"\x89PNG\r\n\x1a\n\0\0").unwrap();
    commit(
        &remote,
        &[
            ("providers/load/provider.toml", provider),
            ("providers/load/Cargo.toml", WASM_MANIFEST),
            ("providers/load/Cargo.lock", WASM_LOCK),
            ("providers/load/provider.wit", WIT),
            ("providers/load/src/lib.rs", &wasm_source()),
        ],
        "Source",
    );
    let (_, contents) = install(&user, remote.to_str().unwrap(), &yes).unwrap();
    let trusted: Vec<String> = contents
        .trusted()
        .map(|(name, how)| format!("{name}: {how}"))
        .collect();
    assert_eq!(trusted, ["load: built with Cargo, with your access"]);

    // An update that adds a binary is refused, and the package stays put.
    commit(
        &remote,
        &[("providers/load/provider.wasm", "\0asm")],
        "Prebuilt",
    );
    let updated = update(&user, None, &[], &yes).unwrap();
    assert!(
        matches!(&updated[0].1, Err(problem) if problem.contains("provider.wasm")),
        "{updated:?}"
    );
    assert!(
        !user
            .join("packages/local/meter/providers/load/provider.wasm")
            .exists()
    );
}
