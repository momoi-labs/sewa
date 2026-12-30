# sewa

## 0.2.0

### Minor Changes

- ae03ae7: Admins can revoke passkeys without losing approval history. Run `sewa-agent pin --from-controller` on each enrolled host to remove revoked keys from its trust list.
  
  The controller reports the signed-in admin and version in `GET /api/instance`. Sync summaries count hosts that failed or need a new plan.
  
  Update Kiso to 1.23.1 (`kiso-react` 0.44.1), add opt-in `SEWA_TRUST_PROXY` support for running behind `tailscale serve`, upgrade CI/dev PostgreSQL to 19, and add GoReleaser packaging with Arch Linux (`.pkg.tar.zst`), `.deb`, `.rpm`, and `systemd` unit files.
- 27d5d4c: The web app has new flows for hosts, roles, syncs and passkeys. `/sync` lists the recent syncs, and `/sync/new` starts one, with the hosts of a role selected when you come from that role.
  
  Before you sign a sync, the page lists the hosts, changes and removals that the signature covers. It holds the signature while a filter hides a change, or when a plan changed since you reviewed it.
  
  Pages with unsaved edits ask before you leave. Disable, Ignore and Revoke ask for confirmation. Unknown paths have their own error page.
