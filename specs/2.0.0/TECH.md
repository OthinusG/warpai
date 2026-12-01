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
