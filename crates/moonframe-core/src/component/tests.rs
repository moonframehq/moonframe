use super::*;

#[test]
fn overlays_share_inherited_sources_without_sharing_overrides() -> std::io::Result<()> {
    let dir = tempfile::tempdir()?;
    let common = dir.path().join("common.luau");
    let local = dir.path().join("local.luau");
    std::fs::write(&common, "-- shared")?;
    std::fs::write(&local, "-- local")?;
    let base = Library::read(BTreeMap::from([
        ("icon".into(), common.clone()),
        ("row".into(), common.clone()),
    ]));
    let overlay = base.with(BTreeMap::from([("row".into(), local.clone())]));
    assert!(Arc::ptr_eq(&base.sources["icon"], &overlay.sources["icon"]));
    assert_eq!(base.path("row"), Some(common));
    assert_eq!(overlay.path("row"), Some(local));
    assert!(!Arc::ptr_eq(&base.sources["row"], &overlay.sources["row"]));
    Ok(())
}
