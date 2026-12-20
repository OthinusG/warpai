use super::*;

fn actor(store: &Store, name: &str) -> Agent {
    store
        .register(&format!("terminal-{name}"), "claude", "/project", name)
        .unwrap()
}

fn execute(store: &Store, actor: &Agent, mut value: Value) -> Value {
    value["request_id"] = json!(Uuid::new_v4().to_string());
    let run = if actor.program == OPERATOR_PROGRAM {
        OPERATOR_EPOCH
    } else {
        "run"
    };
    store
        .execute(actor, run, &serde_json::from_value(value).unwrap())
        .unwrap()
}

fn overtaken_followup(
    store: &Store,
    sender: &Agent,
    worker: &Agent,
    expects_result: bool,
) -> (String, String) {
    let task = execute(
        store,
        sender,
        json!({"op": "task_assign", "to": worker.id,
        "description": "work", "acceptance": "proof"}),
    );
    let id = task["id"].as_str().unwrap().to_owned();
    let message = execute(
        store,
        sender,
        json!({"op": "agent_send", "to": worker.id,
        "body": "Old instruction", "task_id": id, "expects_result": expects_result}),
    );
    execute(
        store,
        sender,
        json!({"op": "task_reassign", "task_id": id,
        "assignee": worker.id, "reason": "Advance the revision"}),
    );
    (id, message["id"].as_str().unwrap().to_owned())
}

#[test]
fn cancellation_waits_for_the_live_owner_but_not_a_closed_session() {
    let store = Store::open(":memory:").unwrap();
    let issuer = actor(&store, "issuer");
    let worker = actor(&store, "worker");
    let task = execute(&store, &issuer, json!({"op":"task_assign", "to":worker.id,
        "description":"live work", "acceptance":"proof"}));
    let running = execute(&store, &worker, json!({"op":"task_start", "revision":1, "task_id":task["id"]}));
    let operator = Store::operator("/project");
    let cancel = |version| Operation::TaskCancel {
        task_id: task["id"].as_str().unwrap().into(), reason: "Stop work".into(),
        expected_version: Some(version), request_id: Uuid::new_v4().to_string(),
    };
    let first = cancel(running["version"].as_u64().unwrap());
    let pending = store.execute_with_presence(&operator, OPERATOR_EPOCH, &first,
        Some(&[(&worker.id, "run")])).unwrap();
    assert_eq!(pending["state"], "cancel_requested");
    let second = cancel(pending["version"].as_u64().unwrap());
    let close = || store.execute_with_presence(&operator, OPERATOR_EPOCH, &second, Some(&[])).unwrap();
    let closed = close();
    assert_eq!(closed["state"], "cancelled");
    assert_eq!(close(), closed);
    assert_eq!(closed["attempts"][0]["certainty"], "unknown");
    assert!(store.pending(&worker).unwrap().iter().all(|message|
        message.task_id.as_deref() != task["id"].as_str()));
}

#[test]
fn project_task_recovery_survives_loss_of_both_sessions() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("recovery.sqlite");
    let open = || Store::open(path.to_str().unwrap()).unwrap();
    let store = open();
    let issuer = actor(&store, "issuer");
    let worker = actor(&store, "worker");
    let start = || {
        let task = execute(&store, &issuer, json!({"op":"task_assign", "to":worker.id,
            "description":"durable work", "acceptance":"proof"}));
        execute(&store, &worker, json!({"op":"task_start", "task_id":task["id"], "revision":1}));
        task["id"].as_str().unwrap().to_owned()
    };
    let done = start();
    execute(&store, &worker, json!({"op":"task_submit", "task_id":done, "revision":1,
        "result":"saved result", "evidence":"saved evidence"}));
    let interrupted = start();
    execute(&store, &worker, json!({"op":"task_progress", "task_id":interrupted,
        "revision":1, "note":"half complete"}));
    drop(store);

    let store = open();
    let successor = actor(&store, "successor");
    let bootstrap = |online: &[(&str, &str)]| store.execute_with_presence(&successor, "new-run",
        &Operation::ProjectBootstrap { cursor: None, limit: None }, Some(online)).unwrap();
    assert_eq!(bootstrap(&[(&worker.id, "run")])["supervision"]["counts"]["tasks"], 0);
    let recovered = bootstrap(&[(&successor.id, "new-run")]);
    assert_eq!(recovered["supervision"]["counts"]["tasks"], 2);
    assert_eq!(recovered["supervision"]["rows"][0]["participants_offline"], true);
    assert_eq!(recovered["supervision"]["rows"][0]["actions"][0], "recovery");
    let page = store.task_list(&successor, None, None, None, None, false).unwrap();
    assert_eq!(page["tasks"].as_array().unwrap().len(), 2);
    let read = |id: &str| store.execute(&successor, "new-run",
        &Operation::TaskGet { task_id: id.into() }).unwrap();
    assert_eq!(read(&done)["result"], "saved result");
    let task = read(&interrupted);
    assert_eq!(task["last_report"]["text"], "half complete");
    assert_eq!(task["last_report"]["revision"], 1);
    assert!(task["result"].is_null());
    let cancel = |version| store.execute_with_presence(&successor, "new-run", &Operation::TaskCancel {
        task_id: interrupted.clone(), reason: "Owner closed both sessions".into(),
        expected_version: Some(version), request_id: Uuid::new_v4().to_string(),
    }, Some(&[(&worker.id, "replacement-run")]));
    let version = task["version"].as_u64().unwrap();
    assert!(cancel(version - 1).is_err());
    cancel(version).unwrap();
    let closed = read(&interrupted);
    assert_eq!(closed["state"], "cancelled");
    assert_eq!(closed["last_report"]["text"], "half complete");
    assert_eq!(closed["attempts"][0]["certainty"], "unknown");
    assert!(closed["attempts"][0]["finished_at"].is_null());
    assert_eq!(bootstrap(&[])["supervision"]["counts"]["tasks"], 1);
    assert!(store.operator_task("/other", &interrupted).is_err());
}

#[test]
fn reconciled_requests_retire_but_real_results_survive_reopen_until_handled() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("supervision.sqlite");
    let store = Store::open(path.to_str().unwrap()).unwrap();
    let issuer = actor(&store, "issuer");
    let worker = actor(&store, "worker");
    let (first, self_request) = overtaken_followup(&store, &issuer, &worker, true);
    let version = store.operator_task("/project", &first).unwrap().version;
    let receipt = execute(
        &store,
        &issuer,
        json!({"op": "task_followup_reconcile",
        "task_id": first, "message_id": self_request, "expected_version": version,
        "note": "Issuer explicitly ends its own request"}),
    );
    assert!(receipt["result_message_id"].is_null());
    let page = store.supervision_index(&issuer, None, None).unwrap();
    assert_eq!(page["counts"]["requests"], 0);
    assert_eq!(page["counts"]["results"], 0);

    let (second, other_request) = overtaken_followup(&store, &issuer, &worker, true);
    let version = store.operator_task("/project", &second).unwrap().version;
    let receipt = execute(
        &store,
        &Store::operator("/project"),
        json!({
        "op": "task_followup_reconcile", "task_id": second,
        "message_id": other_request, "expected_version": version,
        "note": "Operator explicitly ends the request"}),
    );
    let result_id = receipt["result_message_id"].as_str().unwrap().to_owned();
    drop(store);
    let store = Store::open(path.to_str().unwrap()).unwrap();
    let page = store.supervision_index(&issuer, None, None).unwrap();
    assert_eq!(page["counts"]["requests"], 0);
    assert_eq!(page["counts"]["results"], 1);
    let result = page["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["message_id"] == result_id)
        .unwrap();
    assert_eq!(result["actions"], json!(["process_result"]));
    store
        .execute(
            &issuer,
            "run",
            &Operation::AgentAck {
                message_id: result_id,
            },
        )
        .unwrap();
    assert_eq!(
        store.supervision_index(&issuer, None, None).unwrap()["counts"]["results"],
        0
    );
}

#[test]
fn active_coordinator_recovers_inherited_tasks_without_granting_worker_scope() {
    let store = Store::open(":memory:").unwrap();
    let previous = actor(&store, "previous");
    let successor = actor(&store, "successor");
    let worker = actor(&store, "worker");
    let bystander = actor(&store, "bystander");
    store
        .set_worktree_role(&previous, "run", "coordinator")
        .unwrap();
    store.set_worktree_role(&worker, "run", "worker").unwrap();
    let task = execute(
        &store,
        &previous,
        json!({"op": "task_assign", "to": worker.id,
        "description": "Inherited work", "acceptance": "proof"}),
    );
    assert_eq!(store.supervision_with_presence(&worker, None, None, Some(&[])).unwrap()["total"], 1);
    assert_eq!(store.supervision_with_presence(&bystander, None, None, Some(&[])).unwrap()["total"], 0);
    assert_eq!(
        store.supervision_index(&successor, None, None).unwrap()["total"],
        0
    );
    store
        .set_worktree_role(&successor, "run", "coordinator")
        .unwrap();
    let page = store.supervision_index(&successor, None, Some(1)).unwrap();
    assert_eq!(page["total"], 1);
    assert_eq!(page["rows"][0]["task_id"], task["id"]);
    assert_eq!(page["rows"][0]["role"], "supervisor");
    assert_eq!(
        store.supervision_index(&bystander, None, None).unwrap()["total"],
        0
    );
    let unrelated = store
        .register("other-terminal", "claude", "/other", "other")
        .unwrap();
    assert_eq!(
        store.supervision_index(&unrelated, None, None).unwrap()["total"],
        0
    );
    store.worktree_offline(&successor.id, "run").unwrap();
    assert_eq!(
        store.supervision_index(&successor, None, None).unwrap()["total"],
        0
    );
    assert_eq!(
        store.supervision_index(&previous, None, None).unwrap()["total"],
        1
    );
}

#[test]
fn archived_tasks_remain_in_recovery_only_until_their_old_followup_is_ended() {
    let store = Store::open(":memory:").unwrap();
    let issuer = actor(&store, "issuer");
    let worker = actor(&store, "worker");
    let (id, message_id) = overtaken_followup(&store, &issuer, &worker, false);
    store
        .execute(
            &worker,
            "run",
            &Operation::AgentAck {
                message_id: message_id.clone(),
            },
        )
        .unwrap();
    execute(
        &store,
        &issuer,
        json!({"op": "task_cancel", "task_id": id, "reason": "Stop unstarted work"}),
    );
    store
        .execute_controller(
            "/project",
            &ControllerOperation::TaskArchive {
                task_id: id.clone(),
                request_id: Uuid::new_v4().to_string(),
            },
        )
        .unwrap();
    let page = store.supervision_index(&issuer, None, None).unwrap();
    assert_eq!(page["total"], 1);
    assert_eq!(page["rows"][0]["task_id"], id);
    assert_eq!(page["rows"][0]["actions"], json!(["reconcile"]));
    let version = store.operator_task("/project", &id).unwrap().version;
    execute(
        &store,
        &issuer,
        json!({"op": "task_followup_reconcile", "task_id": id,
        "message_id": message_id, "expected_version": version, "note": "Explicitly ended"}),
    );
    assert_eq!(
        store.supervision_index(&issuer, None, None).unwrap()["total"],
        0
    );
}

#[test]
fn standalone_questions_are_visible_only_to_the_recipient_until_answered() {
    let store = Store::open(":memory:").unwrap();
    let issuer = actor(&store, "issuer");
    let worker = actor(&store, "worker");
    let bystander = actor(&store, "bystander");
    let request = execute(
        &store,
        &issuer,
        json!({"op": "agent_send", "to": worker.id,
        "body": "Inspect the contract", "expects_result": true}),
    );
    let question = execute(
        &store,
        &worker,
        json!({"op": "agent_ask",
        "reply_to": request["id"], "question": "Which contract version?"}),
    );
    let events = store
        .count("SELECT COUNT(*) AS count FROM events", &[])
        .unwrap();
    let page = store.supervision_index(&issuer, None, Some(1)).unwrap();
    assert_eq!(page["counts"]["questions"], 1);
    assert_eq!(page["counts"]["requests"], 1);
    let next = store
        .supervision_index(&issuer, page["cursor"].as_u64(), Some(1))
        .unwrap();
    assert_eq!(next["rows"][0]["message_id"], question["id"]);
    assert_eq!(next["rows"][0]["actions"], json!(["answer"]));
    assert_eq!(next["rows"][0]["body"], "Which contract version?");
    assert_eq!(next["rows"][0]["role"], "recipient");
    assert!(next["cursor"].is_null());
    assert_eq!(
        store.supervision_index(&bystander, None, None).unwrap()["total"],
        0
    );
    assert_eq!(
        store
            .count("SELECT COUNT(*) AS count FROM events", &[])
            .unwrap(),
        events
    );
    execute(
        &store,
        &issuer,
        json!({"op": "agent_answer", "question_id": question["id"],
        "answer": "Use version two"}),
    );
    let answered = store.supervision_index(&issuer, None, None).unwrap();
    assert_eq!(answered["counts"]["questions"], 0);
    assert_eq!(answered["counts"]["requests"], 1);
    assert_eq!(answered["total"], 1);
}
