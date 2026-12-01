use super::*;

#[test]
fn import_shares_global_notes_and_preserves_the_previous_library_on_error() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("memory.toml");
    let manifest = r#"
        [[note]]
        key = "global"
        title = "User preferences"
        body = "Use Chinese for conversation. SQLite 记忆."
        brief = "Communicate in Chinese."

        [[note]]
        key = "project"
        project = "/project"
        title = "Project preferences"
        body = "Use Rust for this application's Agent Bus. SQLite 记忆."
        brief = "Use Rust."

        [[note]]
        key = "background"
        project = "/project"
        title = "Troubleshooting"
        body = "Historical troubleshooting details. SQLite 记忆."
    "#;
    fs::write(&source, manifest).unwrap();
    assert_eq!(import(directory.path(), &source).unwrap(), 3);
    let database = library_path(directory.path());
    let mut connection = open(Some(&database)).unwrap().unwrap();
    assert_eq!(
        brief(&mut connection, "/other").unwrap(),
        ["Communicate in Chinese."]
    );
    assert_eq!(
        brief(&mut connection, "/project").unwrap(),
        ["Communicate in Chinese.", "Use Rust."]
    );

    let own = search(
        &mut connection,
        "/project",
        "sqlite 记忆",
        SearchScope::Both,
    )
    .unwrap();
    assert_eq!(own.len(), 3);
    let project = search(
        &mut connection,
        "/project",
        "sqlite 记忆",
        SearchScope::Project,
    )
    .unwrap();
    assert_eq!(project.len(), 2);
    assert!(project.iter().all(|note| note["scope"] == "project"));
    let global = search(
        &mut connection,
        "/project",
        "sqlite 记忆",
        SearchScope::Global,
    )
    .unwrap();
    assert_eq!(global.len(), 1);
    assert_eq!(global[0]["scope"], "global");
    let foreign = search(&mut connection, "/other", "sqlite 记忆", SearchScope::Both).unwrap();
    assert_eq!(foreign.len(), 1);
    assert_eq!(foreign[0]["scope"], "global");
    let hit = own.iter().find(|hit| hit["key"] == "project").unwrap();
    let digest = hit["digest"].as_str().unwrap();
    let record = get(
        &mut connection,
        "/project",
        MemoryScope::Project,
        "project",
        digest,
    )
    .unwrap();
    assert!(record["body"].as_str().unwrap().contains("Agent Bus"));
    assert!(get(
        &mut connection,
        "/other",
        MemoryScope::Project,
        "project",
        digest
    )
    .is_err());

    let invalid = manifest.replace("Use Rust.", &"记".repeat(250));
    fs::write(&source, invalid).unwrap();
    assert!(import(directory.path(), &source).is_err());
    assert_eq!(brief(&mut connection, "/project").unwrap().len(), 2);
    fs::write(&source, "# Accidental empty file").unwrap();
    assert!(import(directory.path(), &source).is_err());

    fs::write(&source, manifest.replace("Agent Bus", "terminal")).unwrap();
    assert_eq!(import(directory.path(), &source).unwrap(), 3);
    assert!(get(
        &mut connection,
        "/project",
        MemoryScope::Project,
        "project",
        digest
    )
    .is_err());
    fs::write(&source, "note = []").unwrap();
    assert_eq!(import(directory.path(), &source).unwrap(), 0);
    assert!(brief(&mut connection, "/project").unwrap().is_empty());
}

#[test]
fn brief_bound_includes_json_escaping_and_note_count() {
    assert!(validate_brief(&[&"字".repeat(248)]).is_ok());
    assert!(validate_brief(&[&"字".repeat(249)]).is_err());
    assert!(validate_brief(&[&"\"".repeat(374)]).is_err());
    assert!(validate_brief(&["A"; 6]).is_err());
}
