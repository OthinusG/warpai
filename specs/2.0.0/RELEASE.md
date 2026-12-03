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

### Published acceptance

Published Warpai 2.0.2 and Companion 6.2.0 at 2026-12-02T19:36:16Z from
`90f599322e873c52e5deb455786ffd9223dda1d3`. PR #15 was fast-forwarded into
`main` after run 46899627667 passed both protocol suites, native application
checks, and 1,176 UI captures per desktop. The macOS regression probe verified
that passive callbacks and equivalent scenes do not submit Metal frames, while
changed scenes and explicit captures still submit.

Formal Actions runs 46915900476 (macOS and Companion, attempt 2), 46935024555
(Windows), and 46933789821 (Linux x64 and ARM64) succeeded. Independently
downloaded and hashed all 19 assets and checked all public URLs. Linux manifests
match the tagged source and glibc 2.31 baseline. The macOS DMG passed read-only
version, architecture, identity, icon, and strict signature checks. Its SHA-256
is `32f142495eb12ee904fde3c0b6c715c992fbe738964ef2cd40af91c935654cc1`.
GPU utilization on the reporter's Mac awaits a comparable sample of 2.0.2.

### Public download surfaces

The bilingual default-branch READMEs and installation guides were synchronized
in `b8b500d73`. GitHub Pages deployed `c9d616472` (run 47013897769). The Jekyll
build rendered 36 HTML pages and matched all 13 installer links. Live checks
confirmed the versions and links on 14 bilingual pages.

The Homebrew tap cask and README were synchronized in `4a23201`. The public
ARM64 DMG was downloaded separately and matched the release SHA-256. Homebrew
metadata, style, strict online cask audit, fetch, and installation dry-run
passed. No application installation was performed.
