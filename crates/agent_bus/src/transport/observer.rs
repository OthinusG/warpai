use super::*;

#[derive(Default)]
pub(super) struct Observer {
    seen: Option<Instant>,
    idle_since: Option<Instant>,
    claim: Option<(String, bool)>,
}

impl Live {
    pub(super) fn observing(&self) -> bool {
        self.observer
            .seen
            .is_some_and(|t| t.elapsed() < Duration::from_secs(10))
    }
}

impl State {
    pub(super) fn observe(
        &mut self,
        terminal: &str,
        actor: &Agent,
        busy: bool,
        draft: bool,
        submitted: Option<&str>,
    ) -> Result<Value> {
        let live = self
            .terminals
            .get_mut(terminal)
            .unwrap()
            .live
            .as_mut()
            .unwrap();
        ensure!(
            crate::adapters::native_observer(&live.program)
                && !live.expired
                && live.started.elapsed() < MUTATION_EPOCH,
            scope_denied("Inactive native observer")
        );
        if let Some(id) = submitted {
            let Some((claimed, steer)) = live.observer.claim.as_ref() else {
                return Err(invalid_input("No observer claim"));
            };
            ensure!(claimed == id, invalid_input("Mismatched observer claim"));
            self.store.observe_native_delivery(
                actor,
                &live.run,
                id,
                None,
                None,
                if *steer {
                    "steer_submitted"
                } else {
                    "observer_submitted"
                },
            )?;
            live.observer.claim = None;
        }
        if busy || !live.observing() {
            live.observer.idle_since = None;
        }
        live.observer.seen = Some(Instant::now());
        if !busy {
            live.observer.idle_since.get_or_insert_with(Instant::now);
        }
        if live.observer.claim.is_some()
            || live.waiting
            || live.wake.is_some()
            || live.paused
            || live.blocked
            || draft
            || live.rich_draft
            || !live.draft.is_empty()
            || matches!(
                live.activity,
                Activity::WaitingApproval
                    | Activity::WaitingInput
                    | Activity::Cancelled
                    | Activity::Error
            )
            || live.last_input.elapsed() < Duration::from_millis(750)
            || (busy && std::env::var("WARPAI_AGENT_STEER").as_deref() != Ok("1"))
            || (!busy && live.wake_ready_at().is_none_or(|t| t > Instant::now()))
        {
            return Ok(json!({"id":null}));
        }
        if let Some(m) = self
            .store
            .next_wake_notice(actor, &live.run, &live.delivered)?
        {
            // Pool arbitration and task revision checks stay in the existing guarded path.
            if m.task_id.is_some() || !matches!(m.kind.as_str(), "message" | "request") {
                return Ok(json!({"id":null}));
            }
            self.store.observe_native_delivery(
                actor,
                &live.run,
                &m.id,
                None,
                None,
                if busy {
                    "steer_claimed"
                } else {
                    "observer_claimed"
                },
            )?;
            live.delivered.insert(m.id.clone());
            live.observer.claim = Some((m.id.clone(), busy));
            return Ok(json!({"id":m.id,"steer":busy,"reminder":false}));
        }
        let idle = live.observer.idle_since.map(|t| t.elapsed());
        if let Some(id) = self.store.reminder(actor, &live.run, idle)? {
            return Ok(json!({"id":id,"steer":busy,"reminder":true}));
        }
        Ok(json!({"id":null}))
    }
}
