use super::*;

impl Store {
    fn hops(&self, project: &str, thread: &str, through: u64) -> Result<i64> {
        Ok(diesel::sql_query(
            "WITH chain AS (SELECT sender,sequence,kind FROM messages
          WHERE project=? AND (id=? OR thread_id=?) AND sequence<=?)
          SELECT COUNT(*) AS count FROM chain WHERE kind IN ('message','request')
          AND sequence>COALESCE((SELECT MAX(sequence) FROM chain WHERE sender=?),0)",
        )
        .bind::<Text, _>(project)
        .bind::<Text, _>(thread)
        .bind::<Text, _>(thread)
        .bind::<BigInt, _>(i64::try_from(through)?)
        .bind::<Text, _>(Self::operator(project).id)
        .get_result::<CountRow>(&mut *self.connection.borrow_mut())?
        .count)
    }

    pub(super) fn check_chain(&self, actor: &Agent, thread: &str) -> Result<()> {
        let limit = std::env::var("WARPAI_AGENT_MAX_HOPS")
            .ok()
            .and_then(|s| s.parse::<i64>().ok())
            .filter(|n| (1..=64).contains(n))
            .unwrap_or(8);
        ensure!(
            actor.id == Self::operator(&actor.project).id
                || self.hops(&actor.project, thread, i64::MAX as u64)? < limit,
            invalid_state(
                "Thread limit reached. Return a result or wait for a new operator instruction."
            )
        );
        Ok(())
    }

    pub(crate) fn delivery_status(&self, project: &str, message: &Message) -> Result<Value> {
        let chain = message.thread_id.as_ref().unwrap_or(&message.id);
        let observation = diesel::sql_query(
            "SELECT * FROM events WHERE project=? AND resource=?
            AND kind='native_delivery_observed' AND json_extract(payload,'$.message_id')=?
            AND json_extract(payload,'$.phase')!='reminder' ORDER BY sequence DESC LIMIT 1",
        )
        .bind::<Text, _>(project)
        .bind::<Text, _>(message.task_id.as_ref().unwrap_or(&message.id))
        .bind::<Text, _>(&message.id)
        .get_result::<EventRow>(&mut *self.connection.borrow_mut())
        .optional()?;
        let payload = observation
            .map(|row| serde_json::from_str::<Value>(&row.payload))
            .transpose()?
            .unwrap_or_default();
        let (delivery, channel) = match payload["phase"].as_str() {
            Some("mcp_wait") => ("returned", Some("mcp_wait")),
            Some("observer_submitted") => ("submitted", Some("pi")),
            Some("steer_submitted") => ("submitted", Some("pi_steer")),
            Some("observer_claimed") => ("uncertain", Some("pi")),
            Some("steer_claimed") => ("uncertain", Some("pi_steer")),
            Some("submitted") => ("submitted", Some("pty")),
            Some("cancelled") => ("cancelled", Some("pty")),
            Some(_) => ("uncertain", Some("pty")),
            None => ("queued", None),
        };
        #[derive(QueryableByName)]
        struct Outcome {
            #[diesel(sql_type=Text)]
            kind: String,
        }
        let result = diesel::sql_query("SELECT kind FROM messages WHERE project=? AND reply_to=? AND sender=? AND recipient=?
            AND kind IN ('result_succeeded','result_failed','result_blocked') ORDER BY sequence DESC LIMIT 1")
            .bind::<Text,_>(project).bind::<Text,_>(&message.id).bind::<Text,_>(&message.to).bind::<Text,_>(&message.from)
            .get_result::<Outcome>(&mut *self.connection.borrow_mut()).optional()?;
        let reply = result
            .as_ref()
            .map(|o| o.kind.trim_start_matches("result_"));
        let stale = self.stale_followup(message)?;
        let cancelled = message.acknowledged && self.cancelled_message(project, &message.id)?;
        Ok(
            json!({"message_id":message.id, "chain_id":chain,"parent_message_id":message.reply_to,
            "hop_count":self.hops(project,chain,message.sequence)?, "channel":channel,
            "delivery":if cancelled {"force_cancelled"} else if message.acknowledged {"acknowledged"} else {delivery},
            "execution":reply.unwrap_or("unknown"),"reply":reply,"expects_result":message.kind=="request",
            "stale":stale,"retry_safe":if delivery=="uncertain" && !message.acknowledged && reply.is_none() {None} else {Some(false)}}),
        )
    }

    pub(crate) fn reminder(
        &self,
        actor: &Agent,
        run: &str,
        idle: Option<std::time::Duration>,
    ) -> Result<Option<String>> {
        if std::env::var("WARPAI_AGENT_FOLLOW_UP").as_deref() == Ok("0")
            || idle.is_some_and(|d| d.as_secs() < 60)
        {
            return Ok(None);
        }
        let cutoff = now().saturating_sub(if idle.is_some() { 60_000 } else { 600_000 });
        #[derive(QueryableByName)]
        struct Due {
            #[diesel(sql_type=Text)]
            id: String,
        }
        let due=diesel::sql_query("SELECT m.id FROM messages m JOIN events e ON e.project=m.project AND e.resource=m.id
            WHERE m.project=? AND m.recipient=? AND m.kind='request' AND m.acknowledged=0 AND m.task_id IS NULL
            AND e.kind='native_delivery_observed' AND json_extract(e.payload,'$.run')=?
            AND json_extract(e.payload,'$.phase') IN ('mcp_wait','submitted','observer_submitted','steer_submitted','reminder')
            AND NOT EXISTS(SELECT 1 FROM messages r WHERE r.reply_to=m.id AND r.kind IN ('result_blocked','result_succeeded','result_failed'))
            GROUP BY m.id HAVING MAX(e.observed_at)<=? AND SUM(json_extract(e.payload,'$.phase')='reminder')<2
            ORDER BY m.sequence LIMIT 1")
            .bind::<Text,_>(&actor.project).bind::<Text,_>(&actor.id).bind::<Text,_>(run)
            .bind::<BigInt,_>(cutoff as i64).get_result::<Due>(&mut *self.connection.borrow_mut()).optional()?;
        if let Some(row) = due {
            self.observe_native_delivery(actor, run, &row.id, None, None, "reminder")?;
            return Ok(Some(row.id));
        }
        Ok(None)
    }

    pub(crate) fn outstanding_messages(&self, project: &str, after: Option<u64>) -> Result<Value> {
        let rows=diesel::sql_query("SELECT id,sender,recipient,body,subject,thread_id,reply_to,task_id,revision,kind,acknowledged,sequence
          FROM messages WHERE project=? AND acknowledged=0 AND sequence>? ORDER BY sequence LIMIT 51")
          .bind::<Text,_>(project).bind::<BigInt,_>(i64::try_from(after.unwrap_or_default())?)
          .load::<MessageRow>(&mut *self.connection.borrow_mut())?;
        let (messages, cursor) = bounded_items(
            rows.into_iter()
                .map(MessageRow::message)
                .map(|m| (m.sequence, m)),
            50,
        )?;
        Ok(json!({"messages":messages,"cursor":cursor}))
    }

    pub(crate) fn outstanding_count(&self, project: &str) -> Result<i64> {
        self.count(
            "SELECT COUNT(*) AS count FROM messages WHERE project=? AND acknowledged=0",
            &[project],
        )
    }

    pub(super) fn cancelled_message(&self, project: &str, id: &str) -> Result<bool> {
        Ok(self.count("SELECT COUNT(*) AS count FROM events WHERE project=? AND resource=? AND kind='message_force_cancelled'", &[project,id])?>0)
    }

    pub(super) fn force_cancel_message(
        &self,
        actor: &Agent,
        id: &str,
        reason: &str,
    ) -> Result<Value> {
        text(reason)?;
        ensure!(
            !reason.trim().is_empty(),
            invalid_input("Provide a cancellation reason")
        );
        self.budget_available()?;
        let changed = diesel::sql_query(
            "UPDATE messages SET acknowledged=1 WHERE project=? AND id=?
            AND acknowledged=0 AND task_id IS NULL AND kind IN ('message','request')",
        )
        .bind::<Text, _>(&actor.project)
        .bind::<Text, _>(id)
        .execute(&mut *self.connection.borrow_mut())?;
        ensure!(
            changed == 1,
            invalid_state("Message is no longer pending in this project")
        );
        diesel::sql_query("UPDATE messages SET acknowledged=1 WHERE project=? AND reply_to=? AND kind='question' AND acknowledged=0")
            .bind::<Text,_>(&actor.project).bind::<Text,_>(id).execute(&mut *self.connection.borrow_mut())?;
        self.record(
            &actor.project,
            "message_force_cancelled",
            &actor.id,
            Some(id),
            None,
            json!({"reason":reason,"execution_stopped":null}),
        )?;
        Ok(json!({"message_id":id,"delivery":"force_cancelled","execution_stopped":null}))
    }
}
