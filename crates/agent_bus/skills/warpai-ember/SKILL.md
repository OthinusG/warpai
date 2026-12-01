---
name: warpai-ember
description: Save durable project knowledge, draft an account-wide memory for owner publication, or recall relevant Warpai memory on demand.
---

# Warpai Ember

- For a project save, capture the durable conclusion, when it applies, and its
  evidence. Publish typed context with `warp_context_publish`; when available,
  provide the exact source revision. Read the existing slot and its current
  version with `warp_project_bootstrap` before using `warp_project_memory_update`
  to create or replace it. For tracked work include the task ID and revision
  so the finding becomes searchable after acceptance. Skip transient progress.
- For recall, use `warp_memory_search` with `scope: project` for this project,
  `scope: global` for account-wide knowledge, or `scope: both` when both apply.
  Open only useful hits with `warp_context_get` or `warp_memory_get`, using the
  exact reference from search. Check the source revision before relying on a
  finding about current code.
- For an explicitly account-wide save, draft a TOML note with `key`, `title`,
  and `body`, omitting `project`. Present it to the owner for publication.
  Propose a one-line `brief` only when explicitly asked to pin it. Leave
  publication and pinning to the owner.
- Read or refresh the fixed startup notes with `warp_memory_brief` if the
  client has no current startup brief. Keep secrets out of both memory layers.
