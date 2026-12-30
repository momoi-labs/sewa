---
"sewa": minor
---

Admins can revoke passkeys without losing approval history. Run `sewa-agent pin --from-controller` on each enrolled host to remove revoked keys from its trust list.

The controller reports the signed-in admin and version in `GET /api/instance`. Sync summaries count hosts that failed or need a new plan.

Update Kiso to 1.23.1 (`kiso-react` 0.44.1), add opt-in `SEWA_TRUST_PROXY` support for running behind `tailscale serve`, upgrade CI/dev PostgreSQL to 19, and add GoReleaser packaging with Arch Linux (`.pkg.tar.zst`), `.deb`, `.rpm`, and `systemd` unit files.
