//! Local projection for already authenticated, completed local turns.
//! OSC notifications must never be converted directly into these records.
#[cfg(not(target_family = "wasm"))]
mod runtime;
pub(crate) use runtime::prepare_guest;
#[cfg(not(target_family = "wasm"))]
pub use runtime::{
    diary_enabled, generation, generation_for, guest_run, installed_agents, library, run,
    select_agent, selections, set_diary, set_enabled,
};
mod claude_journal;

pub const PROGRAMS: &[&[&str]] = &[
    &["claude"],
    &["gemini"],
    &["codex"],
    &["amp"],
    &["droid"],
    &["opencode"],
    &["copilot"],
    &["pi"],
    &["omp"],
    &["auggie"],
    &["agent", "cursor-agent"],
    &["goose"],
    &["hermes", "hermes-agent"],
    &["vibe", "vibe-acp"],
    &["agy"],
    &["grok"],
    &["dsh", "dsh-tui"],
    #[cfg(windows)]
    &["commandcode"],
    #[cfg(not(windows))]
    &["commandcode", "cmd"],
    &["qoder", "qodercli", "qoder-cli"],
    &["qoder-cn", "qodercn", "qoderclicn"],
    &["trae", "traecn", "trae-cli", "traecn-cli", "traecli"],
];

use chrono::{DateTime, FixedOffset, NaiveDate};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fmt::Write;
use std::fs;
use std::io::{self, Write as _};
use std::path::Path;
use tempfile::NamedTempFile;

pub(crate) struct Completed<'a> {
    pub generation: u64,
    pub account: &'a str,
    pub project: &'a str,
    pub provider: &'a str,
    pub profile: &'a str,
    pub session: &'a str,
    pub turn: &'a str,
    pub at: DateTime<FixedOffset>,
    pub user: &'a str,
    pub assistant: &'a str,
}

fn key(parts: &[&str]) -> String {
    let mut hash = Sha256::new();
    for part in parts {
        hash.update((part.len() as u64).to_be_bytes());
        hash.update(part.as_bytes());
    }
    format!("{:x}", hash.finalize())
}

#[derive(Serialize, Deserialize)]
struct Pair {
    at: DateTime<FixedOffset>,
    user: String,
    assistant: String,
}

#[derive(Serialize, Deserialize)]
struct Session {
    project: String,
    turns: BTreeMap<String, Pair>,
}

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Journal {
    generation: Option<u64>,
    days: BTreeMap<NaiveDate, BTreeMap<String, BTreeMap<String, Session>>>,
}

impl Journal {
    // The caller allocates a fresh generation before any new prompt starts.
    pub fn consent(&mut self, generation: Option<u64>) {
        self.generation = generation;
    }

    pub fn record(&mut self, event: Completed<'_>, sensitive: impl Fn(&str) -> bool) -> bool {
        let e = event;
        if self.generation != Some(e.generation)
            || !e
                .provider
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            || [
                e.provider,
                e.account,
                e.project,
                e.profile,
                e.session,
                e.turn,
                e.user,
                e.assistant,
            ]
            .iter()
            .any(|s| s.trim().is_empty() || s.len() > 1024 * 1024)
        {
            return false;
        }
        let id = key(&[e.account, e.project, e.provider, e.profile, e.session]);
        let turn = key(&[&id, e.turn]);
        if self.days.values().any(|day| {
            day.get(e.provider)
                .and_then(|sessions| sessions.get(&id))
                .is_some_and(|s| s.turns.contains_key(&turn))
        }) {
            return false;
        }
        let clean = |text: &str| {
            if sensitive(text) {
                "Sensitive content omitted.".to_owned()
            } else {
                text.to_owned()
            }
        };
        let session = self
            .days
            .entry(e.at.date_naive())
            .or_default()
            .entry(e.provider.to_owned())
            .or_default()
            .entry(id)
            .or_insert_with(|| Session {
                project: clean(e.project).replace(['\r', '\n'], " "),
                turns: BTreeMap::new(),
            });
        session.turns.insert(
            turn,
            Pair {
                at: e.at,
                user: clean(e.user),
                assistant: clean(e.assistant),
            },
        );
        true
    }

    pub fn render(&self, date: NaiveDate, missing: &[&str]) -> BTreeMap<String, String> {
        let mut files = BTreeMap::new();
        let mut daily = format!("# {date}\n");
        if !missing.is_empty() {
            writeln!(daily, "\nPartial coverage. Missing {}", missing.join(", ")).unwrap();
        }
        if let Some(day) = self.days.get(&date) {
            for (provider, sessions) in day {
                let mut body = format!("# {provider} · {date}\n");
                for (id, session) in sessions {
                    writeln!(
                        body,
                        "\n<a id=\"s-{id}\"></a>\n\n## {} · {}\n",
                        session.project,
                        &id[..12]
                    )
                    .unwrap();
                    writeln!(
                        daily,
                        "\n- [{provider} · {}](../../../Journal/{}/{provider}_{date}.md#s-{id}) ({} turns)",
                        &id[..12],
                        date.format("%Y/%m"),
                        session.turns.len()
                    )
                    .unwrap();
                    let mut pairs: Vec<_> = session.turns.iter().collect();
                    pairs.sort_by_key(|(_, p)| p.at);
                    for (turn, p) in pairs {
                        writeln!(body,"<!-- turn {turn} -->\n### {}\n\n**User**\n\n{}\n\n**Assistant**\n\n{}\n",p.at.format("%T %:z"),p.user,p.assistant).unwrap();
                        let excerpt = |s: &str| {
                            s.chars()
                                .take(100)
                                .collect::<String>()
                                .replace(['\r', '\n'], " ")
                        };
                        writeln!(
                            daily,
                            "  - {} → {}",
                            excerpt(&p.user),
                            excerpt(&p.assistant)
                        )
                        .unwrap();
                    }
                }
                files.insert(format!("{provider}.md"), body);
            }
        }
        files.insert("Daily.md".into(), daily);
        files
    }
}

// Called under the account writer lock in an owner-only, validated day directory.
pub(crate) fn publish(path: &Path, expected: Option<[u8; 32]>, body: &str) -> io::Result<[u8; 32]> {
    let digest = |b: &[u8]| -> [u8; 32] { Sha256::digest(b).into() };
    let next = digest(body.as_bytes());
    let previous = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Some(digest(&fs::read(path)?)),
        Ok(_) => return Err(io::ErrorKind::InvalidInput.into()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    if previous == Some(next) {
        return Ok(next);
    }
    let mut tmp = NamedTempFile::new_in(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    tmp.write_all(body.as_bytes())?;
    tmp.as_file().sync_all()?;
    if previous != expected {
        tmp.persist_noclobber(path.with_extension("recovery.md"))?;
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    if previous.is_none() {
        tmp.persist_noclobber(path)?;
    } else {
        tmp.persist(path)?;
    }
    if digest(&fs::read(path)?) != next {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(next)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    pub(crate) fn pair(turn: &'static str) -> Completed<'static> {
        Completed {
            generation: 1,
            account: "local",
            project: "project",
            provider: "codex",
            profile: "default",
            session: "s",
            turn,
            at: "2026-12-28T00:01:00+08:00".parse().unwrap(),
            user: "question",
            assistant: "answer\n```\ncode\n```",
        }
    }

    #[test]
    fn consent_replay_resume_and_isolation() {
        let mut j = Journal::default();
        let clean = |_: &str| false;
        let today = pair("1").at.date_naive();
        assert!(!j.record(pair("1"), clean));
        j.consent(Some(1));
        assert!(j.record(pair("1"), clean));
        assert!(!j.record(pair("1"), clean));
        assert!(!j.record(
            Completed {
                provider: "../other",
                ..pair("2")
            },
            clean
        ));
        assert!(j.record(
            Completed {
                assistant: "synthetic-sensitive",
                ..pair("2")
            },
            |s| s.contains("synthetic-sensitive")
        ));
        assert!(j.record(
            Completed {
                project: "other",
                ..pair("1")
            },
            clean
        ));
        j.consent(None);
        assert!(!j.record(pair("3"), clean));
        j.consent(Some(2));
        assert!(!j.record(pair("3"), clean));
        assert!(j.record(
            Completed {
                generation: 2,
                at: pair("3").at + chrono::Duration::days(1),
                ..pair("3")
            },
            clean
        ));
        let files = j.render(today, &["claude"]);
        assert!(files.values().all(|s| !s.contains("synthetic-sensitive")));
        assert!(files["Daily.md"].contains("Partial coverage"));
        assert!(files["Daily.md"].contains("Sensitive content omitted."));
        assert_eq!(files["codex.md"].matches("**User**").count(), 3);
        assert_eq!(files["codex.md"].matches("<a id").count(), 2);
        assert!(files["codex.md"].contains(pair("1").assistant));
        assert_eq!(
            j.render(today.succ_opt().unwrap(), &[])["codex.md"]
                .matches("**User**")
                .count(),
            1
        );
    }

    #[test]
    fn replay_after_crash_and_preserve_edits() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Daily.md");
        let hash = publish(&path, None, "first").unwrap();
        assert_eq!(publish(&path, None, "first").unwrap(), hash);
        let hash = publish(&path, Some(hash), "second").unwrap();
        fs::write(&path, "mine").unwrap();
        for _ in 0..2 {
            assert_eq!(
                publish(&path, Some(hash), "third").unwrap_err().kind(),
                io::ErrorKind::AlreadyExists
            );
        }
        assert_eq!(fs::read_to_string(path).unwrap(), "mine");
        assert_eq!(
            fs::read_to_string(dir.path().join("Daily.recovery.md")).unwrap(),
            "third"
        );
    }
}
