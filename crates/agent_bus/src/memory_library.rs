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
    io::Read,
    path::{Path, PathBuf},
};

pub(crate) const FEATURE: &str = "shared_memory_v1";
pub(crate) const SCOPED_FEATURE: &str = "shared_memory_v2";
pub(crate) const SKILL: &str = include_str!("../skills/warpai-ember/SKILL.md");
pub(crate) const SEARCH_LIMIT: usize = 8;
const MAX_BRIEF_BYTES: usize = 750;
const MAX_BRIEF_NOTES: usize = 5;
const MAX_IMPORT_BYTES: usize = 1024 * 1024;

#[derive(Clone, Copy, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum MemoryScope {
    Global,
    Project,
}

#[derive(Clone, Copy, Default, Deserialize, Serialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SearchScope {
    Project,
    Global,
    #[default]
    Both,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Import {
    note: Vec<Note>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Note {
    key: String,
    #[serde(default)]
    project: Option<String>,
    title: String,
    body: String,
    #[serde(default)]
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

fn valid_key(key: &str) -> bool {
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

/// Import is an explicit OS-account action. No equivalent Agent MCP operation exists.
pub fn import(directory: &Path, source: &Path) -> Result<usize> {
    let mut input = String::new();
    fs::File::open(source)?
        .take(MAX_IMPORT_BYTES as u64 + 1)
        .read_to_string(&mut input)?;
    ensure!(
        input.len() <= MAX_IMPORT_BYTES,
        crate::capacity_exceeded("Memory import exceeds 1 MiB")
    );
    let input: Import =
        toml::from_str(&input).map_err(|_| crate::invalid_input("Invalid memory TOML"))?;
    validate(&input.note)?;

    fs::create_dir_all(directory)?;
    let mut connection = connect(&library_path(directory))?;
    connection.immediate_transaction(|connection| {
        connection.batch_execute(
            "CREATE TABLE IF NOT EXISTS curated_memory (
                project TEXT NOT NULL, key TEXT NOT NULL, title TEXT NOT NULL,
                body TEXT NOT NULL, digest TEXT NOT NULL, search_text TEXT NOT NULL,
                brief TEXT, position INTEGER NOT NULL, PRIMARY KEY (project, key)
             );
             DELETE FROM curated_memory;",
        )?;
        for (position, note) in input.note.iter().enumerate() {
            let digest = format!(
                "{:x}",
                Sha256::digest(serde_json::to_vec(&(&note.title, &note.body))?)
            );
            diesel::sql_query("INSERT INTO curated_memory VALUES (?, ?, ?, ?, ?, ?, ?, ?)")
                .bind::<Text, _>(note.project.as_deref().unwrap_or_default())
                .bind::<Text, _>(&note.key)
                .bind::<Text, _>(&note.title)
                .bind::<Text, _>(&note.body)
                .bind::<Text, _>(digest)
                .bind::<Text, _>(
                    format!("{}\n{}\n{}", note.key, note.title, note.body).to_lowercase(),
                )
                .bind::<diesel::sql_types::Nullable<Text>, _>(note.brief.as_deref())
                .bind::<Integer, _>(position as i32)
                .execute(connection)?;
        }
        Ok(input.note.len())
    })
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
         ORDER BY (project = ''), position LIMIT ?",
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
        valid_key(key) && digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit()),
        crate::invalid_input("Invalid memory reference")
    );
    let project = match scope {
        MemoryScope::Global => "",
        MemoryScope::Project => project,
    };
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
