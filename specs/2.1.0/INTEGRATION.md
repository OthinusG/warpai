# Guardian CLI and Processes integration

Integrate `feat/2.1.0` followed by `feat/2.2.0` into `fix/2.1.0`, starting from
`origin/main` at `a75af60bd`. The feature branches share a Guardian
implementation. Their CLI, product, and wire contracts are recorded in
`../2.0.0/CLI.md` and the accompanying 2.1.0 specifications.

- Resolve overlapping desktop, Companion, and CI changes against their callers.
  Preserve the published 2.0.2 release records, shared memory, and redraw behavior.
- Keep the guarded CLI and SSH/WSL Processes panel on their existing scoped
  Guardian routes. Check the single-writer, detach, and resume paths.
- Verify both feature tips and the selected main tip are ancestors of the
  integration branch. Run shell, workflow, and relevant regression checks.
- Dispatch communication and remote Companion validation on the integration
  branch, including desktop builds and native capture where supported.
  Keep release workflows outside this validation.

## Collaboration layout correction

Use the existing desktop design tokens and the two annotated overview captures
as the reference for the affected states. Tasks, Memory, and Agents share a
heading inset and full-width section rules. The Project overview keeps the
agent list or empty state, local focus actions, Send to Agent, and History in
the same section on local, SSH, and WSL projects. Preserve existing button
availability and the history and task detail flows.

In Features settings, retain the native separator and give it the same
standard gap above and below the Agent communication, Memory backup, SSH
Remote, WSL communication, and Data usage boundaries. Check the existing
native local, SSH, WSL, and settings captures on the corrected commit.
