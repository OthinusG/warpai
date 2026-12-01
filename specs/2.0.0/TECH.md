# Shared agent memory contract

- Keep project findings and immutable context revisions in the Agent Bus Store.
  Search only current slots and check context visibility before exposing hits.
- Store the curated library beside the desktop Agent Bus database, or in the
  SSH/WSL Companion account data directory shared by its project brokers.
  Each account and host imports its own library. The owner imports a complete
  TOML snapshot using the installed binary on that account. Validate the full
  snapshot before atomically replacing its previous contents.
- `warp_memory_brief` reads only pinned notes and returns the native project
  identity for owner configuration. Tool discovery includes just the serialized
  note list, and retains a usable tool list if the library read fails.
- `warp_memory_search(query)` searches the effective project and the current
  account's curated library. Results include at most eight hits per source,
  with bounded previews. Omit the query to browse current entries.
  Project results include exact references for `warp_context_get`.
  Curated results include a scope and key for `warp_memory_get`, plus a content
  digest so reads can detect edits between search and open.
- Derive scope from the authenticated broker caller. A shared note is content,
  and does not provide task, file, or execution authority. Publish only content
  suitable for the participating Agent's configured model provider.
- Keep explicit `warp_project_bootstrap` intact for supervision and existing
  callers. Gate new discovery on the additive `shared_memory_v1` capability.
- Verify the byte budget, failed import rollback, shared and scoped retrieval,
  stale references, review promotion and retirement, and MCP discovery.
