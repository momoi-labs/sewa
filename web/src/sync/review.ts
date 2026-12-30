import type { HostPlan, PlanResource, Sync, SyncHost } from '../api';
import { canSign, plural } from './sync';

type Target = { hash: string; resources: PlanResource[] };

export type ReviewedHost = { id: string; name: string; target: Target | null };

export type PlanChange = { id: string; name: string; text: string };

const hashOf = (plan: { config_hash: string; plan_hash: string }) => `${plan.config_hash} ${plan.plan_hash}`;

export function freeze(sync: Sync): ReviewedHost[] {
  return sync.hosts.map((host) => ({
    id: host.id,
    name: host.name,
    target:
      canSign(host) && host.plan ? { hash: hashOf(host.plan), resources: host.plan.plan?.resources ?? [] } : null,
  }));
}

const verbs: Record<string, string> = { create: 'installs', update: 'updates', remove: 'removes' };

const keyOf = (resource: PlanResource) => `${resource.id.kind}:${resource.id.name}`;
const lineOf = (resource: PlanResource) =>
  [keyOf(resource), resource.action, resource.current, resource.desired].join(' ');

function describe(resources: PlanResource[], prefix = ''): string[] {
  return resources
    .filter((resource) => resource.action in verbs)
    .map((resource) => `${prefix}${verbs[resource.action]} ${resource.id.name}`);
}

function compare(was: Target, now: Target): string {
  const before = new Set(was.resources.map(lineOf));
  const changing = new Set(now.resources.filter((resource) => resource.action in verbs).map(keyOf));
  const parts = [
    ...describe(
      now.resources.filter((resource) => !before.has(lineOf(resource))),
      'now ',
    ),
    ...describe(
      was.resources.filter((resource) => !changing.has(keyOf(resource))),
      'no longer ',
    ),
  ];
  return parts.join(', ') || 'has a new plan';
}

export function changedPlans(reviewed: ReviewedHost[], sync: Sync): PlanChange[] {
  const current = freeze(sync);
  const ids = new Set([...reviewed, ...current].map((host) => host.id));
  return [...ids].flatMap((id) => {
    const before = reviewed.find((host) => host.id === id);
    const after = current.find((host) => host.id === id);
    const was = before?.target ?? null;
    const now = after?.target ?? null;
    if (was?.hash === now?.hash) return [];
    const name = (after ?? before)!.name;
    if (!now) return [{ id, name, text: 'no longer has a plan to sign' }];
    if (!was) return [{ id, name, text: ['now has a plan', describe(now.resources).join(', ')].filter(Boolean).join(': ') }];
    return [{ id, name, text: compare(was, now) }];
  });
}

export function sameReview(reviewed: ReviewedHost[], targets: HostPlan[]): boolean {
  const signed = reviewed.filter((host) => host.target);
  return (
    signed.length === targets.length &&
    targets.every((target) => signed.find((host) => host.id === target.host_id)?.target?.hash === hashOf(target))
  );
}

export type PlanFilter = { query: string; only: string };

export const ALL_HOSTS = '*';
export const noFilter: PlanFilter = { query: '', only: ALL_HOSTS };

type ScopedChange = { host: SyncHost; resource: PlanResource };

const nouns: [string, string, string][] = [
  ['create', 'install', 'installs'],
  ['update', 'update', 'updates'],
  ['remove', 'removal', 'removals'],
];

export function scopeOf(sync: Sync) {
  const hosts = sync.hosts.filter(canSign);
  const changes: ScopedChange[] = hosts.flatMap((host) =>
    (host.plan?.plan?.resources ?? [])
      .filter((resource) => resource.action in verbs)
      .map((resource) => ({ host, resource })),
  );
  return {
    hosts,
    changes,
    removals: changes.filter(({ resource }) => resource.action === 'remove'),
    counts: nouns
      .map(([action, one, many]) => ({ n: changes.filter(({ resource }) => resource.action === action).length, one, many }))
      .filter(({ n }) => n > 0)
      .map(({ n, one, many }) => plural(n, one, many)),
    rest: sync.hosts.filter((host) => !hosts.includes(host)),
    offline: hosts.filter((host) => host.status !== 'connected'),
  };
}

export type SigningScope = ReturnType<typeof scopeOf>;

export function hiddenChanges(scope: SigningScope, filter: PlanFilter): ScopedChange[] {
  const typed = filter.query.trim().toLowerCase();
  return scope.changes.filter(
    ({ host, resource }) =>
      (filter.only !== ALL_HOSTS && host.id !== filter.only) || !resource.id.name.toLowerCase().includes(typed),
  );
}
