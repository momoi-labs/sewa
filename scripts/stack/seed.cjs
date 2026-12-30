const { createHash, randomUUID } = require('node:crypto')
const { execFileSync } = require('node:child_process')

function sha256(text) {
  return createHash('sha256').update(text).digest('hex')
}

function sqlLiteral(value) {
  if (value === null || value === undefined) return 'NULL'
  return "'" + String(value).replace(/'/g, "''") + "'"
}

function sqlJson(value) {
  return sqlLiteral(JSON.stringify(value)) + '::jsonb'
}

function sqlTextArray(values) {
  return 'ARRAY[' + values.map(sqlLiteral).join(', ') + ']::text[]'
}

function execSql(dbContainer, dbPort, sql) {
  execFileSync('docker', ['exec', '-i', dbContainer, 'psql', '-p', String(dbPort), '-U', 'postgres', '-d', 'postgres', '-v', 'ON_ERROR_STOP=1', '-q'], {
    input: sql,
    stdio: ['pipe', 'pipe', 'inherit'],
  })
}

async function api(origin, method, path, body) {
  const response = await fetch(origin + path, {
    method,
    headers: body === undefined ? undefined : { 'Content-Type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
  })
  if (!response.ok) {
    const text = await response.text()
    throw new Error(`Seed ${method} ${path} failed (${response.status}): ${text}`)
  }
  return response.status === 204 ? null : response.json()
}

async function seed({ origin, dbContainer, dbPort, login }) {
  const existing = await api(origin, 'GET', '/api/hosts')
  if (existing.length > 0) return

  const baseRole = await api(origin, 'POST', '/api/roles', {
    name: 'base',
    items: [
      { kind: 'package', name: 'jq', version: 'latest', os: null },
      { kind: 'package', name: 'ripgrep', version: 'latest', os: null },
      { kind: 'package', name: 'fd', version: 'latest', os: null },
      { kind: 'package', name: 'pacman:btop', version: 'latest', os: 'linux' },
      { kind: 'package', name: 'brew:btop', version: 'latest', os: 'macos' },
      { kind: 'tool', name: 'node', version: '24', os: null },
      { kind: 'tool', name: 'rust', version: '1.98', os: null },
    ],
  })

  const serverRole = await api(origin, 'POST', '/api/roles', {
    name: 'server',
    items: [
      { kind: 'package', name: 'pacman:tailscale', version: 'latest', os: 'linux' },
      { kind: 'package', name: 'pacman:docker', version: 'latest', os: 'linux' },
      { kind: 'package', name: 'pacman:docker-compose', version: 'latest', os: 'linux' },
      { kind: 'tool', name: 'just', version: 'latest', os: null },
    ],
  })

  const workstationRole = await api(origin, 'POST', '/api/roles', {
    name: 'workstation',
    items: [
      { kind: 'package', name: 'pacman:ghostty', version: 'latest', os: 'linux' },
      { kind: 'package', name: 'brew-cask:ghostty', version: 'latest', os: 'macos' },
      { kind: 'package', name: 'pacman:neovim', version: 'latest', os: 'linux' },
      { kind: 'tool', name: 'gh', version: 'latest', os: null },
      { kind: 'tool', name: 'zig', version: '0.17.1', os: null },
    ],
  })

  const umbreon = (await api(origin, 'POST', '/api/hosts', { name: 'umbreon' })).host
  const venusaur = (await api(origin, 'POST', '/api/hosts', { name: 'venusaur' })).host
  const gastly = (await api(origin, 'POST', '/api/hosts', { name: 'gastly' })).host
  const cloudServer = (await api(origin, 'POST', '/api/hosts', { name: 'cloud-server' })).host
  const macMini = (await api(origin, 'POST', '/api/hosts', { name: 'mac-mini' })).host
  const oldNas = (await api(origin, 'POST', '/api/hosts', { name: 'old-nas' })).host

  await api(origin, 'POST', `/api/hosts/${umbreon.id}/edits`, {
    edits: [
      { op: 'host_role_add', role: baseRole.id },
      { op: 'host_role_add', role: serverRole.id },
      { op: 'host_item_set', kind: 'package', name: 'pacman:sl', version: 'absent' },
      { op: 'host_item_set', kind: 'tool', name: 'postgres', version: '19' },
    ],
  })
  await api(origin, 'POST', `/api/hosts/${venusaur.id}/edits`, {
    edits: [
      { op: 'host_role_add', role: baseRole.id },
      { op: 'host_role_add', role: workstationRole.id },
    ],
  })
  await api(origin, 'POST', `/api/hosts/${gastly.id}/edits`, {
    edits: [
      { op: 'host_role_add', role: baseRole.id },
      { op: 'host_role_add', role: workstationRole.id },
    ],
  })
  await api(origin, 'POST', `/api/hosts/${cloudServer.id}/edits`, {
    edits: [
      { op: 'host_role_add', role: baseRole.id },
      { op: 'host_role_add', role: serverRole.id },
    ],
  })
  await api(origin, 'POST', `/api/hosts/${macMini.id}/edits`, {
    edits: [{ op: 'host_role_add', role: baseRole.id }],
  })
  await api(origin, 'POST', `/api/hosts/${oldNas.id}/edits`, {
    edits: [{ op: 'host_role_add', role: baseRole.id }],
  })

  const uidUmbreon = randomUUID()
  const uidVenusaur = randomUUID()
  const uidGastly = randomUUID()
  const uidCloud = randomUUID()
  const uidOldNas = randomUUID()

  execSql(dbContainer, dbPort, `
    UPDATE hosts SET
      os = 'linux', enrolled_at = now() - interval '6 days', last_seen_at = now() - interval '12 seconds',
      connected = true, agent_instance_uid = '${uidUmbreon}', agent_version = '0.1.0',
      agent_hostname = 'umbreon', agent_os = 'linux', agent_arch = 'amd64', agent_user = 'root',
      explicit_manager = 'pacman', explicit_packages = ${sqlTextArray(['jq', 'ripgrep', 'fd', 'btop', 'tailscale', 'docker', 'htop', 'ncdu'])},
      explicit_reported_at = now() - interval '2 minutes', health = 'drift'
    WHERE id = '${umbreon.id}';

    UPDATE hosts SET
      os = 'linux', enrolled_at = now() - interval '14 days', last_seen_at = now() - interval '8 seconds',
      connected = true, agent_instance_uid = '${uidVenusaur}', agent_version = '0.1.0',
      agent_hostname = 'venusaur', agent_os = 'linux', agent_arch = 'amd64', agent_user = 'root',
      explicit_manager = 'pacman', explicit_packages = ${sqlTextArray(['jq', 'ripgrep', 'fd', 'btop', 'ghostty', 'neovim', 'fastfetch'])},
      explicit_reported_at = now() - interval '4 minutes', health = 'in_sync'
    WHERE id = '${venusaur.id}';

    UPDATE hosts SET
      os = 'macos', enrolled_at = now() - interval '10 days', last_seen_at = now() - interval '19 seconds',
      connected = true, agent_instance_uid = '${uidGastly}', agent_version = '0.1.0',
      agent_hostname = 'gastly', agent_os = 'darwin', agent_arch = 'arm64', agent_user = 'seba',
      explicit_manager = 'brew', explicit_packages = ${sqlTextArray(['jq', 'ripgrep', 'fd', 'btop', 'wget'])},
      explicit_reported_at = now() - interval '3 minutes', health = 'drift'
    WHERE id = '${gastly.id}';

    UPDATE hosts SET
      os = 'linux', enrolled_at = now() - interval '20 days', last_seen_at = now() - interval '18 minutes',
      connected = false, agent_instance_uid = '${uidCloud}', agent_version = '0.1.0',
      agent_hostname = 'cloud-server', agent_os = 'linux', agent_arch = 'amd64', agent_user = 'root',
      explicit_manager = 'pacman', explicit_packages = ${sqlTextArray(['jq', 'ripgrep', 'fd', 'btop', 'tailscale', 'docker', 'docker-compose'])},
      explicit_reported_at = now() - interval '18 minutes', health = 'in_sync'
    WHERE id = '${cloudServer.id}';

    UPDATE hosts SET
      os = 'linux', enrolled_at = now() - interval '30 days', last_seen_at = now() - interval '3 days',
      connected = false, agent_instance_uid = '${uidOldNas}', agent_version = '0.1.0',
      agent_hostname = 'old-nas', agent_os = 'linux', agent_arch = 'amd64', agent_user = 'root'
    WHERE id = '${oldNas.id}';
  `)

  await api(origin, 'POST', `/api/hosts/${oldNas.id}/disable`)

  const umbreonState = await api(origin, 'GET', `/api/hosts/${umbreon.id}/state`)
  const venusaurState = await api(origin, 'GET', `/api/hosts/${venusaur.id}/state`)
  const gastlyState = await api(origin, 'GET', `/api/hosts/${gastly.id}/state`)
  const cloudState = await api(origin, 'GET', `/api/hosts/${cloudServer.id}/state`)

  const umbreonPlan = {
    resources: [
      { id: { kind: 'package', name: 'pacman:docker-compose' }, action: 'create', desired: 'latest' },
      { id: { kind: 'package', name: 'pacman:sl' }, action: 'remove', current: '5.05-1' },
      { id: { kind: 'tool', name: 'node' }, action: 'update', current: '22.14.0', desired: '24' },
      { id: { kind: 'tool', name: 'postgres' }, action: 'create', desired: '19' },
      { id: { kind: 'package', name: 'jq' }, action: 'noop', current: '1.7.1', desired: 'latest' },
    ],
    summary: { create: 2, update: 1, remove: 1, noop: 1 },
  }
  const venusaurPlan = {
    resources: [
      { id: { kind: 'package', name: 'jq' }, action: 'noop', current: '1.7.1', desired: 'latest' },
      { id: { kind: 'tool', name: 'node' }, action: 'noop', current: '24.0.0', desired: '24' },
    ],
    summary: { noop: 2 },
  }
  const gastlyPlan = {
    resources: [
      { id: { kind: 'package', name: 'brew-cask:ghostty' }, action: 'create', desired: 'latest' },
      { id: { kind: 'tool', name: 'node' }, action: 'update', current: '22.14.0', desired: '24' },
      { id: { kind: 'tool', name: 'gh' }, action: 'update', current: '2.65.0', desired: 'latest' },
      { id: { kind: 'package', name: 'jq' }, action: 'noop', current: '1.7.1', desired: 'latest' },
    ],
    summary: { create: 1, update: 2, noop: 1 },
  }
  const cloudPlan = {
    resources: [
      { id: { kind: 'package', name: 'pacman:docker-compose' }, action: 'noop', current: '2.32.0', desired: 'latest' },
    ],
    summary: { noop: 1 },
  }

  const umbreonHash = sha256(umbreonState.config)
  const venusaurHash = sha256(venusaurState.config)
  const gastlyHash = sha256(gastlyState.config)
  const cloudHash = sha256(cloudState.config)

  const umbreonPlanHash = sha256(JSON.stringify(umbreonPlan))
  const venusaurPlanHash = sha256(JSON.stringify(venusaurPlan))
  const gastlyPlanHash = sha256(JSON.stringify(gastlyPlan))
  const cloudPlanHash = sha256(JSON.stringify(cloudPlan))

  const passkeyPqId = randomUUID()
  const passkeyEsId = randomUUID()
  const syncPendingId = randomUUID()
  const syncActiveId = randomUUID()
  const syncDoneId = randomUUID()
  const approvalActiveId = randomUUID()
  const approvalDoneId = randomUUID()

  const activeApprovalHosts = [
    { host_id: umbreon.id, instance_uid: uidUmbreon, config_hash: umbreonHash, plan_hash: umbreonPlanHash },
    { host_id: gastly.id, instance_uid: uidGastly, config_hash: gastlyHash, plan_hash: gastlyPlanHash },
    { host_id: cloudServer.id, instance_uid: uidCloud, config_hash: cloudHash, plan_hash: cloudPlanHash },
    { host_id: venusaur.id, instance_uid: uidVenusaur, config_hash: venusaurHash, plan_hash: venusaurPlanHash },
  ]
  const doneApprovalHosts = [
    { host_id: venusaur.id, instance_uid: uidVenusaur, config_hash: venusaurHash, plan_hash: venusaurPlanHash },
  ]
  const dummyAssertion = {
    credential_id: 'c2VkLWNyZWQtcHE',
    authenticator_data: 'c2VlZC1hdXRoLWRhdGE',
    client_data_json: 'c2VlZC1jbGllbnQtZGF0YQ',
    signature: 'c2VlZC1zaWduYXR1cmU',
  }

  const isoAgo = (minutes) => new Date(Date.now() - minutes * 60_000).toISOString()

  execSql(dbContainer, dbPort, `
    INSERT INTO host_plans (host_id, config, config_hash, plan_hash, exit_code, plan, error, reported_at) VALUES
      ('${umbreon.id}', 'current', ${sqlLiteral(umbreonHash)}, ${sqlLiteral(umbreonPlanHash)}, 2, ${sqlJson(umbreonPlan)}, NULL, now() - interval '2 minutes'),
      ('${venusaur.id}', 'current', ${sqlLiteral(venusaurHash)}, ${sqlLiteral(venusaurPlanHash)}, 0, ${sqlJson(venusaurPlan)}, NULL, now() - interval '4 minutes'),
      ('${gastly.id}', 'current', ${sqlLiteral(gastlyHash)}, ${sqlLiteral(gastlyPlanHash)}, 2, ${sqlJson(gastlyPlan)}, NULL, now() - interval '3 minutes'),
      ('${cloudServer.id}', 'current', ${sqlLiteral(cloudHash)}, ${sqlLiteral(cloudPlanHash)}, 0, ${sqlJson(cloudPlan)}, NULL, now() - interval '18 minutes');

    UPDATE hosts SET drift_plan_hash = ${sqlLiteral(umbreonPlanHash)} WHERE id = '${umbreon.id}';
    UPDATE hosts SET drift_plan_hash = ${sqlLiteral(gastlyPlanHash)} WHERE id = '${gastly.id}';

    INSERT INTO passkeys (id, login, name, credential_id, public_key, algorithm, created_at) VALUES
      ('${passkeyPqId}', ${sqlLiteral(login)}, '1Password · MacBook', decode('736565642d6d6c6473612d3635', 'hex'), decode('3059301306072a8648ce3d020106082a8648ce3d03010703420004', 'hex'), -49, now() - interval '5 days'),
      ('${passkeyEsId}', ${sqlLiteral(login)}, 'YubiKey 5C', decode('736565642d6573323536', 'hex'), decode('3059301306072a8648ce3d020106082a8648ce3d03010703420005', 'hex'), -7, now() - interval '12 days');

    INSERT INTO syncs (id, created_at, created_by) VALUES
      ('${syncDoneId}', now() - interval '2 hours', ${sqlLiteral(login)}),
      ('${syncActiveId}', now() - interval '10 minutes', ${sqlLiteral(login)}),
      ('${syncPendingId}', now() - interval '1 minute', ${sqlLiteral(login)});

    INSERT INTO approvals (id, sync_id, by, passkey_id, hosts, assertion, created_at) VALUES
      ('${approvalDoneId}', '${syncDoneId}', ${sqlLiteral(login)}, '${passkeyPqId}', ${sqlJson(doneApprovalHosts)}, ${sqlJson(dummyAssertion)}, now() - interval '119 minutes'),
      ('${approvalActiveId}', '${syncActiveId}', ${sqlLiteral(login)}, '${passkeyPqId}', ${sqlJson(activeApprovalHosts)}, ${sqlJson(dummyAssertion)}, now() - interval '9 minutes');

    INSERT INTO sync_hosts (sync_id, host_id, status, approval_id, plan_hash, log, reported_at, step, started_at, progress_at, steps) VALUES
      ('${syncDoneId}', '${venusaur.id}', 'applied', '${approvalDoneId}', ${sqlLiteral(venusaurPlanHash)}, 'pacman -S --noconfirm --needed btop\nmise install node@24\ndone.', now() - interval '118 minutes', NULL, now() - interval '119 minutes', now() - interval '118 minutes', ${sqlJson([{ step: 'native', at: isoAgo(119) }, { step: 'mise', at: isoAgo(118.5) }])}),
      ('${syncDoneId}', '${cloudServer.id}', 'in_sync', NULL, ${sqlLiteral(cloudPlanHash)}, NULL, now() - interval '119 minutes', NULL, NULL, NULL, '[]'::jsonb),

      ('${syncActiveId}', '${gastly.id}', 'failed', '${approvalActiveId}', ${sqlLiteral(gastlyPlanHash)}, '==> Installing Cask ghostty\nError: Cask ghostty download failed: curl: (22) The requested URL returned error: 503', now() - interval '6 minutes', NULL, now() - interval '8 minutes', now() - interval '6 minutes', ${sqlJson([{ step: 'native', at: isoAgo(8) }])}),
      ('${syncActiveId}', '${umbreon.id}', 'applying', '${approvalActiveId}', ${sqlLiteral(umbreonPlanHash)}, '==> pacman -S --noconfirm --needed docker-compose\nresolving dependencies...\n==> mise install node@24 postgres@19\ndownloading node 24.0.0...', NULL, 'mise', now() - interval '2 minutes', now() - interval '6 seconds', ${sqlJson([{ step: 'native', at: isoAgo(2) }, { step: 'mise', at: isoAgo(1) }])}),
      ('${syncActiveId}', '${cloudServer.id}', 'waiting', '${approvalActiveId}', ${sqlLiteral(cloudPlanHash)}, NULL, NULL, NULL, NULL, NULL, '[]'::jsonb),
      ('${syncActiveId}', '${venusaur.id}', 'applied', '${approvalActiveId}', ${sqlLiteral(venusaurPlanHash)}, '==> mise bootstrap --yes --only packages,tools\nall tools up to date.', now() - interval '7 minutes', NULL, now() - interval '8 minutes', now() - interval '7 minutes', ${sqlJson([{ step: 'mise', at: isoAgo(8) }])}),

      ('${syncPendingId}', '${umbreon.id}', 'picked', NULL, NULL, NULL, NULL, NULL, NULL, NULL, '[]'::jsonb),
      ('${syncPendingId}', '${gastly.id}', 'picked', NULL, NULL, NULL, NULL, NULL, NULL, NULL, '[]'::jsonb),
      ('${syncPendingId}', '${venusaur.id}', 'picked', NULL, NULL, NULL, NULL, NULL, NULL, NULL, '[]'::jsonb),
      ('${syncPendingId}', '${cloudServer.id}', 'picked', NULL, NULL, NULL, NULL, NULL, NULL, NULL, '[]'::jsonb);

    INSERT INTO events (host_id, sync_id, kind, at, data) VALUES
      ('${umbreon.id}', NULL, 'host.enrolled', now() - interval '6 days', '{"node":"umbreon.tail9f401c.ts.net"}'::jsonb),
      ('${umbreon.id}', NULL, 'host.connected', now() - interval '2 hours', '{}'::jsonb),
      ('${umbreon.id}', NULL, 'drift.detected', now() - interval '2 minutes', '{}'::jsonb),
      ('${venusaur.id}', NULL, 'host.enrolled', now() - interval '14 days', '{"node":"venusaur.tail9f401c.ts.net"}'::jsonb),
      ('${venusaur.id}', NULL, 'host.connected', now() - interval '5 hours', '{}'::jsonb),
      ('${gastly.id}', NULL, 'host.enrolled', now() - interval '10 days', '{"node":"gastly.tail9f401c.ts.net"}'::jsonb),
      ('${gastly.id}', NULL, 'drift.detected', now() - interval '3 minutes', '{}'::jsonb),
      ('${cloudServer.id}', NULL, 'host.enrolled', now() - interval '20 days', '{"node":"cloud-server.tail9f401c.ts.net"}'::jsonb),
      ('${cloudServer.id}', NULL, 'host.disconnected', now() - interval '18 minutes', '{}'::jsonb),
      (NULL, NULL, 'passkey.registered', now() - interval '12 days', ${sqlJson({ by: login, name: 'YubiKey 5C' })}),
      (NULL, NULL, 'passkey.registered', now() - interval '5 days', ${sqlJson({ by: login, name: '1Password · MacBook' })}),
      (NULL, '${syncDoneId}', 'sync.created', now() - interval '2 hours', ${sqlJson({ by: login, hosts: 2 })}),
      ('${venusaur.id}', '${syncDoneId}', 'sync.approved', now() - interval '119 minutes', ${sqlJson({ by: login })}),
      ('${venusaur.id}', '${syncDoneId}', 'plan.applied', now() - interval '118 minutes', '{}'::jsonb),
      (NULL, '${syncActiveId}', 'sync.created', now() - interval '10 minutes', ${sqlJson({ by: login, hosts: 4 })}),
      ('${venusaur.id}', '${syncActiveId}', 'sync.approved', now() - interval '9 minutes', ${sqlJson({ by: login })}),
      ('${umbreon.id}', '${syncActiveId}', 'sync.approved', now() - interval '9 minutes', ${sqlJson({ by: login })}),
      ('${gastly.id}', '${syncActiveId}', 'sync.approved', now() - interval '9 minutes', ${sqlJson({ by: login })}),
      ('${cloudServer.id}', '${syncActiveId}', 'sync.approved', now() - interval '9 minutes', ${sqlJson({ by: login })}),
      ('${venusaur.id}', '${syncActiveId}', 'plan.applied', now() - interval '7 minutes', '{}'::jsonb),
      ('${gastly.id}', '${syncActiveId}', 'apply.failed', now() - interval '6 minutes', '{}'::jsonb),
      (NULL, '${syncPendingId}', 'sync.created', now() - interval '1 minute', ${sqlJson({ by: login, hosts: 4 })});
  `)
}

module.exports = { seed }
