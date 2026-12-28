# Task recovery after session loss

Tasks belong to the project. Closing a terminal, losing the issuer or restarting
Warpai must not remove the task, require the original participant to be online,
or imply that an external process stopped.

1. Resolve visible tasks by project and task ID through existing list and detail
   permissions. Include assignee availability independently of the Agent page.
2. Return the most recent durable progress, submission or failure with its original
   revision and kind in task detail. Never promote a checkpoint to a submission.
3. Keep human cancellation available in both modes, including without a live
   Coordinator. Cancel directly when the owning run is offline, preserving unknown effects.
   Keep live cancellation cooperative. Check versions and authorize replacement work separately. Never auto-retry.
4. Verify with a file-backed broker store reopened without the original sessions,
   a fresh project participant, stale versions, submitted results and cancellation.
   Check UI build and protocol tests on GitHub. Older peers may omit new fields.
