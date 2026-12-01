# Shared agent memory

Participating agents use the same memory across sessions. A project can share
its durable findings with its agents, including agents in registered worktrees.
The owner can publish account-wide entries and entries for an individual
project. Other projects see only entries explicitly published account-wide.

At tool discovery, agents receive up to five owner-selected notes for their
current project and account. The combined serialized list is capped at 750
UTF-8 bytes, including JSON punctuation and escaping. Clients can explicitly
request the current brief. CLI discovery timing and prompt consumption depend
on the client.

Search returns a bounded list of summaries and references. Agents open only
the records they need. Findings from reviewed tasks enter search through the
existing project memory workflow. The owner edits the published library using a
local import command. Repository documents and session transcripts are outside
its input boundary.

Acceptance covers bounded discovery, cross-Agent recall, worktree and project
isolation, review and retirement, account/host isolation, and compatibility
with older brokers.
