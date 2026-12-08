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
