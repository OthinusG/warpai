//! Local capture grants are independent of MCP and guest preferences.
use super::*;
use serde_json::{json, Value};

#[derive(Serialize, Deserialize)]
struct Entry {
    id: String,
    active: bool,
    contribution: Value,
}

type Entries = BTreeMap<String, Entry>;

fn entries(state: &Path) -> Result<Entries> {
    let path = state.join("agents.json");
    if path.try_exists()? {
        load(&path)
    } else {
        Ok(BTreeMap::new())
    }
}

pub fn selections() -> BTreeMap<String, bool> {
    let Some(home) = dirs::home_dir() else {
        return BTreeMap::new();
    };
    let state = home.join(".config/warpai/library/.journal");
    let on = current_generation(&state).is_some();
    entries(&state)
        .unwrap_or_default()
        .into_iter()
        .map(|(name, e)| (name, on && e.active))
        .collect()
}

pub(super) fn selected_generation(state: &Path, agent: &str) -> Option<String> {
    let master = current_generation(state)?;
    let all = entries(state).ok()?;
    let entry = all.get(agent)?;
    entry.active.then(|| key(&[&master, agent, &entry.id]))
}

pub fn generation_for(command: &str) -> Option<String> {
    selected_generation(
        &dirs::home_dir()?.join(".config/warpai/library/.journal"),
        provider(OsStr::new(command))?,
    )
}

pub fn set_enabled(on: bool) -> Result<()> {
    let state = directory(&library()?, ".journal")?;
    let home = dirs::home_dir().context("Missing home")?;
    master(&home, &state, on)
}

fn master(home: &Path, state: &Path, on: bool) -> Result<()> {
    let _lock = lock(state)?;
    if !on {
        change_consent_locked(state, false)?;
    }
    if current_generation(state).is_some() {
        return Ok(());
    }
    let mut all = entries(&state)?;
    all.retain(|agent, entry| {
        entry.active = false;
        edit(&home, agent, &entry.contribution, false).is_err()
    });
    save(&state.join("agents.json"), &all)?;
    ensure!(all.is_empty(), "Journal hook cleanup pending");
    if on {
        change_consent_locked(state, true)?;
    }
    Ok(())
}

pub fn select_agent(command: &str, on: bool) -> Result<()> {
    let home = dirs::home_dir().context("Missing home")?;
    let state = directory(&library()?, ".journal")?;
    select(&home, &state, command, on)
}

fn select(home: &Path, state: &Path, command: &str, on: bool) -> Result<()> {
    let agent = provider(OsStr::new(command)).context("Unknown agent")?;
    let _lock = lock(state)?;
    let path = state.join("agents.json");
    let mut all = entries(state)?;
    if !on {
        if let Some(entry) = all.get_mut(agent) {
            entry.active = false;
            save(&path, &all)?;
            for dir in fs::read_dir(state)? {
                let dir = dir?;
                if dir.file_type()?.is_dir()
                    && dir.file_name().to_string_lossy().starts_with("run-")
                    && load::<Launch>(&dir.path().join("launch")).is_ok_and(|v| v.provider == agent)
                {
                    discard_staged(&dir.path())?;
                }
            }
            edit(home, agent, &all[agent].contribution, false)?;
            all.remove(agent);
            save(&path, &all)?;
        }
        return Ok(());
    }
    ensure!(current_generation(state).is_some(), "Recording disabled");
    if let Some(entry) = all.get(agent) {
        ensure!(entry.active, "Finish cleanup first");
        return Ok(());
    }
    let contribution = match agent {
        "grok" | "vibe" => json!(format!(
            "\n# Warpai Journal\n{}",
            toml_hooks(agent == "grok")?
        )),
        "amp" | "opencode" => json!(key(&[&plugin(&format!("{agent}-plugin"))?])),
        "agent" => hook_settings("cursor-hooks")?,
        "codex" | "gemini" | "agy" | "droid" | "commandcode" | "trae" | "goose" | "hermes" => {
            hook_settings(&format!("{agent}-hooks"))?
        }
        _ => Value::Null,
    };
    let mut entry = Entry {
        id: uuid::Uuid::new_v4().to_string(),
        active: false,
        contribution,
    };
    if agent == "trae" && command.contains("cn") {
        entry.contribution["warpai_cn"] = json!(true);
    }
    edit(home, agent, &entry.contribution, true)?;
    entry.active = true;
    all.insert(agent.into(), entry);
    if let Err(e) = save(&path, &all) {
        let _ = edit(home, agent, &all[agent].contribution, false);
        return Err(e);
    }
    Ok(())
}

fn target(home: &Path, relative: &str) -> Result<PathBuf> {
    let mut path = home.to_path_buf();
    for part in relative.split('/') {
        path.push(part);
        ensure!(!path.is_symlink(), "Preserved symlink");
    }
    Ok(path)
}

fn update(path: &Path, old: Option<&str>, next: Option<&str>) -> Result<()> {
    ensure!(read(path)?.as_deref() == old, "Configuration changed");
    if let Some(next) = next {
        if old.is_none() {
            let dir = path.parent().context("Missing parent")?;
            fs::create_dir_all(dir)?;
            let mut tmp = NamedTempFile::new_in(dir)?;
            std::io::Write::write_all(&mut tmp, next.as_bytes())?;
            tmp.as_file().sync_all()?;
            tmp.persist_noclobber(path)?;
        } else {
            crate::setup::atomic_write(path, next.as_bytes())?;
        }
    } else if old.is_some() {
        fs::remove_file(path)?;
    }
    Ok(())
}

fn read(path: &Path) -> Result<Option<String>> {
    match path.symlink_metadata() {
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        meta => {
            let meta = meta?;
            ensure!(
                meta.is_file() && meta.len() <= 4 * LIMIT,
                "Invalid settings"
            );
            Ok(Some(fs::read_to_string(path)?))
        }
    }
}

fn edit(home: &Path, agent: &str, fragment: &Value, on: bool) -> Result<()> {
    let relative = match agent {
        "amp" => ".config/amp/plugins/warpai-journal.ts",
        "opencode" => ".config/opencode/plugins/warpai-journal.js",
        "codex" => ".codex/hooks.json",
        "gemini" => ".gemini/settings.json",
        "agy" => ".gemini/config/hooks.json",
        "agent" => ".cursor/hooks.json",
        "droid" => ".factory/settings.json",
        "commandcode" => ".commandcode/settings.json",
        "trae" if fragment["warpai_cn"] == true => ".trae-cn/hooks.json",
        "trae" => ".trae/hooks.json",
        "hermes" => ".hermes/config.yaml",
        "grok" => ".grok/config.toml",
        "vibe" => ".vibe/hooks.toml",
        "goose" => ".agents/plugins/warpai-journal/hooks/hooks.json",
        _ => return Ok(()),
    };
    let path = target(home, relative)?;
    let original = read(&path)?;
    let old = original.as_deref();
    if matches!(agent, "amp" | "opencode" | "goose") {
        let source = if agent == "goose" {
            serde_json::to_string_pretty(fragment)?
        } else {
            plugin(&format!("{agent}-plugin"))?
        };
        if on {
            ensure!(old.is_none(), "Plugin already exists");
        } else if let Some(text) = old {
            ensure!(
                if agent == "goose" {
                    text == source
                } else {
                    fragment == &json!(key(&[text]))
                },
                "Plugin edited"
            );
        }
        if agent == "goose" {
            let manifest = target(home, ".agents/plugins/warpai-journal/plugin.json")?;
            let data =
                r#"{"name":"warpai-journal","version":"1.0.0","description":"Warpai Journal"}"#;
            let prior = read(&manifest)?;
            if on {
                ensure!(prior.is_none(), "Plugin already exists");
                update(&manifest, None, Some(data))?;
                if let Err(e) = update(&path, None, Some(&source)) {
                    let _ = update(&manifest, Some(data), None);
                    return Err(e);
                }
            } else {
                update(&path, old, None)?;
                if let Some(prior) = prior {
                    ensure!(prior == data, "Plugin edited");
                    update(&manifest, Some(data), None)?;
                }
            }
            return Ok(());
        }
        return update(&path, old, on.then_some(source.as_str()));
    }
    if !on && old.is_none() {
        return Ok(());
    }
    let text = old.unwrap_or_default();
    if matches!(agent, "vibe" | "grok") {
        let block = fragment.as_str().context("Missing hooks")?;
        let next = if on {
            ensure!(!text.contains(block), "Existing hook");
            format!("{text}{block}")
        } else {
            ensure!(text.matches(block).count() == 1, "Hook edited");
            text.replacen(block, "", 1)
        };
        toml::from_str::<toml::Table>(&next)?;
        return update(&path, old, Some(&next));
    }
    let yaml = agent == "hermes";
    let mut root: Value = if text.trim().is_empty() {
        json!({})
    } else if yaml {
        serde_yaml::from_str(text)?
    } else {
        serde_json::from_str(text)?
    };
    ensure!(root.is_object(), "Unsupported settings");
    let mut hooks = fragment.clone();
    if agent == "trae" {
        hooks.as_object_mut().unwrap().remove("warpai_cn");
    }
    if agent == "agent" {
        if on && root.get("version").is_none() {
            root["version"] = json!(1);
        }
        ensure!(root["version"] == 1, "Unsupported Cursor version");
        hooks.as_object_mut().unwrap().remove("version");
    }
    merge(&mut root, &hooks, on)?;
    let next = if yaml {
        if on {
            // The YAML insertion point is the list header, ahead of existing entries.
            root["hooks"]["post_llm_call"]
                .as_array_mut()
                .context("Missing hook list")?
                .rotate_right(1);
        }
        yaml_edit(text, &hooks, &root, on)?
    } else {
        serde_json::to_string_pretty(&root)?
    };
    update(&path, old, Some(&next))
}

// Only exact array entries contributed by this installation may be removed.
fn merge(root: &mut Value, patch: &Value, on: bool) -> Result<()> {
    let object = root.as_object_mut().context("Invalid settings object")?;
    for (name, value) in patch.as_object().context("Invalid hook fragment")? {
        if !on && !object.contains_key(name) {
            continue;
        }
        if let Some(entries) = value.as_array() {
            let list = object
                .entry(name.clone())
                .or_insert_with(|| json!([]))
                .as_array_mut()
                .context("Invalid hook list")?;
            for entry in entries {
                if on {
                    ensure!(!list.contains(entry), "Existing hook");
                    list.push(entry.clone());
                } else if let Some(index) = list.iter().position(|v| v == entry) {
                    list.remove(index);
                }
            }
            if list.is_empty() {
                object.remove(name);
            }
        } else {
            let child = object.entry(name.clone()).or_insert_with(|| json!({}));
            merge(child, value, on)?;
            if child == &json!({}) {
                object.remove(name);
            }
        }
    }
    Ok(())
}

pub fn installed_agents(paths: &[PathBuf]) -> Vec<(String, String)> {
    let Some(home) = dirs::home_dir() else {
        return vec![];
    };
    PROGRAMS
        .iter()
        .filter_map(|names| {
            let command = names
                .iter()
                .find(|name| crate::setup::executable(name, paths, &home).is_some())?;
            Some((names[0].to_owned(), command.to_string()))
        })
        .collect()
}

// Preserve YAML comments and unrelated formatting. Verify the exact semantic
// delta before writing, including when a list already has other subscribers.
fn yaml_edit(text: &str, hooks: &Value, expected: &Value, on: bool) -> Result<String> {
    let command = &hooks["hooks"]["post_llm_call"][0]["command"];
    let item = format!("    - command: {command}\n");
    let event = format!("  post_llm_call:\n{item}");
    let block = format!("hooks:\n{event}");
    let mut candidates = Vec::new();
    if on {
        candidates.push(format!("{text}\n{block}"));
        for (header, addition) in [("hooks:\n", &event), ("  post_llm_call:\n", &item)] {
            if let Some((head, tail)) = text.split_once(header) {
                candidates.push(format!("{head}{header}{addition}{tail}"));
            }
        }
    } else {
        for addition in [&block, &event, &item] {
            if text.contains(addition) {
                candidates.push(text.replacen(addition, "", 1));
            }
        }
    }
    candidates
        .into_iter()
        .find(|next| {
            if next
                .lines()
                .all(|line| line.trim().is_empty() || line.trim_start().starts_with('#'))
            {
                return expected == &json!({});
            }
            serde_yaml::from_str::<Value>(next).is_ok_and(|value| {
                value == *expected || (value.is_null() && expected == &json!({}))
            })
        })
        .context("Unsupported YAML layout")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_provider_requires_an_independent_revocable_selection() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let home = dir.path();
        let state = directory(&directory(home, "library")?, ".journal")?;
        master(home, &state, true)?;
        for names in PROGRAMS {
            let agent = names[0];
            assert!(selected_generation(&state, agent).is_none());
            select(home, &state, agent, true).with_context(|| format!("Enable {agent}"))?;
            let before = selected_generation(&state, agent).unwrap();
            select(home, &state, agent, true).with_context(|| format!("Enable {agent}"))?;
            assert_eq!(selected_generation(&state, agent).unwrap(), before);
            select(home, &state, names.last().unwrap(), false)
                .with_context(|| format!("Disable {agent}"))?;
            assert!(selected_generation(&state, agent).is_none());
            select(home, &state, agent, true).with_context(|| format!("Enable {agent}"))?;
            assert_ne!(selected_generation(&state, agent).unwrap(), before);
        }
        master(home, &state, false)?;
        assert!(entries(&state)?.is_empty());
        assert!(!home.join(".config/amp/plugins/warpai-journal.ts").exists());
        master(home, &state, true)?;
        assert!(selected_generation(&state, "claude").is_none());
        Ok(())
    }

    #[test]
    fn user_hooks_and_subsequent_edits_survive_removal() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let home = temp.path();
        let state = directory(home, ".journal")?;
        master(home, &state, true)?;
        let path = directory(home, ".codex")?.join("hooks.json");
        let mut before =
            json!({"hooks":{"Stop":[{"hooks":[{"type":"command","command":"existing"}]}]}});
        save(&path, &before)?;
        select(home, &state, "codex", true)?;
        let mut value: Value = load(&path)?;
        assert_eq!(value["hooks"]["Stop"].as_array().unwrap().len(), 2);
        value["custom"] = json!(true);
        save(&path, &value)?;
        select(home, &state, "codex", false)?;
        before["custom"] = json!(true);
        assert_eq!(load::<Value>(&path)?, before);
        let yaml = directory(home, ".hermes")?.join("config.yaml");
        let original = "# retain this\nhooks:\n  post_llm_call:\n    - command: existing\n";
        fs::write(&yaml, original)?;
        select(home, &state, "hermes", true)?;
        select(home, &state, "hermes", false)?;
        assert_eq!(fs::read_to_string(yaml)?, original);
        Ok(())
    }

    #[test]
    fn invalid_settings_and_edited_plugins_are_preserved() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let home = temp.path();
        let state = directory(home, ".journal")?;
        master(home, &state, true)?;
        let path = directory(home, ".gemini")?.join("settings.json");
        fs::write(&path, "invalid")?;
        assert!(select(home, &state, "gemini", true).is_err());
        assert_eq!(fs::read_to_string(path)?, "invalid");
        assert!(selected_generation(&state, "gemini").is_none());
        select(home, &state, "amp", true)?;
        let plugin = home.join(".config/amp/plugins/warpai-journal.ts");
        fs::write(&plugin, "user edits")?;
        assert!(select(home, &state, "amp", false).is_err());
        assert_eq!(fs::read_to_string(&plugin)?, "user edits");
        assert!(selected_generation(&state, "amp").is_none());
        fs::remove_file(plugin)?;
        select(home, &state, "amp", false)?;
        assert!(entries(&state)?.is_empty());
        Ok(())
    }
}
