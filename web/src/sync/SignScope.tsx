import { Button } from '@momoi-labs/kiso-react';
import type { ReactNode } from 'react';

import type { Sync } from '../api';
import { Notice } from '../components/Notice';
import type { hiddenChanges, PlanChange, SigningScope } from './review';
import { type PlanState, planState, plural } from './sync';

const reasons: Record<PlanState, string> = {
  in_sync: 'in sync',
  offline: 'offline, no plan',
  failed: 'plan failed',
  planning: 'still planning',
  changes: 'signed already',
};

const namesOf = (hosts: { name: string }[]) => hosts.map((host) => host.name).join(', ');

export function SignScope({ sync, scope, children }: { sync: Sync; scope: SigningScope; children: ReactNode }) {
  return (
    <section className="sign-scope stack-sm" aria-label="Signing scope">
      <h3 className="t-h3">
        This signature covers {plural(scope.hosts.length, 'plan')} on {scope.hosts.length} of{' '}
        {plural(sync.hosts.length, 'selected host')}
      </h3>
      <ul className="fact-list">
        <li>
          <strong>Hosts:</strong> {namesOf(scope.hosts)}
        </li>
        <li>
          <strong>Changes:</strong> {scope.counts.join(', ')}
        </li>
        {scope.removals.length > 0 && (
          <li className="text-danger">
            <strong>Removes:</strong>{' '}
            <span className="mono">
              {scope.removals
                .map(({ host, resource }) => `${resource.id.name} (${resource.current ?? '?'}) from ${host.name}`)
                .join(', ')}
            </span>
          </li>
        )}
        {scope.rest.length > 0 && (
          <li>
            <strong>Not covered:</strong>{' '}
            {scope.rest.map((host) => `${host.name} (${reasons[planState(host)]})`).join(', ')}
          </li>
        )}
        {scope.offline.length > 0 && (
          <li>
            <strong>Disconnected:</strong> {namesOf(scope.offline)} would apply when back online.
          </li>
        )}
      </ul>
      {children}
    </section>
  );
}

export function HiddenChanges({
  hidden,
  onReset,
}: {
  hidden: ReturnType<typeof hiddenChanges>;
  onReset: () => void;
}) {
  if (hidden.length === 0) return null;
  const removals = hidden.filter(({ resource }) => resource.action === 'remove').length;
  const what = removals > 0 ? plural(removals, 'removal') : plural(hidden.length, 'change');
  return (
    <Notice
      tone="warning"
      title={`Your filter hides ${what} that you would sign`}
      action={
        <Button type="button" size="sm" variant="primary" onClick={onReset}>
          Review all changes
        </Button>
      }
    >
      <span>Show every change before you sign.</span>
    </Notice>
  );
}

export function PlanChanges({ changes, onReviewed }: { changes: PlanChange[]; onReviewed: () => void }) {
  if (changes.length === 0) return null;
  return (
    <Notice
      tone="warning"
      title={`${plural(changes.length, 'plan')} changed since you reviewed ${changes.length === 1 ? 'it' : 'them'}`}
      action={
        <Button type="button" size="sm" onClick={onReviewed}>
          I reviewed the new plans
        </Button>
      }
    >
      <ul className="fact-list">
        {changes.map((change) => (
          <li key={change.id}>
            <strong>{change.name}</strong> {change.text}
          </li>
        ))}
      </ul>
      <span>Nothing was signed.</span>
    </Notice>
  );
}
