# Controller API

The controller listens on one address on the tailnet (`SEWA_LISTEN`). Every
request is identified with Tailscale WhoIs through the local tailscaled
socket. There is no way to turn this check off.

## Configuration

| Variable | Meaning |
| --- | --- |
| `DATABASE_URL` | PostgreSQL connection string. |
| `SEWA_LISTEN` | Address and port to listen on, for example the controller's tailnet IP. |
| `SEWA_PUBLIC_URL` | Base URL that hosts use to reach the controller. It goes into the install command. It is also the passkeys' relying party: its host is the RP id and the URL is the origin, so open the web app at this URL. Browsers allow passkeys only on `https` or `localhost`. |
| `SEWA_ADMINS` | Comma-separated Tailscale login names allowed to call `/api`. |
| `SEWA_AGENT_DIR` | Directory with the agent binaries, as built by `dev/agent-files.sh`. |
| `SEWA_TAILSCALE_SOCKET` | tailscaled socket. Default `/var/run/tailscale/tailscaled.sock`. |
| `SEWA_TRUST_PROXY` | Comma-separated proxy IP addresses or CIDRs (for example `127.0.0.1,::1` behind `tailscale serve`) whose rightmost `X-Forwarded-For` IP is passed to Tailscale WhoIs. Empty (disabled) by default. |

## Errors

Errors from `/api` and `/v1/enroll` are JSON: `{"error": "<code>"}`.

| Status | Code | When |
| --- | --- | --- |
| 400 | `invalid_name` | A host or role name is empty, longer than 63 characters, or has characters other than letters, digits, `-`, `_` and `.`. A passkey name is empty, longer than 64 characters, or has control characters. |
| 400 | `unsupported_algorithm` | The passkey's algorithm is not one the options offer. |
| 400 | `invalid_passkey` | The passkey's key, credential id, authenticator data, or client data does not decode or check. |
| 400 | `unknown_challenge` | The registration challenge is unknown, used, older than five minutes, or of another login. |
| 400 | `wrong_origin` | The client data's origin is not `SEWA_PUBLIC_URL`. |
| 400 | `invalid_assertion` | The assertion fails verification or the credential is not an active passkey of the signed-in user. |
| 400 | `invalid_body` | The body is not the expected JSON. |
| 400 | `invalid_item` | An item name or version is empty, longer than 200 characters, has control characters or outer spaces, a tool is `absent`, or the OS is not `linux` or `macos`. |
| 400 | `duplicate_item` | A role lists the same item twice. |
| 400 | `too_many_items` | A role has more than 500 items. |
| 400 | `invalid_edit` | A host edit has an invalid item. |
| 400 | `too_many_edits` | More than 500 host edits at once. |
| 400 | `unknown_role` | The edit names a role that does not exist, or the built-in role. |
| 400 | `no_hosts` | A sync picks no host. |
| 400 | `unknown_host` | A sync picks a host that does not exist, never enrolled, or is disabled. |
| 401 | `token_invalid` | The install token is unknown, used, or expired. |
| 403 | `not_tailnet` | WhoIs does not know the caller as a tailnet node. |
| 403 | `not_admin` | The caller's login is not in `SEWA_ADMINS`. |
| 404 | `not_found` | The host, role, or sync does not exist, or the path under `/api` is unknown. |
| 404 | `unknown_passkey` | The passkey ID is invalid, unknown, or already revoked. |
| 409 | `already_disabled` | The host is disabled already. |
| 409 | `not_disabled` | Enable calls a host that is not disabled. |
| 409 | `name_taken` | A host or role with this name exists. |
| 409 | `builtin_role` | A save or an adopt writes to the built-in role. sewa manages it, so it is read-only. |
| 409 | `passkey_exists` | The credential ID is already registered, even if the key was revoked. |
| 409 | `no_passkey` | The signed-in user has no active passkey to approve with. |
| 409 | `nothing_to_approve` | No host of the sync has changes to sign, and no picked host is in sync. |
| 409 | `plans_changed` | A plan changed since the browser got the challenge. Get a new one. |
| 503 | `whois_unavailable` | tailscaled did not answer. |
| 500 | `internal` | Anything else. Details go to the controller log. |

## Hosts

Only admins call these.

### `POST /api/hosts`

Creates a host and a single-use install token that expires after one hour.
The controller keeps only the token's hash, so the response is the only
place the token appears.

```json
{ "name": "build-1" }
```

Response `201`:

```json
{
  "host": { "id": "…", "name": "build-1", "os": null, "status": "waiting", "created_at": "…", "disabled_at": null, "enrolled_at": null, "last_seen_at": null, "agent": null },
  "install_command": "curl -fsSL 'https://controller.example/install' | sudo sh -s -- '<token>'",
  "token_expires_at": "…"
}
```

The admin does not pick the OS. A host's `os` is null until its agent
connects. The agent reports its OS in every report: `darwin` sets `os` to
`macos`, and `linux` sets it to `linux`. A report without a description, or
with another OS, leaves `os` as it is. The host's config follows `os`.

### `GET /api/hosts`

Lists hosts by name. Each host also has `roles`, a list of `{ "id", "name" }`
by role name. It leaves out the built-in role, which every host has.
`status` is:

- `disabled`: an admin disabled the host. `disabled_at` says when, and it
  is null for any other status. It wins over the statuses below.
- `waiting`: the host never enrolled, or it was enabled again and its agent
  has not enrolled with the new token.
- `connected`: the agent reported in the last 90 seconds.
- `disconnected`: otherwise.

`agent` is what the agent last described, or `null`:

```json
{ "version": "0.1.0", "hostname": "build-1", "os": "linux", "arch": "amd64", "user": "root" }
```

### `GET /api/hosts/{id}`

Returns one host, in the same shape as an item of `GET /api/hosts`, without
`roles`.

### `POST /api/hosts/{id}/disable`

Stops a host and keeps its history. No body. In one transaction the
controller:

- sets `disabled_at`, so the host's status is `disabled`;
- revokes the host's credentials. The agent's next call to `/v1/opamp`
  gets `401`, so it gets no config and no approval. OpAMP is plain HTTP, so
  there is no connection to drop: the host stops being `connected` at once;
- expires the install tokens that are unused, so `/v1/enroll` refuses them;
- takes the host out of the syncs in progress. A host in step `picked` goes
  to `skipped`. A host in step `waiting` or `applying` (signed, not reported) goes to
  `failed`, with a log that says it was disabled, and its approval is never
  delivered. Finished steps stay;
- records `host.disabled`, with `data.by` and `data.revoked_credentials`.

Returns `200` with the host, in the shape of `GET /api/hosts/{id}`. `404`
`not_found`, or `409` `already_disabled`. A disabled host keeps its events,
inventory, roles, and plans, and `GET` calls on it still work. It cannot
join a new sync (`400` `unknown_host`), and a sync does not sign it.

### `POST /api/hosts/{id}/enable`

Turns a disabled host on again with a new install command. The old
credentials stay revoked: the host is `waiting` until its agent enrolls
with the new token, which is single use and valid for one hour, as in
`POST /api/hosts`. Enrolling resets `enrolled_at`. A sync that ended as
`skipped` or `failed` for the disable does not start again: pick the host
in a new sync.

Returns `200` with the same body as `POST /api/hosts` (`host`,
`install_command`, `token_expires_at`). `404` `not_found`, or `409`
`not_disabled`. Records `host.enabled`, with `data.by`.

### `DELETE /api/hosts/{id}`

Deletes a host, enabled or disabled: it needs no disable first. It removes
what belongs only to the host: its events, install tokens, credentials
(revoked ones too), roles, adjustments, plans, and its step in each sync.
A sync that has no other host goes with its approvals and its events. A
sync that covers other hosts stays, and so do its approvals: an approval
is a signature over a list of hosts, which the controller does not edit.
The host's id stays in that list.

Returns `204`. `404` `not_found`. Nothing records the delete, because the
host's events go with it. The controller logs it. This is the only delete
of events: `events` still refuses any other `UPDATE` or `DELETE`. See
`docs/adr/0004-disable-and-delete-hosts.md`.

### `GET /api/hosts/{id}/events`

Returns the host's events, newest first by `at`, at most 100:

```json
[{ "id": 3, "kind": "host.connected", "at": "…", "data": {} }]
```

`at` is when the event happened. For a report the agent kept while it was
offline, that is the agent's time, and `data.received_at` says when the
controller got it.

### `GET /api/hosts/{id}/state`

Returns the host's desired state and what its agent last found:

```json
{
  "roles": [{ "id": "…", "name": "base" }],
  "adjustments": [{ "kind": "package", "name": "sl", "action": "remove" }],
  "items": [{ "kind": "package", "name": "jq", "version": "latest", "os": null }],
  "config": "# Rendered by the sewa controller. Do not edit.\n…",
  "health": "drift",
  "drift": { "status": "drift", "config_hash": "…", "plan_hash": "…", "exit_code": 2,
             "plan": {}, "error": null, "reported_at": "…", "received_at": null,
             "stale": false, "ignored": false },
  "undeclared": { "manager": "pacman", "packages": ["htop"], "ignored_count": 0,
                  "explicit_count": 120, "reported_at": "…" }
}
```

- `roles` are the roles an admin gave the host. Every host also has the
  built-in role, which is not in the list.
- `items` are the host's merged items, and `config` is what the host gets
  for them.
- `drift` is the last plan of `current`. Its `status` is `in_sync` (exit
  code 0), `drift` (2), or `error` (1). `stale` is true when the plan is
  of an older config. `ignored` is true when Ignore hid this drift plan.
  `reported_at` is when the agent planned, by its clock. `received_at` is
  when the controller got the plan if it came more than 90 seconds late,
  from the agent's outbox; otherwise null.
- `undeclared` lists the packages the package manager says were installed
  explicitly that no item of the host declares, without the ones Ignore
  hid (`ignored_count`). It is null until the agent reports them.

### `POST /api/hosts/{id}/edits`

Changes the host's roles and adjustments in one transaction:

```json
{ "edits": [
  { "op": "host_role_add", "role": "…" },
  { "op": "host_role_remove", "role": "…" },
  { "op": "host_item_set", "kind": "tool", "name": "node", "version": "22" },
  { "op": "host_item_remove", "kind": "package", "name": "jq" },
  { "op": "host_item_reset", "kind": "package", "name": "jq" }
] }
```

`host_item_reset` drops the host's adjustment, so its roles decide again.
Returns the host's state. `400` `invalid_edit`, `too_many_edits` (more
than 500), or `unknown_role`; the built-in role counts as unknown, since
every host has it. Records `host.roles_set` with the role names added and
removed, and `host.items_set` with the item edits. The host gets the
change at its next [sync](#syncs).

### `POST /api/hosts/{id}/drift/adopt`

Takes `{"package": "htop", "role": "<role id>"}`, or `"role": null` for
the host's own adjustments. Adds the package at version `latest`. A role
that has the package keeps its version. Returns `204`. Records
`drift.adopted`. `409` `builtin_role` for the built-in role. To revert a drift, sync the host.

### `POST /api/hosts/{id}/drift/ignore`

Hides the host's drift plan and its undeclared packages as they are now.
The drift shows again when its plan hash changes, and a package shows
again when it is not in the hidden list. Returns `204`. Records
`drift.ignored`.

## Desired state

A host's desired state is the items of the built-in role, then of its
roles, then its own adjustments. An item is a `package` (a mise bootstrap
package key, such as `jq` or `pacman:jq`) or a `tool` (a mise tool). Its
version is `latest`, a version, or, for a package, `absent`. An item can
name an `os`, `linux` or `macos`: only hosts of that OS get it, and null
means every OS. When two roles of a host declare the same item, the role
whose name sorts last wins. An adjustment `set`s an item's version on one
host, or `remove`s an item its roles declare.

Edits change the desired state at once. No host changes until an admin
syncs it: see [syncs](#syncs).

### The built-in role

The role named `bootstrap` holds what sewa needs on a host. It starts
with one item, the package `mise`. Every host has it. sewa manages it, so
it is read-only: a save or an adopt into it returns `409` `builtin_role`,
and it cannot be deleted. An unprefixed package of the built-in role goes to the host's package
manager: `pacman:` on Linux, `brew:` on macOS. So a fresh Mac gets
`brew:mise`, which the agent installs before any mise item (see
[native packages](#native-packages)). The controller creates the role
when it migrates, and renames it back if its name changed.

### `GET /api/roles`

Returns every role, the built-in role first, then by name:

```json
[{ "id": "…", "name": "base", "builtin": false, "created_at": "…",
   "items": [{ "kind": "package", "name": "jq", "version": "latest", "os": null }],
   "hosts": [{ "id": "…", "name": "build-1" }] }]
```

`hosts` lists the hosts that have the role. The built-in role lists every
host.

### `GET /api/roles/{id}`

Returns one role in the same shape.

### `POST /api/roles`

Takes `{"name": "base"}` and creates an empty role, or
`{"name": "base", "items": [...]}` with items as in the `PUT` below.
Returns `201` with the role. `400` `invalid_name`, `invalid_item`,
`duplicate_item`, or `too_many_items`; `409` `name_taken`. Records
`role.created` with the name and the items. Roles cannot be deleted.

### `PUT /api/roles/{id}`

Replaces the role's name and items:

```json
{ "name": "base", "items": [
  { "kind": "package", "name": "jq", "version": "latest" },
  { "kind": "tool", "name": "node", "version": "24", "os": "macos" }
] }
```

Returns the role. `400` `invalid_name`, `invalid_item`, `duplicate_item`,
or `too_many_items` (more than 500); `409` `name_taken`, or `builtin_role`
for any save of the built-in role.
Records `role.saved` with the name and the items `added`, `removed`, and
`changed` (a new version or OS), and `renamed_from` after a rename.

## Syncs

A sync brings the hosts an admin picks to their desired state. Each
agent plans its `current` config whenever it changes, so a sync reads the
plans the agents already sent. The admin signs the plans with a passkey,
and each agent checks the signature and applies its own plan.

A host's `step` in a sync is:

- `picked`: not signed yet. Its `plan` is the agent's last plan of
  `current`.
- `in_sync`: at the signature, its plan had nothing to do.
- `skipped`: at the signature, it had no plan to sign: it was offline,
  had not planned its config yet, or its plan failed.
- `waiting`: signed. Its agent has not reported yet.
- `applying`: its agent checked the approval and runs the apply. It
  reports its progress until it reports the result.
- `applied`, `failed`, or `replan` (the plan changed before the agent
  applied it, so nothing ran): what the agent reported. A `failed` or
  `replan` host can be signed again.

The sync's `status` is `applying` while a host is `waiting` or `applying`, `planning` while a
picked, connected host has no plan of its config, `ready` while a picked
host has changes to sign, and `done` otherwise.

### `POST /api/syncs`

Takes `{"hosts": ["<host id>", …]}` and starts a sync. Every host must be
enrolled and not disabled. Returns `201` with the sync. `400` `no_hosts` or
`unknown_host`. Records `sync.created` per host.

### `GET /api/syncs`

Returns the 20 newest syncs:

```json
[{ "id": "…", "created_at": "…", "created_by": "…", "status": "done", "host_count": 3, "failed_count": 1 }]
```

`failed_count` counts hosts currently in step `failed` or `replan`. A sync
can be `done` with failures. Retrying a host removes it from the count
as soon as its step changes to `waiting`.

### `GET /api/syncs/edits`

Returns the edits since the last sync started, oldest first, at most 200:

```json
{ "since": "…",
  "edits": [{ "id": 12, "at": "…", "kind": "role.saved",
              "role": { "id": "…", "name": "base" }, "host": null, "data": {} }] }
```

`since` is null before the first sync. The edits are the `role.saved`,
`host.roles_set`, `host.items_set`, and `drift.adopted` events.

### `GET /api/syncs/{id}`

```json
{ "id": "…", "created_at": "…", "created_by": "…", "status": "applying",
  "hosts": [{ "id": "…", "name": "build-1", "os": "linux", "status": "connected",
              "last_seen_at": "…", "roles": [{ "id": "…", "name": "base" }],
              "step": "failed",
              "plan": { "config_hash": "…", "plan_hash": "…", "exit_code": 2,
                        "plan": {}, "error": null, "reported_at": "…", "received_at": null,
                        "stale": false },
              "result": { "plan_hash": "…", "log": "…", "reported_at": "…",
                          "received_at": null },
              "progress": { "step": "mise", "started_at": "…", "updated_at": "…",
                            "steps": [{ "step": "native", "at": "…" },
                                      { "step": "mise", "at": "…" }] } }],
  "approvals": [{ "id": "…", "by": "…", "passkey": "Laptop", "created_at": "…", "host_count": 2 }] }
```

`plan` is null until the agent plans. `stale` is true when the plan is of
an older config, so a new plan is on its way. `result` is null until the
host is signed. `log` is the tail of the apply, at most 64 KiB.
`reported_at` and `received_at` work as in a plan. While the host is
`applying`, `log` is the output so far and `reported_at` is null.

`progress` is null until the agent reports its first progress, and stays
after the result. `step` is `native` or `mise`, `started_at` is when the
apply started, `updated_at` is the time of the last progress, and `steps`
lists each step once, in order, with when it started. A retry clears it.
An agent that sends no progress goes from `waiting` to its result.

### `POST /api/syncs/{id}/approval`

Returns what a signature signs now. The optional body
`{"hosts": ["<host id>"]}` limits it to those hosts, for example to retry
one failed host.

```json
{ "challenge": "<base64url>", "rp_id": "sewa.example.com",
  "allow_credentials": ["<base64url>"], "signed_text": "sewa approval v1\n…",
  "approval_id": "…", "change_id": "<sync id>",
  "hosts": [{ "host_id": "…", "instance_uid": "…", "config_hash": "…", "plan_hash": "…" }] }
```

The hosts are those in step `picked`, `failed`, or `replan` with an agent
and a plan of their current config that has changes (exit code 2).
`approval_id` is new on each call. `change_id` holds the sync id: agents
read this field. `signed_text` is:

```text
sewa approval v1
approval <approval id>
change <sync id>
host <host id> instance <agent instance uid> config <config hash> plan <plan hash>
```

with one `host` line per host, sorted by host id, each ending in a
newline. `challenge` is its SHA-256. `allow_credentials` lists the
signed-in user's active passkeys. `409` `no_passkey`, or `nothing_to_approve`
when no host has changes to sign and no picked host is in sync. With
only hosts in sync, `hosts` is empty and the signature marks them.

### `POST /api/syncs/{id}/approve`

Takes the WebAuthn assertion of the challenge, as unpadded base64url, and
the `approval_id` and `hosts` of the approval call:

```json
{ "credential_id": "…", "authenticator_data": "…", "client_data_json": "…", "signature": "…",
  "approval_id": "…", "hosts": null }
```

The controller checks it as an agent does, against the signed-in user's
active passkeys, and checks that the plans did not change. An approval id signs
once: a second approve with it gets `409` `plans_changed`. It stores the
approval and the assertion, and sets each signed host to `waiting`.
Picked hosts in sync go to `in_sync`, and the other picked hosts to
`skipped`. Returns the sync. Records `sync.approved` per signed host.

## Instance

### `GET /api/instance`

Returns the controller's public address (`SEWA_PUBLIC_URL`), the signed-in
admin's Tailscale login, and the controller's package version.

```json
{ "address": "https://controller.example", "login": "admin@example.com", "version": "0.1.0" }
```

## Passkeys

A passkey signs approvals. Every admin's active passkeys are approver keys.

### `GET /api/passkeys`

Returns every active passkey, oldest first.

```json
[{ "id": "…", "login": "…", "name": "Laptop", "credential_id": "<base64url>", "created_at": "…" }]
```

### `POST /api/passkeys/options`

Returns a registration challenge, valid once for five minutes:

```json
{ "challenge": "<base64url>", "rp": { "id": "sewa.example.com", "name": "sewa" },
  "user": { "id": "<base64url>", "name": "<login>" },
  "algorithms": [-49, -50, -48, -35, -257],
  "exclude_credentials": ["<base64url>"] }
```

`algorithms` lists the COSE algorithms a new passkey may use, in order of
preference: ML-DSA-65, ML-DSA-87, ML-DSA-44, ES384, and RS256. ES256 is
not offered. Passkeys registered as ES256 before keep working.

`exclude_credentials` includes all credential IDs the signed-in admin has
registered, including revoked ones.

### `POST /api/passkeys`

Takes the new credential, as the browser's `getPublicKeyAlgorithm()` and
`getAuthenticatorData()` return it, with bytes as unpadded base64url:

```json
{ "name": "Laptop", "credential_id": "…", "algorithm": -49,
  "authenticator_data": "…", "client_data_json": "…" }
```

The client data must be `webauthn.create` with a challenge from `options`
and the origin. The controller reads the public key from the authenticator
data, not from the browser:

- the RP id hash matches, and the user present, user verified, and
  attested credential data flags are set;
- the attested credential ID is `credential_id`;
- the COSE key has no repeated label and no label beyond its key type's
  (an ML-DSA key has `kty` 7 and `pub`; an ES384 key is EC2 on P-384; an
  RS256 key has a modulus of 2048 to 8192 bits and an odd exponent from
  65537 up to 33 bits);
- its `alg` is offered, and equals `algorithm` unless `algorithm` is 0 or
  missing;
- after the key, only the extensions map follows, and only when its flag
  is set.

The controller stores the algorithm with the key: the raw ML-DSA public
key, or the SPKI DER of an ES384 or RS256 key. Returns `201` with the
passkey. Records `passkey.registered`. A new passkey reaches an agent
only when the agent pins it again, see
[Refresh the pinned keys](#refresh-the-pinned-keys).

### `DELETE /api/passkeys/{id}`

Any admin can revoke any active passkey by its `id`, including the last
one. Returns `204` with no body. An invalid, unknown, or already revoked
ID returns `404` `unknown_passkey`.

The controller sets `revoked_at` and records `passkey.revoked` with the
acting admin's login in `data.by`, the key's `data.passkey_id`, and its
`data.name`. The key disappears from `GET /api/passkeys` and `GET /approvers`.
The controller rejects new approvals with that key, even for challenges
issued before revocation. Earlier approvals remain visible in sync history.
The `credential_id` stays permanently reserved. Registering it again
returns `409` `passkey_exists` for any login.

Enrolled hosts still trust the key until you
[refresh the pinned keys](#refresh-the-pinned-keys) on each host.

## Web app

The controller serves the web app at `/`. The app files hold no data, so
they are served like `/install`. The app reads everything from `/api`, which
checks WhoIs and `SEWA_ADMINS`. Paths that are not files return the app, so
its routes work on reload. Build the
app before you build the controller, because the controller embeds
`web/dist`:

```sh
cd web && npm ci && npm run build
```

Without a build, `/` says that the app is not built. To work on the app,
run `npm run dev` in `web/`. It proxies `/api` to `SEWA_CONTROLLER_URL`,
default `http://127.0.0.1:8080`.

## Install

### `GET /install`

Returns the install script. Run it as root with the token as its argument.
It downloads the agent for the machine's OS and architecture from
`/files/sewa-agent-<target>`, checks its SHA-256, installs it in
`/usr/local/bin`, enrolls, and starts the service:

- Linux: the systemd unit `sewa-agent.service`, as root.
- macOS: the launchd daemon `sewa.agent`, as a user the script asks for.
  The default is the user who ran `sudo`.

On macOS, when Homebrew is missing, the script installs it for that user
before it enrolls, with Homebrew's own non-interactive installer. The
agent needs brew for the [native packages](#native-packages), and never
installs Homebrew itself. The script prints each step, and stops with what
to do when a requirement is missing:

- the Mac must be Apple Silicon;
- the user must be an admin;
- the Xcode command line tools must be installed (`xcode-select
  --install`).

The installer refuses root and asks for sudo itself, so the script lets
the user run sudo without a password in `/etc/sudoers.d/sewa-homebrew`
while it runs, and removes that file afterwards, also when it fails.

The script holds every active passkey, with its algorithm, the RP
id, and the origin, and pipes them into `sewa-agent pin`, which stores
them in `<state dir>/approvers.json` with mode 0600. The install token
works once, so running the script again on an enrolled host fails before
it pins anything. The controller cannot send keys over OpAMP. An agent
with no pinned key applies nothing.

### `GET /approvers`

Returns the keys the install script pins, as JSON. Like `/install`, it
needs no admin login:

```json
{ "rp_id": "sewa.example.com", "origin": "https://sewa.example.com",
  "keys": [{ "id": "<base64url>", "public_key": "<base64url>", "login": "…",
             "algorithm": -49 }] }
```

### Refresh the pinned keys

To pin the keys of now on an enrolled host, keep its enrollment and run:

- Linux: `sudo sewa-agent pin --from-controller`
- macOS: `sudo -H -u <agent user> sewa-agent pin --from-controller`

The agent reads the controller's address from its state directory, gets
`/approvers` from it, checks every key, and replaces `approvers.json`.
It pins every active key, including older ES256 keys.
A key that does not load fails the command and keeps the old file. The
running service reads the new file at its next approval, so it needs no
restart. Without `--from-controller`, `pin` reads the same JSON from
stdin.

`--from-controller` refuses a controller address that is not https,
unless its host is a loopback address (`127.0.0.0/8`, `::1`,
`localhost`). It refuses before any request, and it leaves the
enrollment and `approvers.json` unchanged. Over plain http, anyone on
the path could swap the keys. In that case, pin from stdin with keys
you got through a separately authenticated channel.

### `GET /files/<name>`

Returns an agent binary.

## Agents

### `POST /v1/enroll`

Called from a tailnet node with `{"token": "<install token>"}`. Spends the
token, revokes the host's earlier credentials, and returns a new agent
credential as `text/plain`. `sewa-agent enroll` stores it with mode 0600.

### `POST /v1/opamp`

OpAMP over HTTP. The body is a protobuf `AgentToServer`, sent with
`Authorization: Bearer <credential>`. The reply is a protobuf
`ServerToAgent`. A missing, unknown, or revoked credential gets `401` with an
empty body. Each message records when the host was last seen, and
`health.status` when the agent sends it.

#### Remote config

The controller sends each host its desired state as `remote_config`: one
file of the config map, `current`, with content type `application/toml`.
It changes as soon as an admin edits a role or the host, and the agent
plans it, but applies it only with a signed sync.

`config_hash` is the SHA-256 of the name and the hex SHA-256 of the body.
The controller sends `remote_config` only when the hash differs from the
agent's `remote_config_status.last_remote_config_hash`, so an agent that
was offline gets the config on its next message.

The agent writes the config to `<state dir>/configs/current/mise.toml`,
without its [native packages](#native-packages), and runs
`mise -C <dir> bootstrap plan --json --detailed-exitcode`. It applies only
an approval (see below). mise reads that one file and nothing else:

| Variable | Value | Keeps out |
| --- | --- | --- |
| every inherited `MISE_*` | dropped | `MISE_ENV`, other config paths |
| `MISE_SYSTEM_CONFIG_DIR` | an empty agent dir | `/etc/mise/config.toml`, `/etc/mise/conf.d/*` |
| `MISE_CONFIG_DIR`, `MISE_GLOBAL_CONFIG_FILE` | the empty agent dir | `~/.config/mise/config.toml` |
| `MISE_CEILING_PATHS` | `<state dir>/configs` | any `mise.toml` above the config |
| `MISE_TRUSTED_CONFIG_PATHS` | `<state dir>/configs` | the trust prompt |

`--mise` or `SEWA_MISE` names the mise binary. When it is a bare name
that is not in `PATH`, the agent also looks in `/opt/homebrew/bin` and
`/usr/local/bin`, where Homebrew puts it and launchd's `PATH` does not
reach. The agent plans a config
when it is new or its body changed, and plans `current` again every 24
hours. It reports health with `status` `in_sync` (exit code 0), `drift`
(2), or `error` (1).

#### Native packages

The agent installs some packages with the OS package manager itself,
without mise, so a host without mise still gets them:

| OS | Keys | Plan | Apply |
| --- | --- | --- | --- |
| macOS | `brew:<name>`, `brew-cask:<name>` | `brew list --formula -1`, `brew list --cask -1` | `brew install [--cask]`, `brew uninstall [--cask]` |
| Linux | `pacman:<name>` | `pacman -Qq` | `pacman -S --noconfirm --needed`, `pacman -Rns --noconfirm` |

Only keys at `latest` or with `state = "absent"` are native. A pinned
version, and `aur:` packages, stay with mise. A native item is `create`
when it is missing, `remove` when it is installed and should be absent,
and `noop` otherwise. Its resources come first in the plan's `resources`,
in mise's format, and `plan_hash` covers the whole plan. The agent applies
them before it runs mise, so the [built-in role](#the-built-in-role) gets
mise onto a fresh Mac in the same sync that applies the mise items.

When mise is missing:

- if a native item installs `mise`, the mise items are planned as
  `create`, and mise applies them right after the native step;
- otherwise the mise items are `unknown`, the plan carries the error
  `mise is missing; its items cannot be planned`, and they fail alone.
  When the native items have changes, the plan still exits 2, so they can
  be synced and applied; the result is `failed` with
  `mise is missing; its items were not applied` in its log.

When brew is missing on macOS, the native items are `unknown`, the plan
exits 1 with the error `Homebrew is missing; rerun the install script`,
and nothing else is planned on top of them.

#### Custom message `io.sewa.plan`

Both sides list `io.sewa.plan` in `custom_capabilities`. The agent sends
each plan as a custom message with capability `io.sewa.plan`, type `plan`,
and this JSON as `data`:

```json
{
  "config": "current",
  "config_hash": "<hex SHA-256 of the config body>",
  "plan_hash": "<hex SHA-256 of the plan>",
  "exit_code": 2,
  "plan": { "resources": [], "summary": {} },
  "error": null,
  "explicit": { "manager": "pacman", "packages": ["git", "jq"] },
  "at": 1767261600000
}
```

- `plan` is mise's JSON output, or null when mise printed none. With
  native packages it is the combined plan, and `plan_hash` is the SHA-256
  of its compact JSON. Without them, `plan_hash` is the SHA-256 of mise's
  output as printed.
- `explicit` comes only with `current`. It lists `pacman -Qqe` on Arch
  Linux, `apt-mark showmanual` on Debian and Ubuntu, or `brew leaves` on
  macOS.
- `at` is when the agent planned, in Unix milliseconds by its clock. The
  controller dates the plan with it, but never later than when it got it.
- The controller keeps the last plan of `current`. It drops plans of other
  configs, which agents from before syncs may send, and plans older than
  the one it keeps.

#### Custom message `io.sewa.approval`

Both sides list `io.sewa.approval` in `custom_capabilities`. On each reply
the controller sends the host's oldest approval it has not reported on, as
type `approval` with the approval as JSON `data`:

```json
{ "approval_id": "…", "change_id": "<sync id>",
  "hosts": [{ "host_id": "…", "instance_uid": "…", "config_hash": "…", "plan_hash": "…" }],
  "assertion": { "credential_id": "…", "authenticator_data": "…",
                 "client_data_json": "…", "signature": "…" } }
```

The reply carries any new `remote_config` too, and the agent stores the
config first. Then the agent:

1. verifies the assertion against its pinned keys: the credential is
   pinned, the client data is `webauthn.get` with the pinned origin and
   the SHA-256 of the approval's `signed_text` as challenge, the
   authenticator data has the RP id hash and the user present and user
   verified flags, and the signature verifies with the pinned key's
   algorithm: ML-DSA (pure, empty context) over the authenticator data
   and the SHA-256 of the client data, or ES384, RS256, or ES256;
2. finds its own line by its instance UID;
3. checks that its `current` config has the signed config hash;
4. plans `current` again and checks that the plan hash is the signed one.

It applies only when every check passes, with
`mise -C <dir> bootstrap --yes --only packages,tools` and the same
isolation as the plan, then plans `current` again. It answers once per
approval id, which the signature covers, so a replayed signature applies
nothing. It answers with type `result`:

```json
{ "approval_id": "…", "change_id": "…", "status": "applied", "plan_hash": "…", "log": "…",
  "at": 1767261600000 }
```

`status` is `applied`, `failed` (a refused approval, or mise failed;
`log` says why), or `replan` (the config or the plan changed; nothing ran).
There is no rollback. One host failing does not stop the others. `at` is
when the agent finished, as in a plan.

While it applies, the agent sends type `progress` at each step, then at
most every 5 seconds while the output grows, and at least every 20
seconds, so the host stays `connected`:

```json
{ "approval_id": "…", "change_id": "…", "step": "mise", "started_at": 1767261600000,
  "at": 1767261630000, "log": "…" }
```

`step` is `native` or `mise`. `log` is the output so far, at most 32 KiB.
Progress is sent once and never queued: a lost one is replaced by the next.
The controller keeps a progress only while the host is `waiting` or
`applying` and only if it is not older than the last one it kept, so a
progress after the result changes nothing. A controller that does not know
the type ignores it.

#### Offline

The agent keeps its last configs, the approvals it answered, and its
reports in its state dir, so it works on while the controller is out of
reach. It plans `current` when it starts and every 24 hours, and applies
only an approval it holds and verifies.

Each plan and result goes into `<state dir>/outbox` before the agent
sends it, one file per message. The agent sends the oldest one with each
message and drops it once the controller answers, so they arrive in order,
after a restart too. Past 8 MiB the outbox drops its oldest plans first;
results go only when nothing else is left.

The agent writes `applying.json` before it runs `mise bootstrap` and
removes it once the result is in the outbox. If it finds the file when it
starts, mise stopped mid-apply, and it reports `failed` for that approval
instead of applying it again.

## Events

The controller appends an event when a host is created, enrolls, connects,
and disconnects (`host.created`, `host.enrolled`, `host.connected`,
`host.disconnected`). When a host speaks after more than 90 seconds of
silence, it appends `host.offline` dated from the start of the silence,
with `data.from` and `data.until`. It also appends `role.created` and `role.saved`, which name the
role, and `host.roles_set` and `host.items_set` for host edits. `drift.detected` is appended once
per new drift: when a plan of `current` exits 2 with a plan hash other than
the last drift's. A plan that exits 0 ends the drift. Syncs add
`sync.created` and `sync.approved` (per host), and the agents' `plan.applied`,
`apply.failed`, and `apply.replan`, which name the sync. Passkeys add
`passkey.registered` and `passkey.revoked`, and drift actions `drift.adopted` and
`drift.ignored`. Events from before syncs keep their old kinds, such as
`change.approved`. An admin's disable and enable add `host.disabled` and `host.enabled`.
The `events` table refuses updates, and refuses deletes except the one of
`DELETE /api/hosts/{id}`.
