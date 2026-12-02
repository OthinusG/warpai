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

The built-in Warpai Ember skill uses the same MCP connection. It routes
ordinary saves to the current project and supports scoped recall, listing,
account-wide publication after user confirmation, and exact deletion.

Search returns a bounded list of summaries and references. Agents open only
the records they need. Findings from reviewed tasks enter search through the
existing project memory workflow. The owner can also replace the published library using a
local import command. Repository documents and session transcripts are outside
its input boundary.

Acceptance covers bounded discovery, cross-Agent recall, worktree and project
isolation, review and retirement, account/host isolation, and compatibility
with older brokers.

## Memory management

The collaboration overview offers **Memory** alongside Tasks and Agents. It
opens a secondary page with its own Back row and side-by-side **Short-term
memory** and **Long-term memory** tabs for local, SSH, and WSL sessions. Short-term memory
shows notes and findings in the selected project. Long-term memory shows
notes shared by projects in the selected
account on the current host. A horizontal rule separates each entry. **Details**
opens the entry in a separate scrollable page. Back returns to the same scope,
page, and scroll position. Users can also page through results, add a note to
the selected scope, and confirm deletion of the selected version.
Show the scope on the form and deletion confirmation. Both scopes persist
until deleted or replaced by an import.

Ember can list, add, open, and delete entries through MCP. It defaults ordinary
saves to Project, asks for an explicit scope before deleting, and obtains
confirmation of the exact entry before a destructive tool call. The existing import command can create fixed startup notes. The native operator
can remove them in the Memory page.

## Memory backup and restore

**Settings → Features → Memory backup** exports all published and manually
added notes for the current desktop host and account to a TOML file. The file
preserves global notes, project identifiers, note bodies, and fixed startup
briefs. Task findings stay with their original task history. The destination
must be a new file.

Import shows the selected filename and asks for confirmation before replacing
the curated library in that profile. Invalid imports leave existing notes
intact. A restored project note remains attached to its original project
identifier. Warpai Ember provides the same backup and restore commands for
the local desktop profile or the current SSH/WSL Companion account.
