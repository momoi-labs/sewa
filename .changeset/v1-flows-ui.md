---
"sewa": minor
---

The web app has new flows for hosts, roles, syncs and passkeys. `/sync` lists the recent syncs, and `/sync/new` starts one, with the hosts of a role selected when you come from that role.

Before you sign a sync, the page lists the hosts, changes and removals that the signature covers. It holds the signature while a filter hides a change, or when a plan changed since you reviewed it.

Pages with unsaved edits ask before you leave. Disable, Ignore and Revoke ask for confirmation. Unknown paths have their own error page.
