# Warpai 2.0.0 release preparation

The owner authorized merging the validated feature branch into `main` and
starting the release on December 2, 2026. Check GitHub Actions every 20 minutes.

## Scope and gates

- Desktop 2.0.0 ships Warpai Ember, scoped memory management and local
  backup/restore. Companion 6.2.0 adds the corresponding SSH/WSL capabilities.
  SSH protocol major 1 and Agent Bus protocol major 2 remain supported.
- Verify the default and platform desktop builds, native memory and Settings
  captures, WSL acceptance, all Companion wire targets, and artifact-only
  installers before integrating into `main`.
- Keep public downloads pointed at the current release while 2.0.0 is a draft.
  Include the bilingual release notes in the tagged tree.
- Use the verified main source for immutable `v2.0.0`. Dispatch
  `release-macos.yml` with `artifact_only=false` and `auto_publish=false`.
  The existing Windows and Linux handoffs populate the draft. Formal
  publication follows package integrity and owner acceptance.

## Release hold

The owner stopped the initial draft build after observing continuous Metal
submission in a visibly idle macOS window. The macOS draft workflow was canceled,
the downstream jobs skipped, and no release record was created.

The owner selected 2.0.1 for the corrected release. Keep the original
`v2.0.0` tag. After verifying idle presentation, integrate the fix into
`main`, create immutable `v2.0.1`, and use the existing packaging handoffs.
The 2.0.1 notes cover Ember memory and macOS rendering together because
the initial release was canceled. Companion remains 6.2.0.

## 2.0.2

The owner stopped the 2.0.1 draft after the macOS and Companion packages
were built. Preserve both earlier tags and the 2.0.1 draft. Release the
verified follow-up as 2.0.2. Keep the three collaboration and settings
layout fixes in the implementation and acceptance records. The public
release notes carry the previously unreleased product changes.
