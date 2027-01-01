//! Remote-owned project Stores reuse the existing human task engine.
use super::*;
use crate::{
    transport::{Broker, PanelQuery, RunningBroker},
    ControllerOperation, DomainError, Operation,
};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::{collections::BTreeMap, sync::Mutex};

const MAX_COMMAND: usize = 64 * 1024;
pub const MAX_RESULT: usize = 512 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "operation",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Command {
    SshSetup(crate::ssh_setup::Request),
    GuestNative(crate::wsl_setup::NativeRequest),
    Panel(PanelQuery),
    Operator(Operation),
    Controller(ControllerOperation),
    Scoped { scope: String, command: Box<Command> },
}

/// Credentials stay in native child environment and disappear with its owner.
pub(super) struct RunBinding {
    pub(super) broker: Broker,
    pub(super) terminal: String,
    run: String,
    pub environment: Vec<(String, String)>,
}
impl Drop for RunBinding {
    fn drop(&mut self) {
        self.broker
            .revoke_remote_run(&self.terminal, Some(&self.run));
    }
}
impl Projects {
    pub(super) fn bind_run(
        &self,
        fence: &ManagedFence,
        root: &Path,
        terminal: &str,
        run: &str,
        program: &str,
    ) -> Result<RunBinding, ManagedErrorCode> {
        let (broker, domain) = self.selected_broker(fence, root)?;
        if domain.starts_with("space:") && broker.worktree_binding(&crate::project_root(root)
            .map_err(|_| ManagedErrorCode::ManagedInvalidInput)?)
            .map_err(|_| ManagedErrorCode::ManagedUnavailable)?.is_none() {
            let checkout = crate::project_root(root).map_err(|_| ManagedErrorCode::ManagedInvalidInput)?;
            broker.control(&checkout, &ControllerOperation::WorktreeJoin {
                root: checkout.clone(), request_id: Uuid::new_v4().to_string(),
            }).map_err(|_| ManagedErrorCode::ManagedUnavailable)?;
        }
        let executable = std::env::current_exe().map_err(path_error)?;
        let executable = executable
            .to_str()
            .ok_or(ManagedErrorCode::ManagedUnavailable)?;
        let capability = broker
            .prepare_remote_run(terminal, program, root, run)
            .map_err(|_| ManagedErrorCode::ManagedUnavailable)?;
        let environment = vec![
            (crate::transport::ENDPOINT.into(), broker.endpoint.clone()),
            (crate::transport::CAPABILITY.into(), capability),
            (crate::transport::TERMINAL.into(), terminal.into()),
            ("WARP_AGENT_BIN".into(), executable.into()),
        ];
        Ok(RunBinding {
            broker,
            terminal: terminal.into(),
            run: run.into(),
            environment,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fence() -> ManagedFence {
        ManagedFence {
            service_id: Uuid::new_v4().to_string(),
            service_boot_id: Uuid::new_v4().to_string(),
            connection_id: Uuid::new_v4().to_string(),
            project_id: Uuid::new_v4().to_string(),
        }
    }

    #[cfg(unix)]
    #[test]
    fn idle_guarded_project_reopens_the_same_store_without_retiring_a_live_lease() {
        use crate::transport::{call, Request, CAPABILITY, PROTOCOL_MAJOR};
        use std::time::{Duration, Instant};

        let fixture = tempfile::tempdir().unwrap();
        let root = fixture.path().join("project");
        std::fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let projects = Projects::for_guardian(&fixture.path().join("private"), Route::Ssh);
        let fence = fence();
        let register = || {
            let (terminal, run) = (Uuid::new_v4().to_string(), Uuid::new_v4().to_string());
            let binding = projects.bind_run(&fence, &root, &terminal, &run, "fixture").unwrap();
            let capability = binding.environment.iter().find(|(key, _)| key == CAPABILITY).unwrap().1.clone();
            let mut request = Request {
                protocol_major: PROTOCOL_MAJOR,
                terminal, capability, run: None, defer_initial_ready: false, native_activity: None,
                directory: None, operation: Operation::AgentRegister { name: "worker".into() },
            };
            assert_eq!(call(&binding.broker.endpoint, &request).unwrap()["run"], run);
            request.run = Some(run);
            (binding, request)
        };
        let (binding, mut request) = register();
        request.operation = Operation::AgentSend {
            to: "worker".into(), body: "Durable mail survives native cache retirement".into(),
            expects_result: false, content: None, subject: None, thread_id: None, reply_to: None,
            task_id: None, request_id: Uuid::new_v4().to_string(),
        };
        let sent = call(&binding.broker.endpoint, &request).unwrap();
        let endpoint = binding.broker.endpoint.clone();
        let age = || {
            projects.owners.lock().unwrap().get_mut(&fence.project_id).unwrap().last_access =
                Instant::now() - PROJECT_IDLE_RETENTION - Duration::from_secs(1);
        };
        age();
        projects.reap_idle_brokers();
        assert!(projects.owners.lock().unwrap().contains_key(&fence.project_id));
        let request_lease = binding.broker.clone();
        drop(binding);
        age();
        projects.reap_idle_brokers();
        assert!(projects.owners.lock().unwrap().contains_key(&fence.project_id));
        let deadline = Instant::now() + Duration::from_secs(2);
        while request_lease.has_connections() {
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(10));
        }
        drop(request_lease);
        age();
        projects.reap_idle_brokers();
        assert!(!projects.owners.lock().unwrap().contains_key(&fence.project_id));

        let (replacement, mut request) = register();
        assert_ne!(replacement.broker.endpoint, endpoint);
        request.operation = Operation::AgentInbox { cursor: None, limit: None };
        let inbox = call(&replacement.broker.endpoint, &request).unwrap();
        assert!(inbox["messages"].as_array().unwrap().iter().any(|item| item["id"] == sent["id"]));
    }

    #[cfg(all(unix, not(feature = "wsl_companion")))]
    #[test]
    fn explicit_remote_mcp_setup_preserves_unrelated_servers_and_rejects_name_collisions() {
        use serde_json::{json, Value};
        const FIXTURE: &str = "WARPAI_TEST_REMOTE_SETUP_ROOT";
        let Some(root) = std::env::var_os(FIXTURE).map(PathBuf::from) else {
            let directory = tempfile::tempdir().unwrap();
            let status = std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "companion::tasks::tests::explicit_remote_mcp_setup_preserves_unrelated_servers_and_rejects_name_collisions", "--nocapture"])
                .env(FIXTURE, directory.path()).env("HOME", directory.path())
                .env("USERPROFILE", directory.path()).status().unwrap();
            assert!(status.success());
            return;
        };
        assert_eq!(dirs::home_dir().unwrap(), root);
        let projects = Projects::new(&root.join("service"));
        let path = root.join(".augment/settings.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let original = json!({"user_setting":true,"mcpServers":{"user-server":{"command":"user-tool"}}});
        std::fs::write(&path, serde_json::to_vec(&original).unwrap()).unwrap();
        let executable = std::env::current_exe().unwrap();
        for _ in 0..2 { projects.prepare_agent("auggie", &executable).unwrap(); }
        let configured: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(configured["user_setting"], true);
        assert_eq!(configured["mcpServers"]["user-server"], original["mcpServers"]["user-server"]);
        assert_eq!(configured["mcpServers"][crate::setup::SSH_SERVER]["args"], json!(["mcp"]));
        let settings: crate::setup::Preferences = serde_json::from_slice(
            &std::fs::read(root.join("service/mcp-settings.json")).unwrap()).unwrap();
        assert!(settings.selected["auggie"].active);
        let mut collision = original;
        collision["mcpServers"][crate::setup::SSH_SERVER] = json!({"command":"user-owned-tool"});
        std::fs::write(&path, serde_json::to_vec(&collision).unwrap()).unwrap();
        assert!(projects.prepare_agent("auggie", &executable).is_err());
        assert_eq!(serde_json::from_slice::<Value>(&std::fs::read(path).unwrap()).unwrap(), collision);
    }

    #[test]
    fn companion_project_brokers_share_only_their_account_library() {
        let account = tempfile::tempdir().unwrap();
        let other_account = tempfile::tempdir().unwrap();
        let manifest = account.path().join("memory.toml");
        std::fs::write(&manifest, r#"
            [[note]]
            key = "shared"
            title = "Account preference"
            body = "Read this when relevant."
            brief = "Account preference."

            [[note]]
            key = "first-only"
            project = "/first"
            title = "First project"
            body = "First project details."
            brief = "First project preference."
        "#).unwrap();
        crate::memory_library::import(account.path(), &manifest).unwrap();

        let projects = Projects::new(account.path());
        let independent = Projects::new(other_account.path());
        let brief = |owner: &Projects, project: &str| {
            owner.broker(&Uuid::new_v4().to_string(), project).unwrap()
                .operator(project, &Operation::MemoryBrief {}).unwrap()["notes"].clone()
        };
        assert_eq!(brief(&projects, "/first"), serde_json::json!(["Account preference.", "First project preference."]));
        assert_eq!(brief(&projects, "/second"), serde_json::json!(["Account preference."]));
        assert_eq!(brief(&independent, "/first"), serde_json::json!([]));
    }

    #[test]
    fn scoped_companion_memory_management_isolates_projects_and_rejects_stale_scopes() {
        use crate::memory_library::{MemoryScope, MemoryTarget};
        let account = tempfile::tempdir().unwrap();
        let projects = Projects::new(account.path());
        let one = tempfile::tempdir().unwrap();
        let two = tempfile::tempdir().unwrap();
        let first = fence();
        let second = fence();
        let command = |scope: &ManagedFence, operation| Command::Scoped {
            scope: scope.project_id.clone(),
            command: Box::new(Command::Operator(operation)),
        };
        let add = |scope| Operation::MemoryAdd {
            scope, key: "rules".into(), title: "Remote rules".into(), body: "Scoped note.".into(),
        };
        let list = |scope| Operation::MemoryList { scope, cursor: None };
        let project = MemoryScope::Project;
        let global = MemoryScope::Global;
        let added = execute(&projects, &first, one.path(), &command(&first, add(project)));
        let digest = added["value"]["digest"].as_str().unwrap().to_owned();
        let result = execute(&projects, &first, one.path(), &command(&first, list(project)));
        assert_eq!(result["value"]["entries"][0]["key"], "rules");
        let result = execute(&projects, &second, two.path(), &command(&second, list(project)));
        assert_eq!(result["value"]["entries"], serde_json::json!([]));
        let result = execute(&projects, &second, two.path(), &command(&first, list(project)));
        assert_eq!(result["error"]["code"], "scope_denied");

        assert!(execute(&projects, &first, one.path(), &command(&first, add(global)))["error"].is_null());
        let result = execute(&projects, &second, two.path(), &command(&second, list(global)));
        assert_eq!(result["value"]["entries"][0]["key"], "rules");
        let duplicate = execute(&projects, &second, two.path(), &command(&second, add(global)));
        assert_eq!(duplicate["error"]["code"], "memory_exists");
        let remove = Operation::MemoryDelete {
            scope: project, key: "rules".into(), target: MemoryTarget::Curated { digest },
        };
        assert_eq!(execute(&projects, &first, one.path(), &command(&first, remove))["value"]["deleted"], true);
    }

    #[test]
    fn remote_worktrees_participate_automatically_and_switch_coordinator_across_fences() {
        use crate::worktrees::tests::{Fixture, call, id};
        use crate::transport::{Request, CAPABILITY, ENDPOINT, TERMINAL, PROTOCOL_MAJOR};
        let fixture = Fixture::new();
        let directory = tempfile::tempdir().unwrap();
        let projects = Projects::new(directory.path());
        let first = fence();
        let mut second = first.clone();
        second.project_id = id();
        let register = |fence: &ManagedFence, root: &Path, name: &str| {
            let binding = projects.bind_run(fence, root, &id(), &id(), "fixture").unwrap();
            let env = |key| binding.environment.iter().find(|(name, _)| name == key).unwrap().1.clone();
            let mut request = Request { protocol_major:PROTOCOL_MAJOR, terminal:env(TERMINAL),
                capability:env(CAPABILITY), run:None, directory:Some(root.to_str().unwrap().into()),
                defer_initial_ready:false, native_activity:None, operation:Operation::AgentRegister { name:name.into() } };
            request.run = crate::transport::call(&env(ENDPOINT), &request).unwrap()["run"].as_str().map(str::to_owned);
            (binding, request)
        };
        let (lead_binding, lead) = register(&first, &fixture.main, "lead");
        let (worker_binding, worker) = register(&second, &fixture.linked, "worker");
        let select = |fence: &ManagedFence, root: &Path, binding: &RunBinding, request: &Request| {
            let actor = call(&binding.broker, request, Operation::AgentRegister { name:"".into() }).unwrap();
            execute(&projects, fence, root, &Command::Controller(ControllerOperation::WorktreeCoordinator {
                root:root.to_str().unwrap().into(), agent:actor["agent"]["id"].as_str().unwrap().into(),
                run:request.run.clone().unwrap(), request_id:id(),
            }))
        };
        assert!(select(&first, &fixture.main, &lead_binding, &lead).get("value").is_some());
        let team = call(&worker_binding.broker, &worker, Operation::AgentList).unwrap();
        assert!(team.as_array().unwrap().iter().any(|agent| agent["name"] == "lead"));
        let (later_binding, later) = register(&second, &fixture.linked, "later");
        assert!(call(&later_binding.broker, &later, Operation::AgentList).unwrap()
            .as_array().unwrap().iter().any(|agent| agent["name"] == "worker"));
        assert!(select(&second, &fixture.linked, &worker_binding, &worker).get("value").is_some());
        let panel = Command::Panel(PanelQuery { worktree:true, ..Default::default() });
        let main = execute(&projects, &first, &fixture.main, &panel);
        let linked = execute(&projects, &second, &fixture.linked, &panel);
        assert_eq!(main["value"]["collaboration_scope"], linked["value"]["collaboration_scope"]);
        assert_eq!(main["value"]["coordinator_online"], true);
        assert!(main["value"]["roles"].as_array().unwrap().iter().any(|role|
            role["role"] == "coordinator" && role["root"].as_str() == fixture.linked.to_str()));
        drop(lead_binding);
        assert_eq!(execute(&projects, &first, &fixture.main, &panel)["value"]["coordinator_online"], true);
        drop(worker_binding);
        assert_eq!(execute(&projects, &first, &fixture.main, &panel)["value"]["coordinator_online"], false);
        drop(later_binding);
    }

    #[test]
    fn worktree_team_spans_remote_project_fences_without_moving_private_history() {
        use crate::worktrees::tests::{Fixture, call, assign, id};
        use crate::transport::{Request, CAPABILITY, ENDPOINT, TERMINAL, PROTOCOL_MAJOR};
        let fixture = Fixture::new();
        let data = tempfile::tempdir().unwrap();
        let other_data = tempfile::tempdir().unwrap();
        let projects = Projects::new(data.path());
        let first = fence();
        let mut second = first.clone();
        second.connection_id = id();
        second.project_id = id();
        let register = |fence: &ManagedFence, root: &Path, name: &str| {
            let binding = projects.bind_run(fence, root, &id(), &id(), "fixture").unwrap();
            let env = |key| binding.environment.iter().find(|(name, _)| name == key).unwrap().1.clone();
            let mut request = Request { protocol_major: PROTOCOL_MAJOR, terminal: env(TERMINAL), capability: env(CAPABILITY), run: None,
                directory: Some(root.to_str().unwrap().into()), defer_initial_ready: false, native_activity: None,
                operation: Operation::AgentRegister { name: name.into() } };
            let endpoint = env(ENDPOINT);
            request.run = crate::transport::call(&endpoint, &request).unwrap()["run"].as_str().map(str::to_owned);
            (binding, request)
        };
        let legacy = projects.broker(&first.project_id, fixture.main.to_str().unwrap()).unwrap();
        let terminal = id();
        let capability = legacy.prepare(&terminal).unwrap();
        legacy.activate(&terminal, "fixture", fixture.main.to_str().unwrap(), true).unwrap();
        let mut private = Request { protocol_major:PROTOCOL_MAJOR, terminal:terminal.clone(), capability:capability.clone(),
            run:None, directory:Some(fixture.main.to_str().unwrap().into()), defer_initial_ready:false, native_activity:None,
            operation:Operation::AgentRegister { name:"private".into() } };
        private.run = call(&legacy, &private, private.operation.clone()).unwrap()["run"].as_str().map(str::to_owned);
        let private_binding = RunBinding { broker:legacy, terminal, run:private.run.clone().unwrap(), environment:vec![] };
        let private_task = execute(&projects, &first, &fixture.main, &Command::Scoped {
            scope:first.project_id.clone(), command:Box::new(Command::Operator(Operation::TaskCreatePool { context_refs: vec![],
            eligible: vec!["private".into()], description: "Retain private history".into(), acceptance: "Private only".into(),
            reviewer: None, dependencies: vec![], start_deadline: None, execution_timeout_seconds: None, review_timeout_seconds: None, request_id: id()
        })) })["value"]["id"].as_str().unwrap().to_owned();
        let join_main = Command::Controller(ControllerOperation::WorktreeJoin { root: fixture.main.to_str().unwrap().into(), request_id: id() });
        assert!(execute(&projects, &first, &fixture.main, &join_main).get("value").is_some());
        let join_linked = Command::Controller(ControllerOperation::WorktreeJoin { root: fixture.linked.to_str().unwrap().into(), request_id: id() });
        assert!(execute(&projects, &second, &fixture.linked, &join_linked).get("value").is_some());
        let (lead_binding, lead) = register(&first, &fixture.main, "lead");
        let (worker_binding, worker) = register(&second, &fixture.linked, "worker");
        let lead_agent = call(&lead_binding.broker, &lead, Operation::AgentRegister { name:"".into() }).unwrap()["agent"]["id"].as_str().unwrap().to_owned();
        let worker_agent = call(&worker_binding.broker, &worker, Operation::AgentRegister { name:"".into() }).unwrap()["agent"]["id"].as_str().unwrap().to_owned();
        assert!(execute(&projects, &first, &fixture.main, &Command::Controller(ControllerOperation::WorktreeCoordinator {
            root:fixture.main.to_str().unwrap().into(), agent:lead_agent, run:lead.run.clone().unwrap(), request_id:id(),
        })).get("value").is_some());
        assert!(execute(&projects, &second, &fixture.linked, &Command::Controller(ControllerOperation::WorktreeWorker {
            root:fixture.linked.to_str().unwrap().into(), agent:worker_agent, run:worker.run.clone().unwrap(), request_id:id(),
        })).get("value").is_some());
        assert_eq!(lead_binding.broker.endpoint, worker_binding.broker.endpoint);
        assert_ne!(private_binding.broker.endpoint, lead_binding.broker.endpoint);
        assert!(call(&lead_binding.broker, &lead, Operation::TaskGet { task_id: private_task.clone() }).is_err());
        assert!(call(&private_binding.broker, &private, Operation::AgentList).unwrap().as_array().unwrap().is_empty());
        let task = call(&lead_binding.broker, &lead, assign("worker")).unwrap()["id"].as_str().unwrap().to_owned();
        call(&worker_binding.broker, &worker, Operation::TaskStart { task_id: task.clone(), revision: 1, expected_version: None, request_id: id() }).unwrap();
        let head = crate::worktrees::tests::git(&fixture.linked, &["rev-parse", "HEAD"]);
        let evidence = call(&worker_binding.broker, &worker, Operation::EvidenceAdd {
            task_id: task.clone(), kind: "commit".into(), attempt_id: None,
            commit: Some(head.trim().into()), path: None, hash: None,
            repository: Some(crate::worktrees::Worktree::discover(&fixture.linked).unwrap().repository),
            branch: Some("feature".into()), base: None, head: None, command: None,
            outcome: None, exit_code: None, summary: None, request_id: id(),
        }).unwrap()["evidence_id"].as_str().unwrap().to_owned();
        let submitted = call(&worker_binding.broker, &worker, Operation::TaskSubmit { handoff: None, task_id: task.clone(), revision: 1, result: "Feature ready".into(), evidence: "Owned fixture check passed".into(), evidence_ids: vec![evidence.clone()], attempt_id: None, expected_version: None, request_id: id() }).unwrap();

        let pin = serde_json::from_value(submitted["handoff_ref"].clone()).unwrap();
        let brief = call(&lead_binding.broker, &lead, Operation::ContextGet { reference:pin, handoff_part:None }).unwrap();
        assert_eq!(brief["content"]["snapshot"]["task_id"], task);
        assert_eq!(brief["content"]["snapshot"]["evidence_ids"][0], evidence);
        let panel = Command::Panel(PanelQuery { worktree:true, ..Default::default() });
        let first_panel = execute(&projects, &first, &fixture.main, &panel);
        let second_panel = execute(&projects, &second, &fixture.linked, &panel);
        assert_eq!(first_panel["value"]["collaboration_scope"], second_panel["value"]["collaboration_scope"]);
        assert_ne!(first_panel["value"]["project"], second_panel["value"]["project"]);
        let scope = first_panel["value"]["collaboration_scope"].as_str().unwrap().to_owned();
        assert!(execute(&projects, &first, &fixture.main, &Command::Scoped {
            scope: scope.clone(), command: Box::new(Command::Controller(ControllerOperation::EvidenceVerify {
                evidence_id: evidence, verified: true, request_id: id(),
            })),
        }).get("value").is_some());
        let review = Operation::TaskReview { task_id: task.clone(), revision: 1, accepted: true, feedback: "Ready to integrate".into(), expected_version: Some(3), request_id: id() };
        assert_eq!(execute(&projects, &first, &fixture.main, &Command::Scoped { scope: first.project_id.clone(), command: Box::new(Command::Operator(review.clone())) })["error"]["code"], "scope_denied");
        assert_eq!(execute(&projects, &first, &fixture.main, &Command::Scoped { scope: scope.clone(), command: Box::new(Command::Operator(review)) })["value"]["state"], "accepted");
        let unjoined = execute(&projects, &fence(), &fixture.unjoined, &Command::Panel(PanelQuery::default()));
        assert_eq!(unjoined["value"]["collaboration_scope"], first_panel["value"]["collaboration_scope"]);
        let independent = Projects::new(other_data.path());
        assert!(execute(&independent, &first, &fixture.main, &panel)["value"]["tasks"].as_array().unwrap().is_empty());
        let leave = Command::Controller(ControllerOperation::WorktreeLeave { root: fixture.linked.to_str().unwrap().into(), request_id: id() });
        assert!(execute(&projects, &second, &fixture.linked, &leave).get("value").is_some());
        assert!(call(&worker_binding.broker, &worker, Operation::AgentList).is_err());
        // Lost membership responses reconcile in the same repository Store after routing changes.
        assert!(execute(&projects, &second, &fixture.linked, &leave).get("value").is_some());
        assert!(execute(&projects, &second, &fixture.linked, &join_linked).get("value").is_some());
        assert_eq!(execute(&projects, &second, &fixture.linked, &panel)["value"]["worktree_joined"], false,
            "replaying an old join must not undo a later leave");
        let private_return = Command::Controller(ControllerOperation::WorktreeLeave { root: fixture.main.to_str().unwrap().into(), request_id: id() });
        execute(&projects, &first, &fixture.main, &private_return);
        let history = execute(&projects, &first, &fixture.main, &Command::Panel(PanelQuery::default()));
        assert_eq!(history["value"]["tasks"][0]["id"], private_task);
    }
    fn execute(
        projects: &Projects,
        fence: &ManagedFence,
        root: &Path,
        command: &Command,
    ) -> serde_json::Value {
        let result = projects
            .execute(
                ProjectTasksRequest {
                    fence: Some(fence.clone()),
                    query_generation: 17,
                    command_json: serde_json::to_vec(command).unwrap(),
                },
                fence,
                root,
            )
            .unwrap();
        assert_eq!(result.fence.as_ref(), Some(fence));
        assert_eq!(result.query_generation, 17);
        decode_result(&result.result_json).unwrap()
    }
    #[test]
    fn private_run_credentials_fence_replacement_directory_and_revoked_replay() {
        use crate::transport::{call, Request, CAPABILITY, PROTOCOL_MAJOR};
        let data = tempfile::tempdir().unwrap();
        let base = tempfile::tempdir().unwrap();
        let root = base.path().join("project");
        std::fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        let projects = Projects::new(data.path());
        let fence = fence();
        let terminal = Uuid::new_v4().to_string();
        let run = Uuid::new_v4().to_string();
        let binding = projects
            .bind_run(&fence, &root, &terminal, &run, "fixture")
            .unwrap();
        let capability = binding
            .environment
            .iter()
            .find(|(key, _)| key == CAPABILITY)
            .unwrap()
            .1
            .clone();
        let mut request = Request {
            protocol_major: PROTOCOL_MAJOR,
            terminal: terminal.clone(),
            capability: capability.clone(),
            run: None,
            defer_initial_ready: false,
            native_activity: None,
            directory: None,
            operation: Operation::AgentRegister {
                name: "worker".into(),
            },
        };
        let registration = call(&binding.broker.endpoint, &request).unwrap();
        assert_eq!(registration["run"], run);
        request.run = Some(run.clone());
        request.directory = Some(base.path().to_str().unwrap().into());
        assert!(call(&binding.broker.endpoint, &request).is_err());
        request.directory = None;
        request.operation = Operation::AgentSend { content: None, expects_result: false,
            to: "worker".into(),
            body: "Bound original intent".into(),
            subject: None,
            thread_id: None,
            reply_to: None,
            task_id: None,
            request_id: Uuid::new_v4().to_string(),
        };
        let original = call(&binding.broker.endpoint, &request).unwrap();
        assert_eq!(original, call(&binding.broker.endpoint, &request).unwrap());
        std::fs::rename(&root, base.path().join("old-project")).unwrap();
        std::fs::create_dir(&root).unwrap();
        assert!(call(&binding.broker.endpoint, &request).is_err());
        std::fs::remove_dir(&root).unwrap();
        std::fs::rename(base.path().join("old-project"), &root).unwrap();
        let broker = binding.broker.clone();
        drop(binding);
        assert!(call(&broker.endpoint, &request).is_err());
        let replacement = projects
            .bind_run(
                &fence,
                &root,
                &terminal,
                &Uuid::new_v4().to_string(),
                "fixture",
            )
            .unwrap();
        assert!(replacement
            .environment
            .iter()
            .find(|(key, _)| key == CAPABILITY)
            .is_some_and(|(_, value)| value != &capability));
        assert!(call(&broker.endpoint, &request).is_err());
    }
    #[test]
    fn task_history_is_remote_owned_persistent_and_project_isolated() {
        let data = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let root = root.path().canonicalize().unwrap();
        let projects = Projects::new(data.path());
        let first = fence();
        let broker = projects
            .broker(&first.project_id, root.to_str().unwrap())
            .unwrap();
        let terminal = Uuid::new_v4().to_string();
        let capability = broker.prepare(&terminal).unwrap();
        broker
            .activate(&terminal, "fixture", root.to_str().unwrap(), false)
            .unwrap();
        // Actual private IPC admission, never the trusted GUI operator route.
        let registration = crate::transport::call(
            &broker.endpoint,
            &crate::transport::Request {
                protocol_major: crate::transport::PROTOCOL_MAJOR,
                terminal,
                capability,
                run: None,
                defer_initial_ready: false,
                native_activity: None,
                directory: None,
                operation: Operation::AgentRegister {
                    name: "worker".into(),
                },
            },
        )
        .unwrap();
        assert_eq!(registration["agent"]["name"], "worker");
        let request_id = Uuid::new_v4().to_string();
        let mut operation = Operation::TaskCreatePool { context_refs: vec![],
            description: "Remote fixture task".into(),
            acceptance: "Exact remote history".into(),
            eligible: vec!["worker".into()],
            reviewer: None,
            dependencies: vec![],
            start_deadline: None,
            execution_timeout_seconds: None,
            review_timeout_seconds: None,
            request_id,
        };
        let created = execute(
            &projects,
            &first,
            &root,
            &Command::Operator(operation.clone()),
        );
        assert!(created.get("error").is_none(), "Task creation rejected");
        let mut second = first.clone();
        second.connection_id = Uuid::new_v4().to_string();
        assert_eq!(
            created,
            execute(
                &projects,
                &second,
                &root,
                &Command::Operator(operation.clone())
            )
        );
        if let Operation::TaskCreatePool { description, .. } = &mut operation {
            *description = "Changed intent".into();
        }
        assert_eq!(
            execute(&projects, &second, &root, &Command::Operator(operation))["error"]["code"],
            "request_conflict"
        );
        let panel = Command::Panel(PanelQuery::default());
        let before = execute(&projects, &second, &root, &panel);
        assert_eq!(before["value"]["tasks"].as_array().unwrap().len(), 1);
        assert_eq!(
            before["value"]["agents"][0]["device"],
            format!("remote:{}", first.service_id)
        );
        let other = fence();
        let other_root = tempfile::tempdir().unwrap();
        assert!(
            execute(&projects, &other, other_root.path(), &panel)["value"]["tasks"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        // The same spelling with a new native project identity has a fresh Store.
        let replacement = fence();
        assert!(
            execute(&projects, &replacement, &root, &panel)["value"]["tasks"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert!(projects
            .broker(&first.project_id, other_root.path().to_str().unwrap())
            .is_err());
        drop(broker);
        drop(projects);
        let reopened = Projects::new(data.path());
        let restored = execute(&reopened, &second, &root, &panel);
        assert_eq!(before["value"]["tasks"], restored["value"]["tasks"]);
        assert_eq!(before["value"]["events"], restored["value"]["events"]);
    }
    #[test]
    fn missing_context_is_a_sanitized_domain_failure() {
        let result = decode_result(br#"{"error":{"code":"not_found","message":"untrusted context details","retryable":true,"version":9}}"#).unwrap();
        assert_eq!(result["error"]["code"], "not_found");
        assert_eq!(result["error"]["message"], "Remote project operation failed");
        assert_eq!(result["error"]["retryable"], false);
        assert!(result["error"].get("version").is_none());
        assert!(result.get("value").is_none());
    }
    #[test]
    fn forbidden_agent_and_device_authority_never_creates_a_store() {
        let data = tempfile::tempdir().unwrap();
        let root = tempfile::tempdir().unwrap();
        let projects = Projects::new(data.path());
        let fence = fence();
        for command in [
            Command::Operator(Operation::AgentRegister {
                name: "spoofed".into(),
            }),
            Command::Controller(ControllerOperation::DeviceList),
            Command::Panel(PanelQuery {
                project: "/caller-selected".into(),
                ..Default::default()
            }),
        ] {
            assert!(projects
                .execute(
                    ProjectTasksRequest {
                        fence: Some(fence.clone()),
                        query_generation: 1,
                        command_json: serde_json::to_vec(&command).unwrap()
                    },
                    &fence,
                    root.path()
                )
                .is_err());
        }
        assert!(!data.path().join("projects").exists());
        let error = decode_result(br#"{"error":{"code":"request_conflict","message":"untrusted prose","retryable":true,"version":9}}"#).unwrap();
        assert_eq!(error["error"]["message"], "Remote project operation failed");
        assert_eq!(error["error"]["retryable"], false);
        assert!(error["error"].get("version").is_none());
        assert!(decode_result(
            br#"{"error":{"code":"unknown","message":"ignored","retryable":true}}"#
        )
        .is_none());
    }
}

pub(crate) fn decode_result(bytes: &[u8]) -> Option<serde_json::Value> {
    if bytes.len() > MAX_RESULT {
        return None;
    }
    let mut value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let object = value.as_object()?;
    if object.len() != 1 {
        return None;
    }
    if object.contains_key("value") {
        return Some(value);
    }
    let mut error: DomainError = serde_json::from_value(object.get("error")?.clone()).ok()?;
    if !matches!(
        error.code.as_str(),
        "invalid_input"
            | "invalid_state"
            | "unauthorized"
            | "scope_denied"
            | "not_found"
            | "request_conflict"
            | "request_epoch_expired"
            | "capacity_exceeded"
            | "version_conflict"
            | "stale_revision"
            | "stale_attempt"
            | "execution_unknown"
            | "coordinator_unavailable"
            | "dependency_cycle"
            | "dependency_blocked"
            | "reservation_conflict"
            | "memory_exists"
            | "memory_delete_refused"
            | "storage_full"
            | "binding_inactive"
    ) {
        return None;
    }
    error.message = "Remote project operation failed".into();
    error.retryable &= matches!(
        error.code.as_str(),
        "coordinator_unavailable" | "storage_full" | "binding_inactive"
    );
    if !matches!(
        error.code.as_str(),
        "version_conflict" | "stale_revision" | "stale_attempt"
    ) {
        error.version = None;
    }
    value["error"] = serde_json::to_value(error).ok()?;
    Some(value)
}

pub(super) struct Projects {
    directory: PathBuf,
    owners: Mutex<BTreeMap<String, ProjectBroker>>,
    guarded_scope: bool,
    mcp_setup: Mutex<()>,
    pub(super) wsl_scope: bool,
    ssh_bridge: Option<PathBuf>,
    pub(super) guests: super::guests::Guests,
}

const MAX_PROJECT_BROKERS: usize = 64;
const PROJECT_IDLE_RETENTION: std::time::Duration = std::time::Duration::from_secs(60);

struct ProjectBroker {
    root: String,
    owner: RunningBroker,
    lease: std::sync::Arc<()>,
    last_access: std::time::Instant,
}

impl ProjectBroker {
    fn checkout(&mut self) -> Broker {
        self.last_access = std::time::Instant::now();
        self.borrow()
    }

    fn borrow(&self) -> Broker {
        self.owner.broker.with_project_lease(&self.lease)
    }

    fn idle(&self) -> bool {
        std::sync::Arc::strong_count(&self.lease) == 1 && !self.owner.broker.has_connections()
    }
}

impl Projects {
    pub(super) fn new(directory: &Path) -> Self {
        let wsl_scope = cfg!(feature = "wsl_companion");
        let bridge = (!wsl_scope).then(|| std::env::current_exe().ok()).flatten();
        Self::for_scope(directory, wsl_scope, bridge, false)
    }

    #[cfg(unix)]
    pub(super) fn for_guardian(directory: &Path, route: Route) -> Self {
        let bridge = match route {
            Route::Wsl => None,
            Route::Ssh => {
                #[cfg(all(target_os = "linux", feature = "wsl_companion"))]
                {
                    use std::os::unix::fs::MetadataExt;
                    super::guardian::account_home().ok().and_then(|home| {
                        let (path, _) = crate::installation::companion_path(home.to_str()?, "Linux").ok()?;
                        let path = PathBuf::from(path);
                        let metadata = path.symlink_metadata().ok()?;
                        (metadata.is_file() && metadata.uid() == unsafe { libc::geteuid() }
                            && metadata.mode() & 0o122 == 0o100).then_some(path)
                    })
                }
                #[cfg(not(all(target_os = "linux", feature = "wsl_companion")))]
                std::env::current_exe().ok()
            }
        };
        Self::for_scope(directory, route == Route::Wsl, bridge, true)
    }

    fn for_scope(directory: &Path, wsl_scope: bool, ssh_bridge: Option<PathBuf>, guarded_scope: bool) -> Self {
        Self {
            directory: directory.join("projects"),
            owners: Mutex::new(BTreeMap::new()),
            guarded_scope,
            mcp_setup: Mutex::new(()),
            wsl_scope,
            ssh_bridge,
            guests: super::guests::Guests::new(directory.join("mcp-settings.json")),
        }
    }

    pub(super) fn supports_ssh_setup(&self) -> bool {
        !self.wsl_scope && self.ssh_bridge.is_some()
    }

    pub(super) fn reap_idle_brokers(&self) {
        let Ok(mut owners) = self.owners.try_lock() else { return; };
        let now = std::time::Instant::now();
        owners.retain(|_, project| {
            if !project.idle() {
                project.last_access = now;
                return true;
            }
            now.duration_since(project.last_access) < PROJECT_IDLE_RETENTION
        });
    }
    /// Explicit SSH Agent launches reuse managed MCP setup; guest opt-ins remain WSL-owned.
    pub(super) fn prepare_agent(&self, program: &str, executable: &Path) -> Result<(), ManagedErrorCode> {
        if self.wsl_scope {
            return Ok(());
        }
        if matches!(program, "codex" | "claude" | "qoder" | "qodercli" | "qoder-cli" | "qodercn" | "qoderclicn" | "qoder-cn")
            || !crate::screen_detection::has_manifest(program) { return Ok(()); }
        let _setup = self.mcp_setup.lock().map_err(|_| ManagedErrorCode::ManagedUnavailable)?;
        let bridge = self.ssh_bridge.as_deref().ok_or(ManagedErrorCode::ManagedFeatureUnavailable)?;
        let entry = crate::setup::remote_installed(program, executable, bridge)
            .map_err(|_| ManagedErrorCode::ManagedFeatureUnavailable)?;
        if matches!(entry.adapter, crate::setup::Adapter::Vibe(_)) { return Ok(()); }
        let path = self.directory.parent().ok_or(ManagedErrorCode::ManagedUnavailable)?.join("mcp-settings.json");
        let mut preferences = match std::fs::File::open(&path) {
            Ok(file) => {
                let mut bytes = Vec::new();
                file.take(512 * 1024 + 1).read_to_end(&mut bytes).map_err(path_error)?;
                if bytes.len() > 512 * 1024 { return Err(ManagedErrorCode::ManagedInvalidInput); }
                serde_json::from_slice::<crate::setup::Preferences>(&bytes).map_err(|_| ManagedErrorCode::ManagedInvalidInput)?
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Default::default(),
            Err(error) => return Err(path_error(error)),
        };
        let owned = preferences.selected.contains_key(program);
        if !owned {
            crate::setup::configure(&entry, false, false).map_err(|_| ManagedErrorCode::ManagedConflict)?;
        }
        preferences.enabled = true;
        let mut intent = entry.clone(); intent.active = false;
        preferences.selected.insert(program.into(), intent);
        crate::setup::save_preferences(&path, &preferences).map_err(|_| ManagedErrorCode::ManagedUnavailable)?;
        crate::setup::configure(&entry, true, owned).map_err(|_| ManagedErrorCode::ManagedUnavailable)?;
        preferences.selected.insert(program.into(), entry);
        crate::setup::save_preferences(&path, &preferences).map_err(|_| ManagedErrorCode::ManagedUnavailable)
    }
    pub(super) fn broker(&self, project_id: &str, root: &str) -> Result<Broker, ManagedErrorCode> {
        let id = Uuid::parse_str(project_id).map_err(|_| ManagedErrorCode::ManagedInvalidInput)?;
        if id.is_nil() || id.to_string() != project_id {
            return Err(ManagedErrorCode::ManagedInvalidInput);
        }
        let mut owners = self
            .owners
            .lock()
            .map_err(|_| ManagedErrorCode::ManagedUnavailable)?;
        if let Some(project) = owners.get_mut(project_id) {
            if project.root != root {
                return Err(ManagedErrorCode::ManagedConflict);
            }
            return Ok(project.checkout());
        }
        if self.guarded_scope && owners.len() >= MAX_PROJECT_BROKERS {
            let evict = owners.iter().filter(|(_, project)| project.idle())
                .min_by_key(|(_, project)| project.last_access)
                .map(|(id, _)| id.clone());
            if let Some(id) = evict {
                // Complete shutdown before this registry can reopen the same Store.
                owners.remove(&id);
            }
        }
        if owners.len() >= MAX_PROJECT_BROKERS {
            return Err(ManagedErrorCode::ManagedCapacityExceeded);
        }
        identity::private_directory(&self.directory).map_err(path_error)?;
        let directory = self.directory.join(project_id);
        identity::private_directory(&directory).map_err(path_error)?;
        // A renamed root needs an explicit domain migration, never a fresh scope
        // silently hiding prior work under the same native project identity.
        let mut binding =
            identity::private_file(&directory.join("root.binding")).map_err(path_error)?;
        if binding.metadata().map_err(path_error)?.len() == 0 {
            binding.write_all(root.as_bytes()).map_err(path_error)?;
            binding.sync_all().map_err(path_error)?;
        } else {
            let mut original = String::new();
            binding
                .take(4097)
                .read_to_string(&mut original)
                .map_err(path_error)?;
            if original != root {
                return Err(ManagedErrorCode::ManagedConflict);
            }
        }
        let database = directory.join("tasks.sqlite");
        drop(identity::private_file(&database).map_err(path_error)?);
        let account = self.directory.parent().ok_or(ManagedErrorCode::ManagedUnavailable)?;
        let memory = crate::memory_library::library_path(account);
        let owner = RunningBroker::start_with_memory(&database, Some(memory))
            .map_err(|_| ManagedErrorCode::ManagedUnavailable)?;
        let mut project = ProjectBroker {
            root: root.into(), owner, lease: std::sync::Arc::new(()), last_access: std::time::Instant::now(),
        };
        let broker = project.checkout();
        owners.insert(project_id.into(), project);
        Ok(broker)
    }

    fn worktree_broker(&self, root: &Path) -> Result<(Broker, crate::worktrees::Worktree), ManagedErrorCode> {
        let checkout = crate::worktrees::Worktree::discover(root)
            .map_err(|_| ManagedErrorCode::ManagedInvalidInput)?;
        let broker = self.broker(&checkout.repository, checkout.common.to_str().ok_or(ManagedErrorCode::ManagedInvalidInput)?)?;
        Ok((broker, checkout))
    }

    fn selected_broker(&self, fence: &ManagedFence, root: &Path) -> Result<(Broker, String), ManagedErrorCode> {
        if let Ok(checkout) = crate::worktrees::Worktree::discover(root) {
            let broker = self.broker(&checkout.repository, checkout.common.to_str().ok_or(ManagedErrorCode::ManagedInvalidInput)?)?;
            if !broker.worktree_opted_out(&checkout.root).map_err(|_| ManagedErrorCode::ManagedUnavailable)? {
                if broker.worktree_binding(&checkout.root).map_err(|_| ManagedErrorCode::ManagedUnavailable)?.is_none() {
                    broker.control(&checkout.root, &ControllerOperation::WorktreeJoin {
                        root:checkout.root.clone(), request_id:Uuid::new_v4().to_string(),
                    }).map_err(|_| ManagedErrorCode::ManagedUnavailable)?;
                }
                let domain = broker.worktree_domain(&checkout.root)
                    .map_err(|_| ManagedErrorCode::ManagedStaleAttachment)?
                    .ok_or(ManagedErrorCode::ManagedStaleAttachment)?;
                return Ok((broker, domain));
            }
        }
        Ok((self.broker(&fence.project_id, root.to_str().ok_or(ManagedErrorCode::ManagedUnavailable)?)?,
            root.to_str().ok_or(ManagedErrorCode::ManagedUnavailable)?.into()))
    }
    pub(super) fn execute(
        &self,
        request: ProjectTasksRequest,
        fence: &ManagedFence,
        root: &Path,
    ) -> Result<ProjectTasksResult, ManagedErrorCode> {
        if request.command_json.len() > MAX_COMMAND {
            return Err(ManagedErrorCode::ManagedCapacityExceeded);
        }
        let command: Command = serde_json::from_slice(&request.command_json)
            .map_err(|_| ManagedErrorCode::ManagedInvalidInput)?;
        let (expected_scope, command) = match command {
            Command::Scoped { scope, command } => (Some(scope), *command),
            command => (None, command),
        };
        if matches!(&command, Command::Scoped { .. }) {
            return Err(ManagedErrorCode::ManagedInvalidInput);
        }
        if let Command::SshSetup(query) = command {
            if expected_scope.is_some() || !self.supports_ssh_setup() {
                return Err(ManagedErrorCode::ManagedFeatureUnavailable);
            }
            let directory = self.directory.parent().ok_or(ManagedErrorCode::ManagedUnavailable)?;
            let bridge = self.ssh_bridge.as_deref().ok_or(ManagedErrorCode::ManagedFeatureUnavailable)?;
            let configured = crate::ssh_setup::configure_in(query, directory, bridge);
            // A completed disable must revoke native MCP before its acknowledgement.
            self.guests.reap_and_active();
            let value = configured.map_err(|_| ManagedErrorCode::ManagedUnavailable)?;
            return Ok(ProjectTasksResult {
                fence: Some(fence.clone()), query_generation: request.query_generation,
                result_json: serde_json::to_vec(&serde_json::json!({"value": value}))
                    .map_err(|_| ManagedErrorCode::ManagedUnavailable)?,
            });
        }
        if let Command::GuestNative(query) = command {
            if expected_scope.is_some() { return Err(ManagedErrorCode::ManagedInvalidInput); }
            {
                let value = self.guests.native(root, query)?;
                return Ok(ProjectTasksResult {
                    fence: Some(fence.clone()), query_generation: request.query_generation,
                    result_json: serde_json::to_vec(&serde_json::json!({"value": value}))
                        .map_err(|_| ManagedErrorCode::ManagedUnavailable)?,
                });
            }
        }
        let root_path = root;
        let root = root.to_str().ok_or(ManagedErrorCode::ManagedUnavailable)?;
        // Reject forbidden authority/lifecycle fields before opening a Store.
        match &command {
            Command::Operator(
                Operation::TaskReview {
                    expected_version: None,
                    ..
                }
                | Operation::TaskCancel {
                    expected_version: None,
                    ..
                }
                | Operation::TaskRetry {
                    expected_version: None,
                    ..
                }
                | Operation::TaskReassign {
                    expected_version: None,
                    ..
                }
                | Operation::TaskSetDependencies {
                    expected_version: None,
                    ..
                },
            )
            | Command::Controller(
                ControllerOperation::TaskForceCancel {
                    expected_version: None,
                    ..
                }
                | ControllerOperation::HistoryPurge {
                    expected_sequence: None,
                    ..
                },
            ) => return Err(ManagedErrorCode::ManagedInvalidInput),
            Command::Panel(query)
                if !query.project.is_empty() || query.terminal.is_some() || query.spaces =>
            {
                return Err(ManagedErrorCode::ManagedInvalidInput)
            }
            Command::Operator(operation)
                if !matches!(
                    operation,
                    Operation::ContextPublish { .. }
                        | Operation::ExecutionThreadGet { .. }
                        | Operation::ProjectBootstrap { .. }
                        | Operation::ProjectMemoryUpdate { .. }
                        | Operation::MemoryBrief {}
                        | Operation::MemorySkill {}
                        | Operation::MemorySearch { .. }
                        | Operation::MemoryGet { .. }
                        | Operation::MemoryList { .. }
                        | Operation::MemoryAdd { .. }
                        | Operation::MemoryDelete { .. }
                        | Operation::SupervisionIndex { .. }
                        | Operation::ContextGet { .. }
                        | Operation::ContextList { .. }
                        | Operation::AgentList
                        | Operation::AgentSend { .. }
                        | Operation::AgentReply { .. }
                        | Operation::AgentQuestions { .. }
                        | Operation::AgentAnswer { .. }
                        | Operation::TaskFollowupReconcile { .. }
                        | Operation::TaskAssign { .. }
                        | Operation::TaskList { .. }
                        | Operation::TaskGet { .. }
                        | Operation::TaskHistory { .. }
                        | Operation::TaskReview { .. }
                        | Operation::TaskCreatePool { .. }
                        | Operation::TaskCancel { .. }
                        | Operation::TaskRetry { .. }
                        | Operation::TaskReassign { .. }
                        | Operation::TaskSetDependencies { .. }
                        | Operation::ThreadGet { .. }
                        | Operation::MessageSearch { .. }
                ) =>
            {
                return Err(ManagedErrorCode::ManagedFeatureUnavailable)
            }
            Command::Controller(operation)
                if !matches!(
                    operation,
                    ControllerOperation::WorktreeMode { .. }
                        | ControllerOperation::WorktreeCoordinator { .. }
                        | ControllerOperation::WorktreeWorker { .. }
                        | ControllerOperation::WorktreeCreate { .. }
                        | ControllerOperation::WorktreeJoin { .. }
                        | ControllerOperation::WorktreeLeave { .. }
                        | ControllerOperation::EvidenceVerify { .. }
                        | ControllerOperation::MessageForceCancel { .. }
                        | ControllerOperation::TaskForceCancel { .. }
                        | ControllerOperation::TaskArchive { .. }
                        | ControllerOperation::TaskDelete { .. }
                        | ControllerOperation::ArchiveAged { .. }
                        | ControllerOperation::HistoryExport { .. }
                        | ControllerOperation::PurgePreview
                        | ControllerOperation::HistoryPurge { .. }
                        | ControllerOperation::ReservationUpdate { .. }
                ) =>
            {
                return Err(ManagedErrorCode::ManagedFeatureUnavailable)
            }
            Command::Controller(ControllerOperation::ReservationUpdate { workspace, .. })
                if workspace != root =>
            {
                return Err(ManagedErrorCode::ManagedInvalidInput)
            }
            Command::Controller(ControllerOperation::WorktreeJoin { root: selected, .. }
                | ControllerOperation::WorktreeLeave { root: selected, .. }
                | ControllerOperation::WorktreeCreate { root: selected, .. })
                if crate::project_root(root_path).ok().as_deref() != Some(selected.as_str()) =>
            {
                return Err(ManagedErrorCode::ManagedInvalidInput)
            }
            _ => (),
        }
        if let Command::Controller(operation @ (ControllerOperation::WorktreeCoordinator { root: selected, .. }
            | ControllerOperation::WorktreeWorker { root: selected, .. })) = &command {
            let (team, checkout) = self.worktree_broker(root_path)?;
            let worker = crate::worktrees::Worktree::discover(Path::new(selected)).map_err(|_| ManagedErrorCode::ManagedInvalidInput)?;
            if checkout.repository != worker.repository {
                return Err(ManagedErrorCode::ManagedInvalidInput);
            }
            let sources: Vec<_> = self.owners.lock().map_err(|_| ManagedErrorCode::ManagedUnavailable)?
                .values().map(ProjectBroker::borrow).collect();
            let mut result = Err(crate::scope_denied("Selected Agent run is no longer active"));
            let receipt = team.worktree_role_receipt(&worker.root, operation).map_err(|_| ManagedErrorCode::ManagedConflict)?;
            if let Some(receipt) = receipt { result = Ok(receipt); }
            for source in sources {
                if result.is_ok() { break; }
                let candidates = source.worktree_candidates(&checkout.root).unwrap_or_default();
                let (agent, run) = match operation {
                    ControllerOperation::WorktreeCoordinator { agent, run, .. } | ControllerOperation::WorktreeWorker { agent, run, .. } => (agent,run),
                    _ => unreachable!(),
                };
                if candidates.iter().any(|candidate| (candidate["agent"]["id"].as_str() == Some(agent)
                    || candidate["origin_agent"].as_str() == Some(agent)) && candidate["run"].as_str() == Some(run)) {
                    result = team.enroll_worktree(&source, operation);
                    break;
                }
            }
            if result.is_ok() && matches!(operation, ControllerOperation::WorktreeCoordinator { .. }) {
                let sources: Vec<_> = self.owners.lock().map_err(|_| ManagedErrorCode::ManagedUnavailable)?
                    .values().map(ProjectBroker::borrow).collect();
                for source in sources {
                    team.enroll_worktree_agents(&source, &checkout.root)
                        .map_err(|_| ManagedErrorCode::ManagedUnavailable)?;
                }
            }
            let value = match result { Ok(value) => serde_json::json!({"value":value}), Err(error) => {
                let error = DomainError::from_error(error);
                serde_json::json!({"error":{"code":error.code,"message":"Remote enrollment failed","retryable":error.retryable}})
            }};
            return Ok(ProjectTasksResult { fence:Some(fence.clone()), query_generation:request.query_generation,
                result_json:serde_json::to_vec(&value).map_err(|_| ManagedErrorCode::ManagedUnavailable)? });
        }
        let membership = matches!(&command, Command::Controller(ControllerOperation::WorktreeJoin { .. } | ControllerOperation::WorktreeLeave { .. }));
        let (broker, domain) = if membership {
            let (broker, _) = self.worktree_broker(root_path)?;
            (broker, root.to_owned())
        } else if matches!(&command, Command::Panel(query) if query.worktree) && root_path.join(".git").exists() {
            let (broker, checkout) = self.worktree_broker(root_path)?;
            let sources: Vec<_> = self.owners.lock().map_err(|_| ManagedErrorCode::ManagedUnavailable)?
                .values().map(ProjectBroker::borrow).collect();
            for source in sources {
                broker.enroll_worktree_agents(&source, &checkout.root)
                    .map_err(|_| ManagedErrorCode::ManagedUnavailable)?;
            }
            let domain = broker.worktree_domain(&checkout.root).map_err(|_| ManagedErrorCode::ManagedStaleAttachment)?
                .unwrap_or(checkout.root);
            (broker,domain)
        } else if matches!(&command, Command::Panel(query) if !query.worktree) {
            self.selected_broker(fence, root_path)?
        } else if expected_scope.as_deref() == Some(fence.project_id.as_str()) {
            (self.broker(&fence.project_id, root)?, root.to_owned())
        } else { self.selected_broker(fence, root_path)? };
        let scope = if domain.starts_with("space:") { domain.clone() } else { fence.project_id.clone() };
        if !membership && !matches!(&command, Command::Panel(_)) &&
            (expected_scope.as_ref().is_some_and(|expected| expected != &scope)
                || (domain.starts_with("space:") && expected_scope.is_none())) {
            return Ok(ProjectTasksResult { fence: Some(fence.clone()), query_generation: request.query_generation,
                result_json: serde_json::to_vec(&serde_json::json!({"error": {"code": "scope_denied", "message": "Remote project operation failed", "retryable": false}})).unwrap() });
        }
        let result = match command {
            Command::SshSetup(_) => unreachable!(),
            Command::Panel(mut query) => {
                let worktree = query.worktree;
                query.project = if domain.starts_with("space:") {
                    crate::project_root(root_path).map_err(|_| ManagedErrorCode::ManagedStaleAttachment)?
                } else { root.into() };
                query.scope =
                    (query.scope.as_deref() == Some(scope.as_str())).then(|| domain.clone());
                broker.operator_panel(&query).map(|mut value| {
                    value["project"] = serde_json::json!(fence.project_id);
                    value["collaboration_scope"] = serde_json::json!(scope);
                    value["worktree_joined"] = serde_json::json!(broker.worktree_binding(root).ok().flatten().is_some());
                    if worktree {
                        let sources: Vec<_> = self.owners.lock().map(|owners| owners.values().map(ProjectBroker::borrow).collect()).unwrap_or_default();
                        let candidates: Vec<_> = sources.into_iter().flat_map(|source| source.worktree_candidates(root).unwrap_or_default()).collect();
                        value["candidates"] = serde_json::json!(candidates);
                    }
                    let checkout_root = crate::project_root(root_path).unwrap_or_else(|_| root.into());
                    value["worktree_available"] = serde_json::json!(Path::new(&checkout_root).join(".git").exists());
                    value["worktree_root"] = serde_json::json!(checkout_root);
                    value["worktree_branch"] = serde_json::json!(crate::worktrees::branch(&checkout_root));
                    if let Some(agents) = value["agents"].as_array_mut() {
                        for row in agents {
                            row["device"] =
                                serde_json::json!(format!("remote:{}", fence.service_id));
                            if !row["observation_source"].is_null() {
                                row["observation_source"] = serde_json::json!("remote observation");
                            }
                        }
                    }
                    value
                })
            }
            Command::Operator(operation) => broker.operator(&domain, &operation),
            Command::Controller(operation) => broker.control(&domain, &operation),
            Command::Scoped { .. } => unreachable!(),
            Command::GuestNative(_) => unreachable!(),
        };
        let value = match result {
            Ok(value) => serde_json::json!({"value": value}),
            Err(error) => {
                let domain = DomainError::from_error(error);
                serde_json::json!({"error": {"code": domain.code, "message": "Remote project operation failed", "retryable": domain.retryable, "version": domain.version}})
            }
        };
        let result_json =
            serde_json::to_vec(&value).map_err(|_| ManagedErrorCode::ManagedUnavailable)?;
        if result_json.len() > MAX_RESULT {
            return Err(ManagedErrorCode::ManagedCapacityExceeded);
        }
        Ok(ProjectTasksResult {
            fence: Some(fence.clone()),
            query_generation: request.query_generation,
            result_json,
        })
    }
}
