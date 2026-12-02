use super::*;

#[test]
fn memory_backup_round_trips_scopes_and_startup_order_without_overwriting() {
    let directory = tempfile::tempdir().unwrap();
    let state = directory.path().join("state");
    let restored = directory.path().join("restored");
    let empty = directory.path().join("empty.toml");
    let source = directory.path().join("source.toml");
    let backup = directory.path().join("backup.toml");
    let second_backup = directory.path().join("restored.toml");
    assert_eq!(export(&state, &empty).unwrap(), 0);
    assert_eq!(import(&restored, &empty).unwrap(), 0);

    fs::write(&source, r#"
        [[note]]
        key = "z-first"
        project = "/project"
        title = "First project note"
        body = "Use SQLite."
        brief = "First project rule."

        [[note]]
        key = "a-second"
        project = "/project"
        title = "Second project note"
        body = "Use TOML."
        brief = "Second project rule."

        [[note]]
        key = "global"
        title = "Global note"
        body = "Across projects."
        brief = "Global rule."
    "#).unwrap();
    assert_eq!(import(&state, &source).unwrap(), 3);
    let body = "第一行\nSecond line: \"quoted\".\tKeep whitespace.";
    add(
        Some(&library_path(&state)),
        "/project",
        MemoryScope::Project,
        "added",
        "Added from the panel",
        body,
    ).unwrap();

    assert_eq!(export(&state, &backup).unwrap(), 4);
    let original = fs::read(&backup).unwrap();
    assert!(export(&state, &backup).is_err());
    assert_eq!(fs::read(&backup).unwrap(), original);
    assert_eq!(import(&restored, &backup).unwrap(), 4);
    assert_eq!(export(&restored, &second_backup).unwrap(), 4);
    assert_eq!(fs::read(&second_backup).unwrap(), original);

    let mut connection = open(Some(&library_path(&restored))).unwrap().unwrap();
    assert_eq!(brief(&mut connection, "/project").unwrap(),
        ["Global rule.", "First project rule.", "Second project rule."]);
    assert_eq!(brief(&mut connection, "/other").unwrap(), ["Global rule."]);
    let items = list(&mut connection, "/project", MemoryScope::Project, "").unwrap();
    let added = items.iter().find(|item| item.key == "added").unwrap();
    let MemoryTarget::Curated { digest } = &added.target else { panic!("Curated note") };
    assert_eq!(get(&mut connection, "/project", MemoryScope::Project, "added", digest).unwrap()["body"], body);
    assert!(list(&mut connection, "/other", MemoryScope::Project, "").unwrap().is_empty());
    assert!(import(&restored, directory.path()).is_err());
    assert_eq!(brief(&mut connection, "/project").unwrap().len(), 3);
}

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

#[test]
fn managed_notes_require_exact_references_and_protect_pins() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("memory.toml");
    fs::write(&source, r#"
        [[note]]
        key = "fixed"
        title = "Pinned note"
        body = "A durable note."
        brief = "Startup note."
    "#).unwrap();
    import(directory.path(), &source).unwrap();
    let database = library_path(directory.path());
    let mut connection = open(Some(&database)).unwrap().unwrap();
    let pin = list(&mut connection, "/one", MemoryScope::Global, "").unwrap().remove(0);
    assert!(pin.pinned);
    let MemoryTarget::Curated { digest } = pin.target else { panic!("Curated pin") };
    assert!(delete(&mut connection, "/one", MemoryScope::Global, "fixed", &digest, false).is_err());
    assert_eq!(brief(&mut connection, "/one").unwrap(), ["Startup note."]);
    delete(&mut connection, "/one", MemoryScope::Global, "fixed", &digest, true).unwrap();
    assert!(brief(&mut connection, "/one").unwrap().is_empty());

    let scope = MemoryScope::Project;
    let create = || add(Some(&database), "/one", scope, "rules", "Title", "Body");
    assert!(add(Some(&database), "/one", scope, "bad key", "Title", "Body").is_err());
    let first = create().unwrap();
    let digest = first["digest"].as_str().unwrap();
    assert!(create().is_err());
    assert!(list(&mut connection, "/other", scope, "").unwrap().is_empty());
    assert!(get(&mut connection, "/one", scope, "rules", digest).is_ok());
    delete(&mut connection, "/one", scope, "rules", digest, false).unwrap();
    let recreated = create().unwrap();
    assert_ne!(recreated["digest"], digest);
    assert!(delete(&mut connection, "/one", scope, "rules", digest, false).is_err());
    assert_eq!(search(&mut connection, "/one", "body", SearchScope::Project).unwrap().len(), 1);
}
