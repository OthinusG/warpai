# Shared agent memory

Participating agents use the same memory across sessions. A project can share
its durable findings with its agents, including agents in registered worktrees.
The owner can publish account-wide entries and entries for an individual
project. Other projects see only entries explicitly published account-wide.

When a client initializes Warpai's MCP connection, the server supplies up to
five owner-selected notes for the bound project and account in its startup
instructions. The combined serialized list is capped at 750 UTF-8 bytes.
Clients that include MCP instructions in their model context receive the brief
without a tool call. The same brief is available in the tool description for
clients that load tools upfront. Clients can explicitly refresh the brief if
they defer both channels or reuse the connection for a new chat.

The built-in Warpai Ember skill is invoked using the same MCP connection. It routes
ordinary saves to the current project, offers scoped recall, and drafts
account-wide entries for owner publication.

Search returns a bounded list of summaries and references. Agents open only
the records they need. Findings from reviewed tasks enter search through the
existing project memory workflow. The owner edits the published library using a
local import command. Repository documents and session transcripts are outside
its input boundary.

Acceptance covers bounded discovery, cross-Agent recall, worktree and project
isolation, review and retirement, account/host isolation, and compatibility
with older brokers.
