//! Owner-published memory shared by the project brokers of one account.
use anyhow::{ensure, Result};
use diesel::{
    connection::SimpleConnection,
    prelude::*,
    sql_types::{Integer, Text},
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

pub(crate) const FEATURE: &str = "shared_memory_v1";
pub const MANAGEMENT_FEATURE: &str = "memory_management_v1";
pub(crate) const SCOPED_FEATURE: &str = "shared_memory_v2";
pub(crate) const SKILL: &str = include_str!("../skills/warpai-ember/SKILL.md");
pub(crate) const SEARCH_LIMIT: usize = 8;
pub(crate) const PAGE_SIZE: usize = 16;
const MAX_BRIEF_BYTES: usize = 750;
const MAX_BRIEF_NOTES: usize = 5;
// A full managed library can contain 32 MiB of bodies before TOML escaping.
const MAX_SNAPSHOT_BYTES: usize = 256 * 1024 * 1024;
const MAX_MANAGED_NOTES: i32 = 4096;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MemoryScope {
    Global,
    Project,
}

impl MemoryScope {
    fn project(self, project: &str) -> &str {
        match self {
            Self::Global => "",
            Self::Project => project,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MemorySource {
    Finding,
    Curated,
}

#[derive(Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct MemoryCursor {
    pub source: MemorySource,
    pub key: String,
}

#[derive(Clone, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(tag = "source", rename_all = "snake_case", deny_unknown_fields)]
pub enum MemoryTarget {
    Finding { version: u64 },
    Curated { digest: String },
}

#[derive(Deserialize, Serialize)]
pub struct MemoryItem {
    pub key: String,
    pub title: String,
    pub preview: String,
    pub pinned: bool,
    pub target: MemoryTarget,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<crate::context::ContextRef>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_task: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
}

impl MemoryItem {
    pub(crate) fn cursor(&self) -> MemoryCursor {
        MemoryCursor {
            source: match self.target {
                MemoryTarget::Finding { .. } => MemorySource::Finding,
                MemoryTarget::Curated { .. } => MemorySource::Curated,
            },
            key: self.key.clone(),
        }
    }
}

#[derive(Deserialize, Serialize)]
pub struct MemoryPage {
    pub entries: Vec<MemoryItem>,
    pub cursor: Option<MemoryCursor>,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SearchScope {
    Project,
    Global,
    #[default]
    Both,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    note: Vec<Note>,
}

#[derive(Deserialize, Serialize, QueryableByName)]
#[serde(deny_unknown_fields)]
struct Note {
    #[diesel(sql_type = Text)]
    key: String,
    #[diesel(sql_type = diesel::sql_types::Nullable<Text>)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    project: Option<String>,
    #[diesel(sql_type = Text)]
    title: String,
    #[diesel(sql_type = Text)]
    body: String,
    #[diesel(sql_type = diesel::sql_types::Nullable<Text>)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    brief: Option<String>,
}

#[derive(QueryableByName)]
struct NoteRow {
    #[diesel(sql_type = Text)]
    project: String,
    #[diesel(sql_type = Text)]
    key: String,
    #[diesel(sql_type = Text)]
    title: String,
    #[diesel(sql_type = Text)]
    body: String,
    #[diesel(sql_type = Text)]
    digest: String,
}

#[derive(QueryableByName)]
struct BriefRow {
    #[diesel(sql_type = Text)]
    brief: String,
}

pub(crate) fn library_path(directory: &Path) -> PathBuf {
    directory.join("shared-memory.sqlite")
}

fn connect(path: &Path) -> Result<SqliteConnection> {
    drop(crate::companion::identity::private_file(path)?);
    let mut connection = SqliteConnection::establish(
        path.to_str()
            .ok_or_else(|| crate::invalid_input("Memory library path must be UTF-8"))?,
    )?;
    connection.batch_execute("PRAGMA busy_timeout=1500;")?;
    Ok(connection)
}

pub(crate) fn open(path: Option<&Path>) -> Result<Option<SqliteConnection>> {
    let Some(path) = path else { return Ok(None) };
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(Some(connect(path)?)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn valid_key(key: &str) -> bool {
    !key.is_empty()
        && key.len() <= 80
        && key
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
}

fn validate_brief(notes: &[&str]) -> Result<()> {
    ensure!(
        notes.len() <= MAX_BRIEF_NOTES && serde_json::to_vec(notes)?.len() <= MAX_BRIEF_BYTES,
        crate::capacity_exceeded(
            "Combined global and project memory brief exceeds five notes or 750 bytes"
        )
    );
    Ok(())
}

fn validate(notes: &[Note]) -> Result<()> {
    let mut briefs = HashMap::<&str, Vec<&str>>::new();
    let mut keys = std::collections::HashSet::new();
    for note in notes {
        let project = note.project.as_deref().unwrap_or_default();
        ensure!(
            valid_key(&note.key)
                && keys.insert((project, note.key.as_str()))
                && note
                    .project
                    .as_ref()
                    .is_none_or(|project| !project.trim().is_empty()
                        && project.len() <= 4096
                        && !project.chars().any(char::is_control))
                && !note.title.trim().is_empty()
                && note.title.len() <= crate::MAX_SUBJECT
                && !note.title.chars().any(char::is_control)
                && !note.body.trim().is_empty()
                && note.body.len() <= 8 * 1024
                && !note.body.contains('\0'),
            crate::invalid_input("Invalid or duplicate curated memory note")
        );
        if let Some(brief) = &note.brief {
            ensure!(
                !brief.trim().is_empty() && !brief.chars().any(char::is_control),
                crate::invalid_input("A fixed memory note must be one nonempty line")
            );
            briefs.entry(project).or_default().push(brief);
        }
    }
    let global = briefs.remove("").unwrap_or_default();
    validate_brief(&global)?;
    for project in briefs.values_mut() {
        project.extend(&global);
        validate_brief(project)?;
    }
    Ok(())
}

/// Replacing the entire library is an explicit OS-account action.
pub fn import(directory: &Path, source: &Path) -> Result<usize> {
    let metadata = fs::metadata(source)?;
    ensure!(metadata.is_file(), crate::invalid_input("Memory import requires a file"));
    ensure!(
        metadata.len() <= MAX_SNAPSHOT_BYTES as u64,
        crate::capacity_exceeded("Memory backup exceeds 256 MiB")
    );
    let mut input = String::new();
    fs::File::open(source)?
        .take(MAX_SNAPSHOT_BYTES as u64 + 1)
        .read_to_string(&mut input)?;
    ensure!(
        input.len() <= MAX_SNAPSHOT_BYTES,
        crate::capacity_exceeded("Memory backup exceeds 256 MiB")
    );
    let input: Snapshot =
        toml::from_str(&input).map_err(|_| crate::invalid_input("Invalid memory TOML"))?;
    validate(&input.note)?;

    fs::create_dir_all(directory)?;
    let mut connection = connect(&library_path(directory))?;
    connection.immediate_transaction(|connection| {
        ensure_table(connection)?;
        connection.batch_execute("DELETE FROM curated_memory;")?;
        for (position, note) in input.note.iter().enumerate() {
            insert(connection, note, position as i32, None)?;
        }
        Ok(input.note.len())
    })
}

/// Writes a portable, owner-selected backup without overwriting a file.
pub fn export(directory: &Path, destination: &Path) -> Result<usize> {
    let note = if let Some(mut connection) = open(Some(&library_path(directory)))? {
        ensure_table(&mut connection)?;
        diesel::sql_query(
            "SELECT key, NULLIF(project, '') AS project, title, body, brief
             FROM curated_memory ORDER BY position, project, key",
        )
        .load::<Note>(&mut connection)?
    } else {
        Vec::new()
    };
    let count = note.len();
    let snapshot = toml::to_string(&Snapshot { note })?;
    ensure!(
        snapshot.len() <= MAX_SNAPSHOT_BYTES,
        crate::capacity_exceeded("Memory backup exceeds 256 MiB")
    );
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(snapshot.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist_noclobber(destination).map_err(|error| error.error)?;
    Ok(count)
}

fn ensure_table(connection: &mut SqliteConnection) -> Result<()> {
    connection.batch_execute(
        "CREATE TABLE IF NOT EXISTS curated_memory (
            project TEXT NOT NULL, key TEXT NOT NULL, title TEXT NOT NULL,
            body TEXT NOT NULL, digest TEXT NOT NULL, search_text TEXT NOT NULL,
            brief TEXT, position INTEGER NOT NULL, PRIMARY KEY (project, key)
         );",
    )?;
    Ok(())
}

fn insert(
    connection: &mut SqliteConnection, note: &Note, position: i32, generation: Option<uuid::Uuid>,
) -> Result<String> {
    let digest = format!("{:x}", Sha256::digest(serde_json::to_vec(
        &(&note.title, &note.body, &note.brief, generation),
    )?));
    diesel::sql_query("INSERT INTO curated_memory VALUES (?, ?, ?, ?, ?, ?, ?, ?)")
        .bind::<Text, _>(note.project.as_deref().unwrap_or_default())
        .bind::<Text, _>(&note.key)
        .bind::<Text, _>(&note.title)
        .bind::<Text, _>(&note.body)
        .bind::<Text, _>(&digest)
        .bind::<Text, _>(format!("{}\n{}\n{}", note.key, note.title, note.body).to_lowercase())
        .bind::<diesel::sql_types::Nullable<Text>, _>(note.brief.as_deref())
        .bind::<Integer, _>(position)
        .execute(connection)?;
    Ok(digest)
}

pub(crate) fn add(
    path: Option<&Path>, project: &str, scope: MemoryScope, key: &str, title: &str, body: &str,
) -> Result<Value> {
    let path = path.ok_or_else(unavailable)?;
    let note = Note {
        project: (scope == MemoryScope::Project).then(|| project.into()),
        key: key.to_owned(),
        title: title.to_owned(),
        body: body.to_owned(),
        brief: None,
    };
    validate(std::slice::from_ref(&note))?;
    let mut connection = connect(path)?;
    ensure_table(&mut connection)?;
    #[derive(QueryableByName)]
    struct Count {
        #[diesel(sql_type = Integer)]
        count: i32,
    }
    let digest = connection.immediate_transaction(|connection| {
        let count = diesel::sql_query("SELECT count(*) AS count FROM curated_memory")
            .get_result::<Count>(connection)?.count;
        ensure!(count < MAX_MANAGED_NOTES, crate::capacity_exceeded("The memory library has reached its storage limit"));
        // A reference from before deletion must not match a recreated note with identical text.
        insert(connection, &note, i32::MAX, Some(uuid::Uuid::new_v4()))
    }).map_err(|error| {
        if matches!(error.downcast_ref::<diesel::result::Error>(),
            Some(diesel::result::Error::DatabaseError(diesel::result::DatabaseErrorKind::UniqueViolation, _)))
        {
            crate::domain("memory_exists", "A note already uses this memory key in this scope", false, None)
        } else {
            error
        }
    })?;
    Ok(json!({"scope":scope,"key":key,"digest":digest}))
}

pub(crate) fn list(
    connection: &mut SqliteConnection, project: &str, scope: MemoryScope, after: &str,
) -> Result<Vec<MemoryItem>> {
    #[derive(QueryableByName)]
    struct ListRow {
        #[diesel(embed)]
        note: NoteRow,
        #[diesel(sql_type = diesel::sql_types::Bool)]
        pinned: bool,
    }
    let rows = diesel::sql_query(
        "SELECT project, key, title, body, digest, (brief IS NOT NULL) AS pinned
         FROM curated_memory WHERE project=? AND key>? ORDER BY key LIMIT ?",
    )
    .bind::<Text, _>(scope.project(project))
    .bind::<Text, _>(after)
    .bind::<Integer, _>(PAGE_SIZE as i32 + 1)
    .load::<ListRow>(connection)?;
    Ok(rows.into_iter().map(|row| MemoryItem {
        key: row.note.key,
        title: row.note.title,
        preview: preview(&row.note.body),
        pinned: row.pinned,
        target: MemoryTarget::Curated { digest: row.note.digest },
        reference: None,
        source_task: None,
        author: None,
    }).collect())
}

pub(crate) fn delete(
    connection: &mut SqliteConnection, project: &str, scope: MemoryScope,
    key: &str, digest: &str, operator: bool,
) -> Result<()> {
    ensure!(valid_key(key) && valid_digest(digest), crate::invalid_input("Invalid memory reference"));
    let count = diesel::sql_query(
        "DELETE FROM curated_memory WHERE project=? AND key=? AND digest=? AND (brief IS NULL OR ?)",
    )
    .bind::<Text, _>(scope.project(project))
    .bind::<Text, _>(key)
    .bind::<Text, _>(digest)
    .bind::<diesel::sql_types::Bool, _>(operator)
    .execute(connection)?;
    ensure!(count == 1, crate::domain(
        "memory_delete_refused", "Memory changed, is unavailable, or requires its owner to delete", false, None,
    ));
    Ok(())
}

fn valid_digest(digest: &str) -> bool {
    digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub(crate) fn brief(connection: &mut SqliteConnection, project: &str) -> Result<Vec<String>> {
    let rows = diesel::sql_query(
        "SELECT brief FROM curated_memory WHERE project IN ('', ?) AND brief IS NOT NULL
         ORDER BY (project != ''), position LIMIT 6",
    )
    .bind::<Text, _>(project)
    .load::<BriefRow>(connection)?;
    let notes: Vec<_> = rows.into_iter().map(|row| row.brief).collect();
    validate_brief(&notes.iter().map(String::as_str).collect::<Vec<_>>())?;
    Ok(notes)
}

pub(crate) fn preview(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .filter(|character| !character.is_control())
        .take(160)
        .collect()
}

pub(crate) fn search(
    connection: &mut SqliteConnection,
    project: &str,
    query: &str,
    scope: SearchScope,
) -> Result<Vec<Value>> {
    let rows = diesel::sql_query(
        "SELECT project, key, title, body, digest FROM curated_memory
         WHERE (project = ? OR project = ?) AND instr(search_text, ?) > 0
         ORDER BY (project = ''), position, key LIMIT ?",
    )
    .bind::<diesel::sql_types::Nullable<Text>, _>(
        (!matches!(scope, SearchScope::Project)).then_some(""),
    )
    .bind::<diesel::sql_types::Nullable<Text>, _>(
        (!matches!(scope, SearchScope::Global)).then_some(project),
    )
    .bind::<Text, _>(query)
    .bind::<Integer, _>(SEARCH_LIMIT as i32)
    .load::<NoteRow>(connection)?;
    Ok(rows.into_iter().map(|row| {
        let scope = if row.project.is_empty() { MemoryScope::Global } else { MemoryScope::Project };
        json!({"scope":scope,"key":row.key,"title":row.title,"digest":row.digest,"preview":preview(&row.body)})
    }).collect())
}

pub(crate) fn get(
    connection: &mut SqliteConnection,
    project: &str,
    scope: MemoryScope,
    key: &str,
    digest: &str,
) -> Result<Value> {
    ensure!(
        valid_key(key) && valid_digest(digest),
        crate::invalid_input("Invalid memory reference")
    );
    let project = scope.project(project);
    let row = diesel::sql_query(
        "SELECT project, key, title, body, digest FROM curated_memory WHERE project=? AND key=? AND digest=?",
    )
    .bind::<Text, _>(project)
    .bind::<Text, _>(key)
    .bind::<Text, _>(digest)
    .get_result::<NoteRow>(connection)
    .optional()?
    .ok_or_else(unavailable)?;
    Ok(json!({"scope":scope,"key":row.key,"title":row.title,"digest":row.digest,"body":row.body}))
}

pub(crate) fn unavailable() -> anyhow::Error {
    crate::domain(
        "not_found",
        "Memory reference is unavailable; search again",
        false,
        None,
    )
}

#[cfg(test)]
#[path = "memory_library_tests.rs"]
mod tests;
