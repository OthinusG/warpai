# Warpai 2.1.1 — Guardian process management and retention

**Status** Proposed product and technical specification, 2026-12-22. Investigation baseline `d974f82d3`. No implementation or release is implied.

## 1. Product contract

Users manage running commands. Guardian owns the PTYs required to keep those commands interactive across a disconnect. A managed login shell can outlive many commands. Its existence alone must never create a process row.

| Action | Required outcome |
| --- | --- |
| List | Show each running managed workload once, including attached unkept work and detached kept work. Remove it on exit even when its shell survives. |
| Run | Start the requested command exactly once with retention enabled before acknowledging launch. Preserve literal arguments and background operation. |
| Keep | Enable retention on the existing workload without restarting, wrapping, duplicating or changing its PID. |
| Unkeep | Disable retention without interrupting the attached command. Subsequent connection loss stops it. |
| Stop | Terminate the selected workload, verify exit and release its resources. Preserve an attached login shell and unrelated work. |
| Resume | Reattach to the same detached workload with its existing terminal state. Never relaunch the command. |

Move retention controls from Agents to **Warpai Processes**. Show only the applicable action for each eligible row. CLI and desktop must agree after refresh, reconnect and writer changes.

Scope includes Guardian-owned foreground jobs in supported native shells and explicit managed runs. Ordinary background jobs started with shell job control, arbitrary OS processes, raw sshd PTYs and other terminal multiplexers are outside this proposal. Keep does not promise survival across a server reboot, Guardian failure or explicit process exit. Agent collaboration, message history and task assignment remain independent.

Preserve the platform and admission constraints in [Local Agent retention](../2.1.0/LOCAL-KEEP.md), [Guardian](../2.1.0/GUARDIAN.md) and [CLI integration](../2.1.0/INTEGRATION.md). This proposal replaces the earlier Agents placement and session-oriented list semantics for compatible peers. Keep direct shell invocation native. Do not require an Agent plugin for process management.

## 2. Incident record and evidence

The four reports refer to the same SSH account on LinuxMac. Screenshot identifiers below are display prefixes, never authorization tokens.

| Report | Observation | Explanation and confidence |
| --- | --- | --- |
| 1 | Agents showed both Keep and Unkeep beside `qoder-cn-5d530360` while starting. | Confirmed rendering defect. The controls iterate over both actions and use Agent visibility. |
| 2 | Processes showed `zsh` twice within one row, ID `72038907`, while the Agent was visible. | Confirmed data-model gap. The catalog describes the launch program and label. It lacks an independent current foreground workload. The historical PID mapping is unavailable. |
| 3 | The idle Agent returned “Retention not confirmed. Keep the original pane open.” | Confirmed loss of error detail. The failing server check remains unknown. Agent idle means waiting for work and does not imply an idle shell. |
| 4 | After `warpai run qodercn`, rows showed `qodercn` (`67b60a18`) and `zsh` (`72038907`) in project `19456ecf`. | Two distinct session IDs are consistent with the prehosted login PTY and explicit run PTY. The parent helper must not create a second visible workload. |

Read-only SSH inspection on 2026-12-22 found Companion 6.2.0, protocol 1, and a Guardian process at the initial sample. The account catalog query later returned zero records. The reported Qoder process and both session IDs were unavailable. Other shells belonged to herdr. These observations do not establish why the earlier request failed, whether retention was ever set, or whether Guardian was available at click time. No mutation or disconnect reproduction was performed.

### Source trace at the baseline

| Layer | Evidence | Consequence |
| --- | --- | --- |
| Desktop | [Agents caller](../../app/src/agent_communication/panel.rs#L2274), [button pair](../../app/src/agent_communication/panel_processes.rs#L222), [request handler](../../app/src/agent_communication/panel_processes.rs#L595) | A name and success boolean cannot represent per-workload policy or distinguish failure stages. |
| CLI | [parser](../../crates/agent_bus/src/companion_ctl.rs#L110), [error handling](../../crates/agent_bus/src/companion_ctl.rs#L501), [list](../../crates/agent_bus/src/companion_ctl.rs#L788) | Keep requires an exact Agent identity. Unkeep also accepts an explicit ID. Filtering live catalog rows still includes idle hosts. |
| Protocol | [AgentRetention](../../crates/remote_protocol/proto/remote_server.proto#L58), [AccountCatalogRow](../../crates/remote_protocol/proto/remote_server.proto#L174), [dispatch](../../crates/agent_bus/src/companion.rs#L411) | Explicit-run mutation accepts only Unkeep. Writer attachment and guarded policy cannot tell clients whether retention is enabled. |
| Guest lookup | [SSH resolution](../../crates/agent_bus/src/ssh_remote.rs#L1037), [guest lookup](../../crates/agent_bus/src/companion_guests.rs#L281), [foreground proof](../../crates/agent_bus/src/companion_guests.rs#L212) | An online Agent may lack a unique registered owner matching the Guardian PTY. |
| Guardian | [initial policy](../../crates/agent_bus/src/companion_terminals.rs#L1107), [shell retention](../../crates/agent_bus/src/companion_terminals.rs#L1484), [disconnect](../../crates/agent_bus/src/companion_terminals.rs#L1587) | Explicit runs start retained. Native shells require verified ownership and an active writer to change policy. |
| Refresh | [writer observation](../../crates/agent_bus/src/companion_terminals.rs#L1641), [catalog projection](../../crates/agent_bus/src/companion.rs#L536) | A kept owner may override the label. Lock contention can leave observations unavailable. The program still comes from the original launch. |
| Cleanup | [owner recheck](../../crates/agent_bus/src/companion_terminals.rs#L649), [shell stop](../../crates/agent_bus/src/companion_terminals.rs#L2407) | Failed foreground proof can clear retention. Hanging up the login shell can close the pane. These are risks distinct from a rejected Keep. |

### Determine the actual Keep failure before changing behavior

1. Reproduce on a disposable managed Linux SSH pane with a matching desktop and Companion. Record build IDs, negotiated capabilities and whether the shell was prehosted. Use a second pane for control so the foreground job stays unchanged.
2. Launch `qodercn` directly. Compare the panel request and exact-name CLI request on equivalent fresh runs. Capture the first failing stage and sanitized error code. Separate SSH transport, Guardian discovery, account admission, ordinary broker lookup, owner match, writer validation and policy write.
3. At registration, click, acknowledgement and disconnect compare PID, kernel start time, PGID, TPGID, SID, controlling TTY, Guardian PTY leader and writer generation. Check for wrapper processes and MCP children. Verify exact account, route and project after changing directories. Never infer ownership from an executable name.
4. If the request succeeds, read policy back immediately and after the next owner check. Distinguish a rejected write, a lost reply, later revocation and a stale panel. Repeat with an ordinary long-running foreground command and an explicit run.
5. Record a minimal failing fixture and the first divergent check before marking the incident resolved. Do not collect environment values, full argv, terminal content, credentials or raw SSH diagnostics. Never weaken identity validation to make a fixture pass.

## 3. Ownership and lifecycle

Reuse the current Guardian session registry, PTY reader, writer fencing and catalog. Derive a live workload view in Guardian for both consumers. No second daemon, general process scanner or durable process database is required.

| Launch path | Internal resources | Visible result |
| --- | --- | --- |
| Managed SSH login at prompt | Login PTY and shell | Empty |
| Direct `qodercn` or `sleep 300` | Existing login PTY and verified foreground job | One unkept row for the job |
| `warpai run qodercn` | Login PTY with control client and dedicated managed PTY | One retained row for the explicit run |
| `warpai run --background -- sleep 300` | Dedicated managed PTY without writer | One detached retained row |
| Two independent copies of the same command | Two distinct verified jobs | Two independently addressable rows |
| Explicit `warpai run zsh` | Dedicated user-requested shell | One retained row, even though the program is zsh |

### Identity and discovery

- Preserve the account, route, service boot, owning project, session ID and run ID. Keep attachment generation separate from job identity. A resume rotates the writer while the workload remains the same.
- A login PTY can host A and then B under one session/run pair. Assign a fresh opaque workload ID to each verified job lifetime. Bind it internally to the PTY and native process generation. An explicit single-workload run can reuse its existing session ID for compatibility. Never use a PID alone.
- On Unix, inspect the owned PTY's foreground group. Cross-check session membership, controlling TTY, process generation and group ownership. Treat a pipeline as one foreground job. Exclude the verified host shell at its prompt. A child launcher or plugin is insufficient evidence of a new job.
- Associate a run or resume client with its actual managed target through the verified launch/attachment relationship. Suppress the transport helper only. Do not deduplicate by program, Agent name, project or ancestry alone. A failed launch leaves no phantom row.
- Keep an optional verified Agent alias for lookup and display. Use a safe executable basename without arguments as the default title. User rename changes presentation only. Preserve the original login scope for reattachment after a verified checkout change.
- Distinguish confirmed exit, temporary foreground loss and unavailable observations. A transient failed read must never authorize a different job or transfer retention. Recheck the same generation before acting. If ownership remains uncertain, disable mutation and report uncertainty. Never keep a successor by inheritance.

### State transitions

| Current state | Event | Result |
| --- | --- | --- |
| Attached, unkept | Keep succeeds | Same job, attached and kept |
| Attached, kept | Unkeep succeeds | Same job, attached and unkept |
| Attached | Repeat desired policy | Idempotent success for the same verified generation |
| Attached, unkept | Writer lost | Stop owned work and retire the disconnected host when safe |
| Attached, kept | Writer lost | Preserve PTY and job, expose Resume |
| Detached, kept | Resume succeeds | Same job, fresh writer generation, still kept |
| Detached, kept | Unkeep requested | Proposed safeguard: require Resume first. Stop remains an explicit alternative. |
| Any live job | Stop | Revalidate target, request termination and wait for authoritative exit |
| Any live job | Confirmed exit | Remove row, clear policy and alias, retain internal exit receipt only as required |
| Pending action | Target or writer replaced | Reject stale mutation and refresh without touching the successor |

Serialize retention changes with writer rotation, disconnect and exit under existing ownership synchronization. Acknowledgement must identify the committed target and policy. If disconnect wins, return a stale or detached result. If Keep wins, disconnect must preserve that generation. Never replay a launch after an uncertain write.

For a native foreground job, Stop targets only its proven process group. Protect the login shell and unrelated groups. For an explicit run use existing dedicated PTY shutdown. Recheck before escalation, report timeout or partial failure, and retain the row while still running. Never fall back to hanging up a shared shell on ambiguous ownership. After a detached native job exits, release the unused host without running another command.

## 4. Hidden defects and corrective actions

**Confirmed** describes baseline behavior visible in code. **Risk** describes a failure to exercise, including regressions the new design must prevent. Each row has its own acceptance check.

| ID | Evidence and user impact | Proposed fix | Verification |
| --- | --- | --- | --- |
| H01 P0 | **Confirmed** Keep requires an Agent name while Unkeep can address a run. An ordinary program cannot use the same controls. | Make both verbs set the desired policy on a verified workload ID. Resolve existing Agent aliases to that operation. Extend CLI, protocol and service together. | Keep, Unkeep and Keep again on a plain foreground sleep with no MCP registration. PID remains unchanged. |
| H02 P0 | **Confirmed** The list omits actual retention. An attached job can be either kept or unkept. | Read retention and writer state from one live generation. Return independent optional booleans and refresh after acknowledgement. | Toggle from a second pane. The first pane and JSON agree without reopening either pane. |
| H03 P0 | **Confirmed** Stopping a hosted shell can send SIGHUP to its leader. This can close the entire pane. | Separate foreground group termination from dedicated PTY shutdown. Refuse uncertain targets. | Stop a foreground pipeline. Both members exit, the same shell accepts the next command, and a sibling pane survives. |
| H04 P0 | **Confirmed** Session liveness survives command exit. A shell may remain listed after its job ends. | Project live jobs before display, selection, pagination and MRU lookup. Keep internal receipts private. | After normal exit, crash and Stop, no selectable row remains. The next command starts unkept. |
| H05 P0 | **Confirmed** [SSH execution](../../crates/agent_bus/src/ssh_files.rs#L74) discards stderr. The panel collapses failures into a boolean. | Return bounded structured result codes through the control channel. Preserve transport errors and map known codes to localized messages. Never display raw stderr. | Inject missing Guardian, conflict, unsupported peer and lost reply. Each has a distinct safe outcome. |
| H06 P0 | **Risk** A temporary owner lookup failure can clear policy and trigger shutdown after detach. | Distinguish observation failure from verified owner exit. Retain only the original generation during bounded revalidation. On unresolved identity, report degraded state and block unsafe actions. | Simulate an unavailable process read, foreground handoff and real exit separately. Verify no successor inherits retention. |
| H07 P0 | **Risk** Session/run IDs alone can identify successive jobs in the same shell. A delayed Stop or Keep for A could reach B. | Compare a workload generation in addition to existing fences under the mutation lock. Invalidate prior aliases and pending actions on exit. | Replace A with B before delivering A's request, including simulated PID reuse. B remains unchanged. |
| H08 P0 | **Risk** Agent broker identity can diverge from Guardian ownership across checkouts or wrapper processes. | Resolve exact aliases through the broker and verify native ownership independently. Permit verified ID control without the broker. Reject ambiguous names and cross-route fallbacks. | Test an MCP child, two matching aliases, login followed by cd, wrong project and a local namesake. |
| H09 P0 | **Confirmed** [Bare stop](../../crates/agent_bus/src/companion_ctl.rs#L1398) can address all managed runs. A missing selector must never widen a row action. | Keep legacy bulk semantics isolated. Require an explicit validated target on every desktop request. Never convert parse failure, an empty ID or a stale target into bulk Stop. | With two jobs, invalid, missing UI and expired targets stop neither. Exercise legacy bulk only in an isolated fixture. |
| H10 P1 | **Confirmed** [Resume eligibility](../../app/src/agent_communication/panel_processes.rs#L25) accepts unknown attachment as potentially detached. A busy registry may omit writer state. | Require confirmed detached and retained state for normal Resume. Disable controls while unknown and refresh. Preserve explicit takeover fencing. | Force lock contention. No second writer or incorrect toggle appears. Controls recover on a valid snapshot. |
| H11 P1 | **Risk** Concurrent Keep, Unkeep, Resume and disconnect can yield a late success on the wrong row. | Bind replies to route, workload and writer generation. Serialize writes, reconcile unknown outcomes by reading state, and discard obsolete callbacks. | Reverse reply order and rotate the writer. Only the current target updates. |
| H12 P1 | **Confirmed** [Row rendering](../../app/src/agent_communication/panel_processes.rs#L285) repeats equal label and program values. A kept alias can also replace a user label. | Keep display label, program and Agent alias separate. Prefer explicit rename, then program. Show a secondary value only if useful and distinct. | Rename, toggle retention and reconnect. The chosen name persists and equal fields appear once. |
| H13 P1 | **Risk** Aggregated shell output or labels can leak earlier commands into a successor's Logs or Rename. | Scope metadata and log boundaries to the verified job. If output cannot be isolated, make Logs unavailable for that job. Do not expose the full parent shell buffer. | Run A then B in one PTY using harmless markers. B never shows A's marker or rename. |
| H14 P1 | **Risk** A disconnected, unkept process has no writer to keep it alive. An apparently harmless toggle could terminate work. | Require reattachment before Unkeep. On writer loss during the request, return the authoritative result and never silently issue Stop. | Detached Unkeep leaves the job running. Resume then Unkeep preserves it until the next disconnect. |
| H15 P1 | **Risk** Older peers omit policy and job identity. Treating absence as false can offer invalid Keep or target the parent shell. | Negotiate support, distinguish unknown from false and disable unsupported mutations. Preserve legacy explicit-run management where safe. | Exercise old client/new server and new client/old server. No unsafe fallback or implicit launch occurs. |

## 5. CLI and protocol contract

Use the existing account route and optional `--project` filter. Default discovery spans checkouts on the selected account and route. A project filter narrows lookup without changing the login PTY's scope. Preserve exact-name lookup, literal arguments, opt-outs and existing explicit takeover behavior.

| Example | Meaning |
| --- | --- |
| `warpai list --json` | Machine-readable current workloads. Empty success returns an empty array. Discovery failure must not masquerade as empty success. |
| `warpai run -- qodercn` | Foreground retained launch. A control client waiting in the login shell is invisible. |
| `warpai run --background --name build -- sleep 300` | Detached retained launch with a user label. |
| `warpai keep --id <id>` / `warpai unkeep --id <id>` | Canonical unambiguous controls. The desktop always sends the full workload ID. |
| `warpai keep qoder-cn-5d530360` | Compatible exact Agent alias, resolved once and revalidated before mutation. |
| `warpai resume --id <id>` | Resolve the original session/run and attach a single writer. |
| `warpai stop --id <id>` | Request termination of that workload only. Distinguish requested from observed exit. |

Support positional IDs where unambiguous. Preserve existing name selectors. Reject ID/name collisions and nonunique prefixes with guidance to use a full explicit ID. Do not retry failed Agent resolution as a display-label search. Retain `logs`, `rename`, filtered list, selection and default resume against the same live view. Document the existing broad scope of bare Stop in help. Changing that CLI default requires a separate compatibility decision.

### Proposed representation

Example of one attached direct job, followed by a detached explicit run. Values are illustrative.

```json
[
  {
    "id": "0fe714af-09ac-4a41-aa02-30ac78b4de45",
    "name": "qodercn",
    "program": "qodercn",
    "state": "live",
    "attached": true,
    "retained": false,
    "project_id": "19456ecf-5360-48a7-9ce2-f87d7200113f"
  },
  {
    "id": "67b60a18-3075-4257-867f-b51dd176d7db",
    "name": "build",
    "program": "sleep",
    "state": "live",
    "attached": false,
    "retained": true,
    "project_id": "19456ecf-5360-48a7-9ce2-f87d7200113f"
  }
]
```

- Treat the protocol definition as the source of truth. Add optional workload identity and retention observations under a negotiated capability. Preserve existing field numbers, session/run meanings and absent-value semantics. Keep private ownership proofs server-side.
- Represent an idle host separately from an unavailable observation. Avoid returning idle hosts as selectable jobs. Snapshot pagination must account for workload changes even when the underlying session catalog revision stays constant. Read-only polling must not extend the service idle lifetime.
- A targeted mutation carries the authenticated fence, resolved session/run, workload identity, desired policy and observed writer generation where applicable. Reject contradictory selectors. Check ownership again at execution. Return the affected identity and committed policy or a classified error. Extend Stop targeting as well as retention.
- Inspect all ID consumers before exposing job IDs. Resolve workload IDs back to original session/run IDs for Resume, Logs, Rename and Stop. Never feed an opaque workload ID directly to a session-only endpoint. Existing session IDs must not silently retarget a later native command.
- On legacy peers keep safe explicit-run operations available. A missing observation means unknown. Show an upgrade hint where exact workload management is unavailable. No fallback from SSH or WSL to local Guardian. Platforms without Unix job control must use their verified native ownership mechanisms or report unsupported discovery.

### Failure presentation

| Condition | Suggested UI copy | Recovery |
| --- | --- | --- |
| No managed owner | This process is outside a managed terminal. | Keep the pane open. Explain managed entry for the next launch. |
| Name collision | More than one process matches. | Select by full ID. |
| Stale job or writer | The process or connection changed. | Refresh and require a fresh action. |
| Guardian unreachable | Guardian is unavailable on this host. | Preserve route and last known state as stale. |
| Incompatible peer | Update Companion to manage this process. | Suppress unsupported actions. |
| Lost acknowledgement | Retention status is unknown. Keep the pane open. | Read back the matching job before confirming. |
| Stop requested | Stopping… | Await observed exit. Show a timeout if it stays alive. |

## 6. Desktop behavior

Agents retains collaboration state, Send to Agent and History. Remove both retention buttons, their inline feedback and any dependency on Agent visibility for process control. Keep Manage processes, Back, New process and existing visual conventions. Update localized strings, accessibility labels, CLI help and documentation that directs users to Agents.

| Row state | Primary action | Other actions |
| --- | --- | --- |
| Attached, retention off | Keep | Rename, Logs, Stop |
| Attached, retention on | Unkeep | Rename, Logs, Stop |
| Detached, retention on | Resume | Rename, Logs, Stop |
| Unknown or pending | Disabled status or progress | Disable actions that require missing proof |
| Exited | Remove row | No stale actions |

Use the existing two-column layout. Display one title, a distinct optional subtitle, attachment and retention state, short ID and project. Keep full IDs in action bindings. Hide inapplicable actions. On success refresh the authoritative row. On error keep feedback beside the affected job. Clear feedback on target change. Distinguish loading, empty, unreachable and unsupported states. Verify keyboard focus, accessible labels, narrow panel widths, long translated strings and light/dark themes.

## 7. Implementation sequence

1. **P0 — Reproduction and diagnostics.** Trace the real failure through SSH, CLI, guest resolution and Guardian. Add a failing regression fixture and classified failures before altering the policy path.
2. **P0 — Guardian identity.** Implement the workload projection and lifecycle in companion_terminals, companion_guests and companion. Verify shell return, explicit runs, nested helpers, process replacement and detached cleanup.
3. **P0 — Protocol and controls.** Extend remote_server.proto, update generated bindings through the repository workflow, then update ssh_remote, ssh_files and companion_ctl. Enforce target-specific Keep, Unkeep and Stop. Preserve account and project fences.
4. **P1 — Consumers.** Move all list, lookup, resume, logs, rename and desktop actions onto the same verified view. Update panel.rs, panel_processes.rs, help, translations, fixtures and prior usage guidance together.
5. **P1 — Verification.** Run the matrix below, attach sanitized evidence to the implementation review, and document platform capability gaps. Do not claim the original incident fixed from unit tests alone.

## 8. Acceptance and release checks

Use disposable fixtures with independent projects and a valid Git HEAD. Do not terminate existing user work. Compare JSON and Processes after every transition. Record only sanitized build, route, action, result, process continuity and writer observations.

| Test | Procedure | Pass condition |
| --- | --- | --- |
| T01 | Open managed Bash and Zsh at the prompt, then run a plain foreground command. | Zero, then one row. No host label, no MCP dependency. |
| T02 | Start Qoder CN directly. Let it reach idle. Click Keep, close the original pane, reconnect and Resume. | One row, acknowledged policy, same PID/start time, interactive state preserved, one writer. |
| T03 | Repeat T02 with actual SSH transport loss. Repeat without Keep. | Kept work survives. Unkept work exits and disappears. |
| T04 | Resume, Unkeep and continue typing before disconnect. | No immediate termination. The next disconnect stops the same job. |
| T05 | Run Qoder CN via run, then test a background command and an explicit zsh. | Exactly one row per requested command, all initially retained. No helper duplicates. |
| T06 | Stop a direct job and a dedicated run separately. Compare a second same-name job. | Correct group exits, original attached login shell survives, other job unaffected. |
| T07 | Exit normally, crash, then start a successor in the same shell. Replay a stale request. | No old row, policy, label or log leakage. Stale request rejected. |
| T08 | Change checkout after login, test exact alias and ID from a second pane, then use a wrong project. | Valid lookup works and resumes original scope. Mismatch fails closed. |
| T09 | Simulate missing broker, owner mismatch, writer takeover, transient lookup loss and response loss. | Safe diagnostic per stage, no duplicate launch, no policy transfer. |
| T10 | Exercise local, SSH and WSL isolation, incompatible peers and opt-outs. | No cross-route mutation. Native shell syntax, arguments and opt-outs survive. |
| T11 | Check panel navigation, empty/error states, narrow layout and external CLI changes. | No Agents controls, no repeated title, correct single action and refreshed state. |
| T12 | Exercise pagination, session churn, hidden idle hosts, concurrent list and service idle exit. | No phantom selectable jobs, no stale action succeeds, polling does not pin Guardian. |

Run focused parser, Guardian, guest and desktop tests first. Include default and platform builds where supported.

```sh
cargo test -p warp-agent-bus companion_ctl
cargo test -p warp-agent-bus native_shell_keeps_only_the_registered_foreground_process
cargo check -p warpai --bin warpai
cargo check -p warpai --bin warpai --features warp_platform
```

Confirm filters execute the intended tests. Add direct regression tests for H01–H15 and exercise desktop builds on macOS, Windows and Linux. Test Linux SSH Bash/Zsh with a matching Companion as the incident gate. Record unavailable platform checks explicitly. The release evidence must include the original failure stage, before/after reproduction, retained PID continuity, working Unkeep, targeted Stop and a clean shell prompt after exit.
