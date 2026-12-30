import { Badge } from '@momoi-labs/kiso-react';

import type { Named } from '../api';

export function AffectedHosts({ hosts }: { hosts: Named[] }) {
  return (
    <div className="stack-xs">
      <p className="t-caps">Affected hosts ({hosts.length})</p>
      {hosts.length === 0 ? (
        <p className="muted">No host has this role.</p>
      ) : (
        <ul className="host-badges" aria-label="Affected hosts">
          {hosts.map((host) => (
            <li key={host.id}>
              <Badge variant="neutral">{host.name}</Badge>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}
