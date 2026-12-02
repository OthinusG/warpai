# Shared agent memory contract

- Keep project findings and immutable context revisions in the Agent Bus Store.
  Search only current slots and check context visibility before exposing hits.
- Store the curated library beside the desktop Agent Bus database, or in the
  SSH/WSL Companion account data directory shared by its project brokers.
  Each account and host imports its own library. The owner imports a complete
  TOML snapshot using the installed binary on that account. Validate the full
  snapshot before atomically replacing its previous contents.
- `warp_memory_brief` reads only pinned notes and returns the native project
  identity for owner configuration. The authenticated MCP initialize response
  puts the compact list first in its instructions. Startup reads use the live
  terminal and native directory fence without registering the Agent or changing
  readiness. A missing binding or unavailable library leaves initialization usable.
  Tool discovery retains the same bounded brief for clients that load tool
  descriptions upfront and omit server instructions.
- `warp_memory_skill` returns the bundled Warpai Ember instructions on demand. The MCP
  initialization and tool list advertise its entry point without its body.
- `warp_memory_search(query, scope?)` accepts `project`, `global` and `both`.
  Omitted scope preserves the existing combined search. Project search covers
  task-derived and owner-published project entries. Global search covers
  owner-published account entries. Results include at most eight hits per source,
  with bounded previews. Omit the query to browse current entries.
  Project results include exact references for `warp_context_get`.
  Curated results include a scope and key for `warp_memory_get`, plus a content
  digest so reads can detect edits between search and open.
- Derive scope from the authenticated broker caller. A shared note is content,
  and does not provide task, file, or execution authority. Publish only content
  suitable for the participating Agent's configured model provider.
- Keep explicit `warp_project_bootstrap` intact for supervision and existing
  callers. Keep `shared_memory_v1` for legacy tools and advertise
  `shared_memory_v2` for scoped search, initialization and skill discovery.
- Verify the byte budget, failed import rollback, shared and scoped retrieval,
  stale references, review promotion and retirement, and authenticated startup
  before tool discovery.
- Claude Code 2.1.292 in bare mode sent the fixed brief with its first request
  to an isolated loopback model fixture. The request contained neither the
  unpinned memory body nor the full skill.

## Memory management contract

- Advertise additive capability `memory_management_v1` on the local broker
  and Companion. Older brokers retain existing Ember/recall tools.
- `warp_memory_list(scope, cursor?)` returns at most sixteen entries, sorted by
  source then key. The cursor identifies the final returned source and key.
  Project combines visible current finding slots and curated project notes.
  Global reads only the bound host/account library. Return exact references for
  the existing detail tools and guarded deletion.
- `warp_memory_add(scope, key, title, body)` inserts an unpinned curated note,
  with a unique key per scope. Existing entries are never overwritten. Use
  the existing import validation and SQLite table. Interactive insertions have
  a 4,096-note account limit. Imports are still explicit
  full replacements and can overwrite notes added after the snapshot was made.
- `warp_memory_delete(scope, key, target)` matches a curated digest or exact
  finding slot version. Retire finding discovery without removing underlying
  context or history. Refuse hidden, stale, or still-pending finding slots.
  Only the native operator may delete fixed startup notes. The MCP skill requires
  direct user confirmation before deleting or writing account-wide content.
- Desktop uses the existing trusted local operator and scoped Companion
  command. Stale responses and confirmations are discarded when the project
  or terminal changes. SSH and WSL must use the focused project and its
  Companion-owned account library. Keep read pages and text drafts bounded to the existing
  native panel context.
- Keep the Memory entry in the live overview body with Tasks and Agents.
  Reuse the native scope controls, exact-reference detail reads and section
  divider. Render details in their own scroll area and preserve the list
  scroll state when navigating back. A slow or failed read keeps the list
  available and remains subject to the existing request and context checks.
- Verify pagination past one page, matching keys in different sources and
  scopes, project/host isolation, invalid and duplicate inserts, stale deletion,
  pinned-note protection, and visibility in recall after mutation. Validate
  both the native action routing and capability-gated MCP discovery.
- Native macOS and Windows capture checks the overview entry, both scope
  lists, the detail page and the back transitions using disposable notes.
  Validate desktop packaging with the existing artifact-only workflows.

## Memory backup contract

- Use the existing curated TOML schema for both directions. Read a consistent
  SQLite projection ordered by stored brief position, and preserve scope,
  titles, bodies, and briefs. An absent library exports an empty snapshot.
- Write a private temporary file beside the chosen destination and publish it
  atomically only when the destination is new. Bound the snapshot size to
  accommodate a full managed library including TOML escaping.
- Use native file pickers in local communication settings. Require explicit
  confirmation of a selected import. Validate the full snapshot before the
  existing atomic restore transaction. Use sanitized status strings in the UI.
- Expose export beside the existing import commands in the desktop bridge
  and remote Companion. The Ember skill supplies the commands and requires
  the user to identify the host/account and confirm any replacement.
- Verify round-trip scope and brief ordering, empty backups, failed imports,
  protection of existing destinations, and availability of the bundled skill
  through MCP. Check the desktop controls in the native CI captures.

## macOS idle presentation

- Process a native layer display only when the window has a pending render
  request. Keep the last scene available for captures and explicit presentation.
  An initial window, content invalidation, resize, backing-scale change, visible
  transition, or capture may request a frame. Preserve a request made while
  building the current scene.
- Keep AppKit presentation and interactive resize timing. When AppKit calls
  during a mutable application borrow, leave the request pending and re-arm
  display asynchronously.
- During active frames, bind the shared quad and viewport once per render
  pass. Use Metal's inline vertex bindings for rectangle, image, icon, and
  glyph instance payloads below 4 KiB and buffers for larger batches. Pack
  rectangle and glyph fields without changing their precision or addressing.
  See upstream Warp PR 12087 for the Metal submission approach.
- Native acceptance must replay unsolicited layer display callbacks after a
  successful draw and confirm they cause zero additional submissions. Verify
  changed render content and explicit capture each still submit a frame, and run
  the native interaction and resize capture suite. Check the shared shader
  layouts and native rendering of sparse text and populated terminal views.
  Use comparable visible idle samples to assess CPU/GPU changes on the
  reported hardware.
- When a real invalidation rebuilds an identical render scene, keep the last
  drawable. Compare ordered clip bounds, drawing primitives, image identity,
  and rendering configuration. Resize, backing changes, newly visible
  windows, and captures can force presentation independently of the scene.

## Collaboration and settings layout

- Render Memory and Agents with the same section heading and icon alignment
  in the collaboration overview. Place the Open memory button below the
  Memory heading, and indent participating agent rows under Agents.
- Group Agent communication, Memory backup, SSH Remote, WSL communication,
  and Data usage using the native settings headings and separators.
- Verify the existing native memory entry click and settings captures.
