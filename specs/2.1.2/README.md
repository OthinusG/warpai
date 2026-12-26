# Warpai 2.1.2 — Guarded detach and project-preserving Resume

## 1. Original defect: `Ctrl+B q` does not background guarded work

### 1.1 User situation

Work started through `warpai run` or guarded with `warpai keep` runs in the foreground of a Guardian-owned PTY. While attached, the user presses `Ctrl+B`, then `q` to move the workload into the background.

The expected result is:

1. The current terminal detaches from the attached workload.
2. The workload continues running with the same identity, PID and terminal state.
3. The process is not terminated, restarted or relaunched.
4. The current pane returns to a usable shell.
5. The keystrokes do not modify the prompt or become input to the workload.
6. The workload can later be reattached through Processes or `warpai resume`.

### 1.2 Observed behavior

The shortcut appears inactive. No detach occurs and the workload remains attached. When the key is not consumed by the detach action, `Ctrl+B` and `q` can instead be handled by the prompt editor, shell or workload as ordinary input. There is also no obvious alternative in the interface for moving the guarded workload into the background without the shortcut, so losing the key leaves no safe user-controlled way to detach without closing the pane or signalling the workload.

### 1.3 Root causes

#### Detach is a Guardian protocol operation, not shell job control

Guardian owns the workload PTY so the workload can outlive a disconnected writer. Moving it to the background is therefore not `Ctrl+Z`, `bg`, `&` or an ordinary terminal key forwarding operation. It requires an explicit transaction:

```text
key event
→ terminal keymap chooses the detach action
→ terminal writes the dedicated detach signal to the Guardian PTY
→ Companion revokes the writer while retaining the workload PTY and process
→ terminal returns to its shell
```

The shortcut only exists as `ctrl-b q` mapped to `TerminalAction::DetachGuardedTask`. The action writes the dedicated `DETACH_INPUT` signal only when the focused terminal model reports an active guarded attachment.

#### The shortcut is gated by asynchronous terminal state

The detach binding is exposed only in the dynamic `GuardedTaskAttached` keymap context. That context comes from `has_guarded_task_attachment()` on the terminal model, which depends on attachment lifetime information carried from Companion through the PTY output and parsed into terminal state.

The state must cross all of these boundaries before a key press:

1. Companion attaches the workload and emits the terminal lifetime marker.
2. The PTY/terminal parser records the attached state.
3. The terminal model exposes the updated state to the focused view.
4. The keymap context for the currently focused editor or terminal includes `GuardedTaskAttached`.
5. The key event reaches the terminal action instead of an editor binding.

If any boundary is delayed, scoped to another terminal model, not updated after focus changes, or missing because the PTY protocol and terminal side do not agree, the binding predicate is false. The shortcut then falls through to ordinary input handling. From the user's perspective, the key simply “does nothing,” even though the workload is attached.

#### Focus and input routing create silent fallthrough

Warp routes keys through the focused view and its keymap context. Terminal, prompt editor, alternate-screen terminal content and panel focus are distinct states. The detach action must remain reachable when the guarded workload is attached, including while the prompt editor is focused, without letting `Ctrl+B` or `q` leak into the prompt or workload. If the active focus context does not inherit the attachment context, the editor or terminal handles the keys normally and no detach signal is sent.

#### The capability has no separate, discoverable fallback

The user-facing background operation is effectively hidden behind one chord and its implicit attachment/focus conditions. It is not represented as a visible, separately invocable guarded-process action. When the chord does not match, the user has no safe in-band alternative that preserves the workload and returns to the shell. Closing the pane or interrupting the process can destroy or alter the workload, so a missing or stale context becomes indistinguishable from “backgrounding is unavailable.”

---

## 2. Original defect: Resume opens the wrong directory and loses Companion

### 2.1 User situation

A guarded workload has been detached while retained. The user selects it in the Processes panel and chooses Resume.

The expected result is:

1. Resume opens a new split without replacing the source terminal.
2. The resumed workload is the same detached workload, with the same PID and terminal state.
3. The new split returns to the original agent project directory.
4. The resumed terminal keeps the original local, SSH or WSL account and route.
5. Companion and the verified `warpai` command are available in the resumed split.
6. Only one writer attaches to the workload; repeated Resume requests do not create duplicate panes or writers.

### 2.2 Observed behavior

Resume creates a new pane, but the pane starts in the user's home directory, such as `/home/wqin`, instead of the original project directory. The folder chip reflects only that home path. The resumed shell also lacks a working Companion environment, so commands such as `warpai` are unavailable or the selected route no longer reports a usable Companion. The workload is not restored in its original project and execution environment.

### 2.3 Root causes

#### Task identity is intentionally separate from the workspace path

The account catalog identifies a workload through stable task, session, run, project and route identity. It deliberately does not store or expose the original workspace absolute path in the portable task record.

Consequently, Desktop cannot derive the project directory from the task name, executable, current pane or current working directory. The canonical root must be resolved through the authoritative Companion on the same account and route, for example through the guarded `__resolve-project --id <full UUID>` operation, which resolves the original project and returns its canonical root.

The original Resume path treats Resume as constructing command arguments and typing them into a new shell. It does not resolve the canonical project root, stage a directory switch, or arrange a verified target shell before running the resume operation. A new shell therefore starts in its login/home directory, producing `/home/wqin` and the wrong folder chip.

#### `resume` does not inherit a project directory from the original run

Companion can automatically enter the guarded project root for a `run` control request because that request carries the guarded project invocation. Resume is a separate reattachment operation addressed by workload/task ID and does not automatically reproduce the original processing directory.

Even when the correct Companion command is used, Desktop must resolve the canonical root separately and ensure the target interactive shell is in that directory before submitting `warpai resume --id <full UUID>`. Without that explicit step, the resumed workload attaches from the shell's default directory rather than the original project.

#### Verified `warpai` is created by interactive shell bootstrap, not by PATH alone

The `warpai` command used by guarded terminals is a verified shell function, not an assumption that some executable named `warpai` happens to be on `PATH`. It is registered only after an interactive shell bootstrap that checks:

- the shell is interactive and attached to a TTY;
- no conflicting command named `warpai` already resolves;
- the Companion executable exists at the expected account-specific location;
- the installation path and files are owned by the expected user;
- directories and files are not group- or world-writable;
- neither the executable nor relevant directories are symlinks;
- the installation manifest exists, is bounded and contains the expected SHA-256;
- the installed executable's checksum matches the manifest;
- WSL verification resolves the guest installation through the expected distro path;
- remote SSH has reached the interactive remote entry and bootstrap path.

A new split that starts a default shell, queues a raw argv into an unbootstrapped shell, or executes a non-interactive remote command does not establish this verified function environment. The binary may be absent from `PATH`, may be installed under another account/disto, or may fail verification. In each case the observable result is that Companion/`warpai` is unavailable even though a terminal pane exists.

#### Resume was modeled as command injection instead of interactive PTY reattachment

Guardian Resume rotates the writer attached to an existing detached PTY. It must preserve the workload's interactive terminal state and use the confirmed transport with a PTY. The original Desktop path instead contains a `Target::resume`-style argv builder and a `pending_guardian_resume` queue:

```text
Processes Resume
→ construct raw argv (guardian_resume_argv or local warpai resume argv)
→ open a split with the default shell
→ shell-quote the argv
→ queue it into the new pane's input
```

This bypasses the interactive transport contract. For a remote workload, a non-interactive control command is not equivalent to opening an interactive SSH/WSL pane and letting the shell bootstrap before running the resume command. For a local workload, it may execute an unverified binary or a command in the wrong account. The workload cannot receive the required interactive writer attachment through this path.

#### The new split does not inherit the source transport or shell context

The Resume split is created from the default shell choice rather than the source session's confirmed environment. It does not preserve all of the context required to reach the original workload:

- It does not anchor the split to the source pane group and base pane.
- It does not inherit the source shell type or shell family.
- It does not set `WARP_USE_SSH_WRAPPER=1` for a new SSH terminal.
- It does not reuse the source SSH arguments, authenticated control socket or confirmed route.
- It does not preserve the WSL distribution and WSL user for Windows guest sessions.
- It does not pass a verified `WARP_USE_SSH_WRAPPER` bootstrap into the wrapper entry.
- It does not wait for a newly bootstrapped remote session to match the original SSH identity before submitting `warpai resume`.

This causes remote contexts to collapse into a local default shell. A local shell cannot attach to an SSH or WSL Guardian workload, cannot resolve the remote project root, and does not contain the remote account's verified Companion. Falling back from a remote context to local execution is also explicitly invalid because it can address the wrong workload or create a local namesake.

For Windows WSL, the problem is stronger: the guest project root is a Linux path and cannot be used directly as the Windows host process startup directory. The split must start the correct WSL distribution/user shell and perform the directory change inside the guest. Using a generic shell or converting through a type that drops the WSL user loses both the guest account and its verified Companion installation path.

#### SSH requires a staged interactive bootstrap, not a raw remote command

A Warpified SSH terminal needs a specific chain:

```text
local interactive POSIX/WSL shell
→ WARP_USE_SSH_WRAPPER enabled
→ registered ssh wrapper from shell bootstrap
→ SSH interactive PTY with authenticated control path
→ remote warpai entry script
→ remote interactive shell bootstrap
→ verified remote warpai function
→ project directory switch
→ warpai resume --id <full UUID>
```

The original Resume path skips the chain and queues resume arguments into a newly created local shell. It cannot preserve the original SSH transport, cannot ensure the registered wrapper is used, cannot wait for the remote shell bootstrap, and cannot verify that the remote `warpai` function exists before submitting the resume request. Platforms or shells without the required interactive wrapper path must fail closed; raw SSH or local execution is not a valid fallback.

#### Resume has no staged asynchronous lifecycle

The required operation is a sequence of dependent states:

1. Validate the selected workload and its full UUID.
2. Resolve the canonical project root on the confirmed account and route.
3. Create a new split without replacing the source pane.
4. Start the correct local, WSL or SSH shell environment.
5. Wait for shell bootstrap and function registration.
6. For SSH, wait for the matching remote bootstrapped session.
7. Change to the canonical project root and confirm the command completed successfully.
8. Submit `warpai resume --id <full UUID>` through the verified function.
9. Track the new pane while the resume is pending or attached.
10. Clear the reservation on failure, detach, close or exit so a later Resume is possible.

The original model stores only a pending argument vector. It cannot distinguish “shell not bootstrapped,” “function not registered,” “remote session not ready,” “directory change failed,” “resume pending,” and “attached.” It may consume or submit a command before the target shell is ready, or treat an unconsumed pending input as though it had executed. This makes the wrong shell/cwd behavior and Companion failure silent and uncorrectable from the panel.

#### Resume requests are not fenced to the source route and pane

Resume must bind the request to the source window, pane group, base pane, session, account, route and generation. It must also reserve the workload immediately so repeated clicks leave one new pane and one writer. The original path has no equivalent route/focus reservation. An asynchronous result or pane creation can therefore be applied after focus or target changes, and repeated or stale requests can create multiple panes or race for the same detached workload. The new pane is also not tracked consistently across panel focus changes, detach, close or exit, so later Resume eligibility and reservation cleanup are not tied to the actual terminal lifecycle.

#### WSL and SSH route identity is lost when reduced to a command string

Local, SSH and WSL Guardian workloads belong to different accounts and routes even when they can run the same executable. A Resume request must preserve:

- the exact account and route;
- the original project identity and canonical root;
- WSL distribution and user, or SSH transport/socket/arguments;
- the interactive bootstrap and verified Companion context;
- the workload's full UUID and single-writer attachment state.

Reducing all of these to a local `warpai resume --id ...` argument vector discards the route and environment that give the workload its identity. The resulting pane opens in the default local shell, uses the default home directory, lacks the verified Companion function and cannot reproduce the original agent project.

---

## 3. Shared root cause

Both incidents come from treating Guardian operations as simple terminal text or local key handling instead of stateful, route-scoped, cross-process terminal ownership:

1. Detach depends on dynamic attachment state flowing from Companion into the focused terminal keymap before a key event, but the operation is exposed only through a shortcut with no discoverable fallback when that state or routing is missing.
2. Resume depends on authoritative project resolution and a confirmed interactive transport with verified shell bootstrap, but the original path reduces it to shell-quoted command arguments in a default new pane.
3. The workload catalog intentionally separates stable task identity from workspace location, while the verified `warpai` command intentionally depends on account, shell, installation and interactive bootstrap verification. Ignoring either contract produces the observed home directory and missing Companion.
4. Account/route continuity, focus/generation fencing and single-writer reservation are first-class parts of Guardian Resume; without them, Resume cannot preserve the original project, transport, account or workload identity.

## 4. Follow-up acceptance

- Recheck hosted and dedicated workload retention, stale targets, detach and staged Resume. Reject relative project roots before shell submission, including drive-relative Windows paths. Preserve absolute Unix, drive and UNC paths across host platforms.
- Keep requests visible on the current page. Repeated identical native observations must preserve the mailbox ID until state changes. Respect notification settings and keep private session content off desktop previews.
- Route Windows activation through the existing pane locator and honor mute. Verify with focused Rust tests, desktop builds and live SSH where reachable. Native permission, sound and foreground presentation require installed-app checks on each OS.

## 5. Linux SSH verification on 2026-12-26

The installed Companion reported version 6.2.0 protocol 1 but rejected
`ctl __resolve-project --id <uuid>` as an unknown command (invalid_target).
The Processes panel maps this to UnsupportedPeer. The verified Linux x64
installer from [run 51798431893](https://github.com/OthinusG/warpai/actions/runs/51798431893)
reports the same version and resolves the original fixture checkout. Its
Companion source at 8a4dcd640 differs from 2b2668f41 only in test coverage
within the agent bus and remote protocol crates.

SSH PTY tests used an independent Git checkout with a valid HEAD. Qoder CN
1.2.3 ran with an isolated home and no signed-in session. Zsh used the
Companion detach signal and Bash used an abrupt SSH client disconnect.
Both retained one foreground workload and preserved PID, start time and
working directory through Resume. Unkeep left the process alive, targeted
Stop removed the row and the same shell accepted a follow-up command.
Without an Agent alias the Node.js launcher appeared as node. An unkept
sleep exited on disconnect. Detached Unkeep was rejected for a dedicated run.

These checks cover the wire signal and CLI, not the physical shortcut or
split-pane rendering. The raw Linux review artifact from the linked run
contains a corrupted test binary. Use the installer artifact from that run.
