import {
  Alert,
  AlertContent,
  AlertDescription,
  AlertTitle,
  Badge,
  Button,
  Card,
  CardContent,
  Checkbox,
  Dot,
  LogView,
  LogViewLine,
  PageHeader,
  PageHeaderDescription,
  PageHeaderTitle,
  Popover,
  PopoverContent,
  PopoverTrigger,
  Progress,
  RadioGroup,
  RadioGroupItem,
  Search,
  Skeleton,
  Spinner,
  StatusBadge,
  StepList,
  Steps,
  type StepItem,
  type StepsItem,
  Tabs,
  TabsContent,
  TabsList,
  TabsTrigger,
  useToast,
} from '@momoi-labs/kiso-react';
import { ChevronDown } from 'lucide-react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { getRouteApi, Link } from '@tanstack/react-router';
import { useCallback, useEffect, useLayoutEffect, useRef, useState } from 'react';

import { ApiFailure, approveSync, type Sync, type SyncHost, syncApprovalOptions, syncQuery } from '../api';
import { ErrorAlert, errorCode } from '../components/ErrorAlert';
import { Notice } from '../components/Notice';
import { PasskeyError } from '../components/PasskeyError';
import { formatClock, formatDateTime, osNames } from '../format';
import { AddPasskeyLink } from '../passkeys/AddPasskeyLink';
import { useMyPasskeys } from '../passkeys/useMyPasskeys';
import { signApproval } from '../webauthn';
import { byName } from './byPackage';
import { HostPlan, PlanByPackage } from './PlanByPackage';
import { changedPlans, freeze, hiddenChanges, noFilter, type ReviewedHost, sameReview, scopeOf } from './review';
import { HiddenChanges, PlanChanges, SignScope } from './SignScope';
import { Stalled } from './Stalled';
import {
  activity,
  type ActivityEvent,
  filterOf,
  finishedAt,
  type HostFilter,
  hostFilters,
  progressStepLabel,
  orderHosts,
  planState,
  plural,
  type PlanState,
  sameTargets,
  tally,
} from './sync';

const route = getRouteApi('/sync/$syncId');

export function SyncRunPage() {
  const { syncId } = route.useParams();
  const sync = useQuery(syncQuery(syncId));

  return (
    <>
      <PageHeader>
        <PageHeaderTitle>Sync</PageHeaderTitle>
        <PageHeaderDescription>
          {sync.data
            ? `Started ${formatDateTime(sync.data.created_at)} by ${sync.data.created_by}.`
            : 'Each host plans, you sign the plans, and each host applies its own.'}
        </PageHeaderDescription>
      </PageHeader>
      {sync.isError && !sync.data ? (
        <ErrorAlert error={sync.error} thing="sync" onRetry={() => void sync.refetch()} />
      ) : sync.data ? (
        <>
          {sync.isError && (
            <Stalled
              updatedAt={sync.dataUpdatedAt}
              busy={sync.isFetching}
              onRefresh={() => void sync.refetch()}
            />
          )}
          <Run key={syncId} sync={sync.data} />
        </>
      ) : (
        <Skeleton />
      )}
    </>
  );
}

function useSign(sync: Sync, reviewed: ReviewedHost[] | null) {
  const queryClient = useQueryClient();
  const toast = useToast();
  return useMutation({
    mutationFn: async (hosts?: string[]) => {
      const options = await syncApprovalOptions(sync.id, hosts);
      if (!sameTargets(sync, options.hosts, hosts)) throw new ApiFailure(409, 'stale_plans');
      if (!hosts && reviewed && !sameReview(reviewed, options.hosts)) throw new ApiFailure(409, 'plans_changed');
      return approveSync(sync.id, options.approval_id, await signApproval(options), hosts);
    },
    onSuccess: async (next) => {
      queryClient.setQueryData(['syncs', next.id], next);
      await Promise.all([['syncs'], ['hosts']].map((queryKey) => queryClient.invalidateQueries({ queryKey })));
      toast('success', 'Plans signed', 'Each agent checks the signature, then applies its plan.');
    },
    onError: () => queryClient.invalidateQueries({ queryKey: ['syncs', sync.id], exact: true }),
  });
}

const PLAN_ERRORS = ['plans_changed', 'stale_plans'];

function RunExits() {
  return (
    <div className="row-wrap">
      <Button size="sm" asChild>
        <Link to="/sync/new">New sync</Link>
      </Button>
      <Button size="sm" variant="ghost" asChild>
        <Link to="/">Hosts</Link>
      </Button>
    </div>
  );
}

function Run({ sync }: { sync: Sync }) {
  const [reviewed, setReviewed] = useState<ReviewedHost[] | null>(null);
  if (reviewed === null && sync.status === 'ready') setReviewed(freeze(sync));
  const sign = useSign(sync, reviewed);
  if (sync.approvals.length > 0) return <SignedRun sync={sync} sign={sign} />;
  return (
    <ReviewRun
      sync={sync}
      sign={sign}
      reviewed={reviewed}
      onReviewed={() => {
        sign.reset();
        setReviewed(freeze(sync));
      }}
    />
  );
}

function ReviewRun({
  sync,
  sign,
  reviewed,
  onReviewed,
}: {
  sync: Sync;
  sign: ReturnType<typeof useSign>;
  reviewed: ReviewedHost[] | null;
  onReviewed: () => void;
}) {
  const plansRef = useRef<HTMLDivElement>(null);
  const [filter, setFilter] = useState(noFilter);
  const passkeys = useMyPasskeys();
  const ready = sync.status === 'ready';
  const nothing = sync.status === 'done';
  const changes = reviewed ? changedPlans(reviewed, sync) : [];
  const scope = scopeOf(sync);
  const hidden = hiddenChanges(scope, filter);
  const states = sync.hosts.map((host) => planState(host));
  const count = (state: PlanState) => states.filter((one) => one === state).length;
  const allInSync = nothing && count('in_sync') === states.length;
  const explained = changes.length > 0 && PLAN_ERRORS.includes(errorCode(sign.error));

  const steps: StepItem[] = [
    {
      key: 'hosts',
      label: 'Pick hosts',
      state: 'done',
      meta: plural(sync.hosts.length, 'host'),
      detail: <PickedHosts hosts={sync.hosts} />,
    },
    {
      key: 'plans',
      label: 'Plans',
      state: sync.status === 'planning' ? 'running' : 'done',
      meta: [
        count('changes') && plural(count('changes'), 'plan'),
        count('in_sync') && `${count('in_sync')} in sync`,
        count('offline') && `${count('offline')} offline`,
        count('failed') && `${count('failed')} failed`,
      ]
        .filter(Boolean)
        .join(', '),
      detail: allInSync ? undefined : (
        <div ref={plansRef} className="plan-review">
          <PlanByPackage hosts={sync.hosts} filter={filter} onFilter={setFilter} />
        </div>
      ),
    },
    {
      key: 'sign',
      label: 'Sign',
      state: nothing ? 'skipped' : ready ? 'running' : 'pending',
      meta: nothing ? 'Nothing to sign' : ready ? 'Waiting for you' : undefined,
      detail: ready ? (
        <SignScope sync={sync} scope={scope}>
          <HiddenChanges
            hidden={hidden}
            onReset={() => {
              setFilter(noFilter);
              plansRef.current?.scrollIntoView?.({ block: 'start' });
            }}
          />
          {sign.isError && !explained && <PasskeyError error={sign.error} thing="sync" syncId={sync.id} />}
          {passkeys.ready && passkeys.mine.length === 0 ? (
            errorCode(sign.error) !== 'no_passkey' && (
              <Notice
                tone="warning"
                title="You need a passkey to sign"
                action={<AddPasskeyLink syncId={sync.id} />}
              >
                <span>Your login has none. Add one, pin it on each host, then come back to this sync.</span>
              </Notice>
            )
          ) : (
            <div className="row-wrap">
              <Button
                type="button"
                variant="primary"
                aria-busy={sign.isPending}
                disabled={changes.length > 0 || hidden.length > 0}
                onClick={() => {
                  if (!sign.isPending) sign.mutate(undefined);
                }}
              >
                {sign.isPending && <Spinner size="sm" />}
                Sign {plural(scope.hosts.length, 'plan')}
              </Button>
              {changes.length > 0 && <span className="muted">Review the changed plans first.</span>}
            </div>
          )}
        </SignScope>
      ) : undefined,
    },
    { key: 'apply', label: 'Apply', state: nothing ? 'skipped' : 'pending' },
  ];

  return (
    <div className="stack">
      {nothing && <NothingToSign states={states} />}
      {nothing && <RunExits />}
      <PlanChanges changes={changes} onReviewed={onReviewed} />
      <Card>
        <CardContent>
          <StepList label="Sync progress" steps={steps} />
        </CardContent>
      </Card>
    </div>
  );
}

function useNarrow() {
  const query = '(max-width: 719px)';
  const [narrow, setNarrow] = useState(() => window.matchMedia(query).matches);
  useEffect(() => {
    const media = window.matchMedia(query);
    const update = () => setNarrow(media.matches);
    update();
    media.addEventListener('change', update);
    return () => media.removeEventListener('change', update);
  }, []);
  return narrow;
}

const stepLabel: Record<SyncHost['step'], string> = {
  picked: 'Not signed',
  in_sync: 'In sync',
  skipped: 'Skipped',
  waiting: 'Waiting',
  applying: 'Applying',
  applied: 'Applied',
  failed: 'Failed',
  replan: 'Plan changed',
};

function stepTone(step: SyncHost['step']): 'success' | 'danger' | 'neutral' {
  if (step === 'applied' || step === 'applying') return 'success';
  return step === 'failed' || step === 'replan' ? 'danger' : 'neutral';
}

function SignedRun({ sync, sign }: { sync: Sync; sign: ReturnType<typeof useSign> }) {
  const narrow = useNarrow();
  const hosts = tally(sync);
  const [tab, setTab] = useState<'activity' | 'hosts'>('activity');
  const [fromActivity, setFromActivity] = useState(false);
  const [statuses, setStatuses] = useState<ReadonlySet<HostFilter>>(new Set());
  const [feedQuery, setFeedQuery] = useState('');
  const [hostQuery, setHostQuery] = useState('');
  const [order, setOrder] = useState<FeedOrder>('new');
  const [selected, setSelected] = useState(() => orderHosts(sync.hosts)[0]?.id ?? null);
  const matches = (host: SyncHost) => {
    const filter = filterOf(host.step);
    return statuses.size === 0 || (filter !== null && statuses.has(filter));
  };
  const hostTyped = hostQuery.trim().toLowerCase();
  const visible = orderHosts(sync.hosts).filter((host) => matches(host) && host.name.toLowerCase().includes(hostTyped));
  const feedTyped = feedQuery.trim().toLowerCase();
  const events = activity(sync).filter((event) =>
    event.host ? matches(event.host) && event.host.name.toLowerCase().includes(feedTyped) : statuses.size === 0 && !feedTyped,
  );
  const current = visible.find((host) => host.id === selected) ?? visible[0];
  useEffect(() => {
    if (tab === 'hosts' && selected && narrow) {
      document.querySelector('.host-row[aria-current="true"]')?.scrollIntoView?.({ block: 'start' });
    }
  }, [narrow, selected, tab]);
  const reveal = useCallback(
    (row: HTMLElement | null) => {
      row?.scrollIntoView?.({ block: narrow ? 'start' : 'nearest' });
      row?.focus({ preventScroll: true });
    },
    [narrow],
  );
  const counts: Record<HostFilter, number> = {
    failed: hosts.failed.length,
    replan: hosts.replan.length,
    applying: hosts.applying.length,
    waiting: hosts.waiting.length,
    applied: hosts.applied.length,
    in_sync: hosts.inSync.length,
    skipped: hosts.skipped.length,
  };
  const open = hosts.waiting.length + hosts.applying.length;
  const failing = orderHosts([...hosts.failed, ...hosts.replan]);
  const finished = hosts.applied.length + failing.length;
  const total = open + finished;
  const approval = sync.approvals[0]!;
  const applyStatus: StepsItem['status'] = open > 0 ? undefined : failing.length > 0 ? 'error' : 'completed';
  const steps: StepsItem[] = [
    { id: 'hosts', label: 'Pick hosts', status: 'completed', description: plural(sync.hosts.length, 'host') },
    { id: 'plans', label: 'Plans', status: 'completed', description: plural(total, 'plan') },
    { id: 'sign', label: 'Sign', status: 'completed', description: formatClock(approval.created_at) },
    {
      id: 'apply',
      label: 'Apply',
      status: applyStatus,
      description: failing.length > 0 ? `${failing.length} failed` : undefined,
    },
  ];
  const searched = tab === 'activity' ? feedTyped : hostTyped;
  const clear = () => {
    setStatuses(new Set());
    setFeedQuery('');
    setHostQuery('');
  };
  const openHost = (id: string) => {
    setSelected(id);
    setHostQuery('');
    setTab('hosts');
    setFromActivity(true);
  };
  const jump = tab === 'hosts' && failing.some((host) => host.id === current?.id) ? undefined : failing[0];
  const detail = current && <HostDetail host={current} syncId={sync.id} sign={sign} />;

  return (
    <Card className="run-panel">
      <CardContent className="stack-sm">
        <Finished sync={sync} />
        <Steps label="Sync progress" items={steps} current={open > 0 ? 'apply' : null} />
        {total > 0 && (
          <Progress
            label="Apply progress"
            value={finished}
            max={total}
            valueText={`${finished} of ${plural(total, 'attempted host')} reported`}
          />
        )}
        <Tally hosts={hosts} />
        {jump && (
          <div className="row-wrap">
            <Button type="button" size="sm" variant="ghost" className="btn-link btn-wrap" onClick={() => openHost(jump.id)}>
              Go to {jump.name}: {stepLabel[jump.step].toLowerCase()}
            </Button>
          </div>
        )}
        {open === 0 && <RunExits />}
      </CardContent>
      <Tabs
        className="run-tabs"
        value={tab}
        onValueChange={(value) => {
          setTab(value as typeof tab);
          setFromActivity(false);
        }}
      >
        <div className="run-tabbar">
          <TabsList aria-label="Sync run views">
            <TabsTrigger value="activity">
              Activity <Badge variant="neutral" className="badge-count">{events.length}</Badge>
            </TabsTrigger>
            <TabsTrigger value="hosts">
              Hosts <Badge variant="neutral" className="badge-count">{visible.length}</Badge>
            </TabsTrigger>
          </TabsList>
          <div className="list-filters run-tools">
            {tab === 'activity' && (
              <Search
                aria-label="Search hosts"
                placeholder="Search hosts"
                value={feedQuery}
                onChange={(event) => setFeedQuery(event.target.value)}
              />
            )}
            <StatusFilter value={statuses} counts={counts} narrow={narrow} onChange={setStatuses} />
            {tab === 'activity' && (
              <RadioGroup
                className="run-order"
                variant="segmented"
                label="Order"
                value={order}
                onValueChange={(value) => setOrder(value as FeedOrder)}
              >
                <RadioGroupItem value="new" label="Newest first" />
                <RadioGroupItem value="old" label="Oldest first" />
              </RadioGroup>
            )}
            <Button type="button" disabled={statuses.size === 0 && !searched} onClick={clear}>
              Clear filters
            </Button>
          </div>
        </div>
        <TabsContent value="activity">
          <Feed key={`${order} ${[...statuses].join()} ${feedTyped}`} events={events} order={order} onOpen={openHost} />
        </TabsContent>
        <TabsContent value="hosts">
          <div className="run-split">
            <div className="run-list stack-sm">
              <Search
                aria-label="Search hosts"
                placeholder="Search hosts"
                value={hostQuery}
                onChange={(event) => setHostQuery(event.target.value)}
              />
              {visible.length === 0 ? (
                <p className="muted" role="status">
                  No host matches.
                </p>
              ) : (
                <ul className="host-list" aria-label="Hosts">
                  {visible.map((host) => (
                    <li key={host.id}>
                      <button
                        type="button"
                        className="host-row"
                        aria-current={host.id === current?.id ? 'true' : undefined}
                        ref={fromActivity && host.id === current?.id ? reveal : undefined}
                        onClick={() => setSelected(host.id)}
                      >
                        <Dot variant={stepTone(host.step)} pulse={host.step === 'applying'} aria-hidden="true" />
                        <span className="host-row-name truncate" title={host.name}>
                          {host.name}
                        </span>
                        <span className="host-row-state">{stepLabel[host.step]}</span>
                      </button>
                      {narrow && host.id === current?.id && detail}
                    </li>
                  ))}
                </ul>
              )}
            </div>
            {!narrow && detail && <div className="run-detail">{detail}</div>}
          </div>
        </TabsContent>
      </Tabs>
    </Card>
  );
}

function Tally({ hosts }: { hosts: ReturnType<typeof tally> }) {
  const open = hosts.waiting.length + hosts.applying.length;
  const attempted = open + hosts.applied.length + hosts.failed.length + hosts.replan.length;
  const counts = [
    { label: 'Attempted', n: attempted },
    { label: 'Applied', n: hosts.applied.length },
    { label: 'Failed', n: hosts.failed.length, bad: true },
    { label: 'Plan changed', n: hosts.replan.length, bad: true },
    { label: 'Still running', n: open },
    { label: 'Skipped', n: hosts.skipped.length },
    { label: 'In sync', n: hosts.inSync.length },
  ].filter(({ n }) => n > 0);
  return (
    <dl className="run-tally" aria-label="Results by host">
      {counts.map(({ label, n, bad }) => (
        <div key={label} className={bad ? 'text-danger' : undefined}>
          <dt>{label}</dt>
          <dd className="mono">{n}</dd>
        </div>
      ))}
    </dl>
  );
}

function statusLabel(value: ReadonlySet<HostFilter>, narrow: boolean) {
  if (value.size === 0) return 'Status';
  const names = `Status: ${hostFilters
    .filter((filter) => value.has(filter.key))
    .map((filter) => filter.label)
    .join(', ')}`;
  return names.length <= (narrow ? 18 : 26) ? names : `Status: ${value.size} selected`;
}

function StatusFilter({
  value,
  counts,
  narrow,
  onChange,
}: {
  value: ReadonlySet<HostFilter>;
  counts: Record<HostFilter, number>;
  narrow: boolean;
  onChange: (next: ReadonlySet<HostFilter>) => void;
}) {
  return (
    <Popover>
      <PopoverTrigger asChild>
        <Button type="button" className="status-filter">
          <span className="truncate">{statusLabel(value, narrow)}</span>
          {value.size > 0 && (
            <Badge variant="neutral" className="badge-count" aria-hidden="true">
              {value.size}
            </Badge>
          )}
          <ChevronDown className="icon" aria-hidden="true" />
        </Button>
      </PopoverTrigger>
      <PopoverContent align={narrow ? 'start' : 'end'}>
        <fieldset className="host-filter">
          <legend className="t-caps">Status</legend>
          {hostFilters.map((filter) => (
            <label key={filter.key} className="host-filter-row">
              <Checkbox
                checked={value.has(filter.key)}
                onCheckedChange={(checked) => {
                  const next = new Set(value);
                  if (checked === true) next.add(filter.key);
                  else next.delete(filter.key);
                  onChange(next);
                }}
              />
              <span>{filter.label}</span>
              <span className="muted mono">{counts[filter.key]}</span>
            </label>
          ))}
        </fieldset>
      </PopoverContent>
    </Popover>
  );
}

type FeedOrder = 'new' | 'old';

function Feed({ events, order, onOpen }: { events: ActivityEvent[]; order: FeedOrder; onOpen: (host: string) => void }) {
  const ref = useRef<HTMLDivElement>(null);
  const [away, setAway] = useState(false);
  const shown = order === 'new' ? events : [...events].reverse();
  const keys = shown.map((event) => event.key).join(' ');
  const [seen, setSeen] = useState(keys);
  if (!away && seen !== keys) setSeen(keys);
  useLayoutEffect(() => {
    const feed = ref.current;
    if (order === 'old' && !away && feed) feed.scrollTop = feed.scrollHeight;
  }, [order, away, keys]);
  const known = new Set(seen.split(' '));
  const fresh = away ? shown.filter((event) => !known.has(event.key)).length : 0;
  const jump = () => {
    const feed = ref.current;
    if (feed) feed.scrollTop = order === 'new' ? 0 : feed.scrollHeight;
    setAway(false);
  };
  const pill = fresh > 0 && (
    <div className={`feed-new feed-new-${order === 'new' ? 'top' : 'bottom'}`}>
      <Button type="button" size="sm" variant="primary" onClick={jump}>
        {order === 'new' ? `${fresh} new` : `${fresh} new below`}
      </Button>
    </div>
  );

  if (events.length === 0) {
    return (
      <p className="muted run-feed-empty" role="status">
        No event matches.
      </p>
    );
  }
  return (
    <div
      ref={ref}
      className="run-feed"
      onScroll={() => {
        const feed = ref.current;
        if (!feed) return;
        const next = order === 'new' ? feed.scrollTop > 8 : feed.scrollHeight - feed.scrollTop - feed.clientHeight > 8;
        if (next !== away) setAway(next);
      }}
    >
      {order === 'new' && pill}
      <ol className="activity-feed" aria-label="Activity">
        {shown.map((event) => {
          const content = (
            <>
              <time className="mono muted" dateTime={event.at}>
                {formatClock(event.at)}
              </time>
              <span className="activity-who">
                <Dot
                  variant={event.kind === 'failed' || event.kind === 'replan' ? 'danger' : event.kind === 'applied' ? 'success' : 'neutral'}
                  aria-hidden="true"
                />
                <strong className="truncate">{event.who}</strong>
              </span>
              <span className="activity-text">{event.what}</span>
            </>
          );
          const host = event.host;
          return (
            <li key={event.key}>
              {host ? (
                <button type="button" className="activity-row" onClick={() => onOpen(host.id)}>
                  {content}
                </button>
              ) : (
                <div className="activity-row">{content}</div>
              )}
            </li>
          );
        })}
      </ol>
      {order === 'old' && pill}
    </div>
  );
}

function logLines(log: string) {
  return log.split('\n').map((line, index) => <LogViewLine key={index}>{line}</LogViewLine>);
}

const SIGNED: SyncHost['step'][] = ['waiting', 'applying', 'applied', 'failed', 'replan'];

function applySteps(host: SyncHost): StepItem[] {
  const done = host.step === 'applied';
  const ended = done || host.step === 'failed' || host.step === 'replan';
  const at = host.result?.reported_at ?? host.result?.received_at;
  const ran = host.progress?.steps ?? [];
  const steps: StepItem[] = [{ key: 'signed', label: 'Signed', state: 'done' }];
  if (host.progress) {
    steps.push({ key: 'checked', label: 'Checked', state: 'done' });
    ran.forEach((step, index) => {
      const last = index === ran.length - 1;
      steps.push({
        key: step.step,
        label: step.step === 'native' ? 'Native packages' : step.step,
        state: last && !ended ? 'running' : 'done',
        meta: formatClock(step.at),
      });
    });
    if (!ran.some((step) => step.step === 'mise')) {
      steps.push({ key: 'mise', label: 'mise', state: 'pending', meta: ended ? 'Not run' : undefined });
    }
  }
  steps.push({
    key: 'reported',
    label: 'Reported',
    state: done ? 'done' : ended ? 'failed' : 'pending',
    meta: ended && at ? formatClock(at) : undefined,
  });
  return steps;
}

function HostDetail({
  host,
  syncId,
  sign,
}: {
  host: SyncHost;
  syncId: string;
  sign: ReturnType<typeof useSign>;
}) {
  const retrying = sign.isPending ? sign.variables?.[0] : undefined;
  const failed = host.step === 'failed' || host.step === 'replan';
  const at = host.result?.received_at ?? host.result?.reported_at;
  const log = host.result?.log;
  const reason =
    host.status === 'disabled'
      ? `${host.name} is disabled. Enable it on its host page first.`
      : planState(host) !== 'changes'
        ? `${host.name} has no current plan with changes, so there is nothing to sign.`
        : null;
  const showPlan = (failed || host.step === 'waiting') && planState(host) === 'changes';
  const when = [host.os && osNames[host.os], at && formatClock(at)].filter(Boolean).join(', ');

  return (
    <section className="host-detail stack-sm" aria-label={`${host.name} detail`}>
      <div className="between host-detail-head">
        <div className="host-detail-title">
          <h2 className="host-detail-name">{host.name}</h2>
          {when && <p className="muted">{when}</p>}
        </div>
        <StatusBadge tone={stepTone(host.step)} pulse={host.step === 'applying'}>
          {stepLabel[host.step]}
        </StatusBadge>
      </div>
      {host.step === 'replan' && (
        <Alert variant="warning">
          <AlertContent>
            <AlertTitle>Plan changed, nothing ran</AlertTitle>
            <AlertDescription>Its plan changed before it applied. Retry signs the new plan below.</AlertDescription>
          </AlertContent>
        </Alert>
      )}
      {host.step === 'waiting' && (
        <p className="muted">
          {host.status === 'connected'
            ? 'A waiting host picks up the change on its next check-in, within 30 seconds.'
            : host.status === 'disabled'
              ? 'This host is disabled, so it does not apply the change. Enable it to continue.'
              : `This host is ${host.status === 'disconnected' ? 'offline' : 'not connected yet'}, so nothing happens yet. It applies the change on its first check-in after it connects.`}
        </p>
      )}
      {host.step === 'applying' &&
        (host.status === 'connected' ? (
          <p className="muted">
            Applying: {progressStepLabel[host.progress?.step ?? ''] ?? host.progress?.step}
            {host.progress && `, started ${formatClock(host.progress.started_at)}`}
          </p>
        ) : (
          <Alert variant="warning">
            <AlertContent>
              <AlertDescription>
                No report since {host.last_seen_at ? formatClock(host.last_seen_at) : 'it started'}. The agent may have
                stopped; its result arrives when it reports again.
              </AlertDescription>
            </AlertContent>
          </Alert>
        ))}
      {SIGNED.includes(host.step) && <StepList label={`${host.name} apply steps`} steps={applySteps(host)} />}
      {host.step === 'skipped' && (
        <p className="muted">Offline or no plan when the sync was signed, so nothing ran. It catches up when you sync it again.</p>
      )}
      {host.step === 'in_sync' && <p className="muted">Its plan has nothing to change.</p>}
      {showPlan && (
        <section className="stack-sm">
          <h3 className="t-caps">Plan</h3>
          <HostPlan host={host} />
        </section>
      )}
      {host.step === 'failed' && !log && (
        <p className="muted">
          The agent reported a failure without a log.
          {host.os === 'linux' && (
            <>
              {' '}
              Check <code>journalctl -u sewa-agent</code> on {host.name}.
            </>
          )}
        </p>
      )}
      {log && (
        <section className="stack-sm">
          <h3 className="t-caps">Log</h3>
          {log.startsWith('…') && <p className="muted">The controller keeps only the end of a long log.</p>}
          <LogView className="apply-log" aria-label={`${host.name} apply log`}>
            {logLines(log)}
          </LogView>
        </section>
      )}
      {sign.isError && sign.variables?.[0] === host.id && <PasskeyError error={sign.error} thing="sync" syncId={syncId} />}
      {failed && (
        <div className="row-wrap">
          <Button
            type="button"
            size="sm"
            className="btn-wrap"
            aria-busy={retrying === host.id}
            disabled={reason !== null || (sign.isPending && retrying !== host.id)}
            aria-describedby={`retry-${host.id}`}
            onClick={() => {
              if (!sign.isPending) sign.mutate([host.id]);
            }}
          >
            {retrying === host.id && <Spinner size="sm" />}
            Retry {host.name}
          </Button>
          <span id={`retry-${host.id}`} className="muted wrap-anywhere">
            {reason ?? 'Retry asks for a new signature that covers only this host.'}
          </span>
        </div>
      )}
    </section>
  );
}

function NothingToSign({ states }: { states: PlanState[] }) {
  const failed = states.filter((state) => state === 'failed').length;
  const offline = states.filter((state) => state === 'offline').length;
  if (states.every((state) => state === 'in_sync')) {
    return (
      <Alert variant="success">
        <AlertContent>
          <AlertTitle>Nothing to sync</AlertTitle>
          <AlertDescription>
            Every host you picked planned the desired state and has nothing to change.
          </AlertDescription>
        </AlertContent>
      </Alert>
    );
  }
  const parts = [
    failed && `${plural(failed, 'plan')} failed`,
    offline && `${plural(offline, 'host')} offline`,
  ].filter(Boolean);
  return (
    <Alert variant="warning">
      <AlertContent>
        <AlertTitle>Nothing can be signed</AlertTitle>
        <AlertDescription>
          No host has a plan to sign: {parts.join(', ')}. Fix the plans or bring the hosts online, then start a new
          sync.
        </AlertDescription>
      </AlertContent>
    </Alert>
  );
}

function Finished({ sync }: { sync: Sync }) {
  if (sync.status !== 'done') return null;
  const hosts = tally(sync);
  const parts = [
    hosts.applied.length && `${plural(hosts.applied.length, 'host')} applied`,
    hosts.failed.length && `${hosts.failed.length} failed`,
    hosts.replan.length && `${plural(hosts.replan.length, 'plan')} changed`,
    hosts.skipped.length && `${hosts.skipped.length} skipped`,
    hosts.inSync.length && `${hosts.inSync.length} already in sync`,
  ].filter(Boolean);
  const failed = hosts.failed.length + hosts.replan.length > 0;
  return (
    <Alert variant={failed ? 'error' : 'success'}>
      <AlertContent>
        <AlertTitle>
          {failed ? 'Sync finished with failures' : 'Sync finished'} at {formatClock(finishedAt(sync))}
        </AlertTitle>
        <AlertDescription>
          {parts.join(', ')}.{' '}
          {failed
            ? 'Open a failed host below to read its log, then retry it.'
            : hosts.skipped.length
              ? 'A skipped host catches up when you sync it again.'
              : 'The hosts match the desired state.'}
        </AlertDescription>
      </AlertContent>
    </Alert>
  );
}

function PickedHosts({ hosts }: { hosts: SyncHost[] }) {
  const [open, setOpen] = useState(false);
  const count = (keep: (host: SyncHost) => boolean) => hosts.filter(keep).length;
  const parts = [
    [count((host) => host.os === 'linux'), 'Linux'],
    [count((host) => host.os === 'macos'), 'macOS'],
    [count((host) => host.status === 'disconnected'), 'disconnected'],
  ]
    .filter(([n]) => n !== 0)
    .map(([n, label]) => `${n} ${label}`);
  return (
    <div className="stack-sm">
      <p>
        {plural(hosts.length, 'host')}
        {parts.length > 0 && `: ${parts.join(', ')}`}.{' '}
        <Button
          type="button"
          variant="ghost"
          className="btn-link"
          aria-expanded={open}
          onClick={() => setOpen(!open)}
        >
          {open ? 'Hide' : 'Show all'}
        </Button>
      </p>
      {open && <p className="muted">{hosts.map((host) => host.name).sort(byName).join(', ')}.</p>}
    </div>
  );
}
