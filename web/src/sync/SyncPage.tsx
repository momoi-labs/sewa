import {
  Button,
  PageHeader,
  PageHeaderTitle,
  Skeleton,
  StatusBadge,
  StepBar,
  type StepState,
  Table,
  TableBody,
  TableCell,
  TableFrame,
  TableHead,
  TableHeader,
  TableRow,
} from '@momoi-labs/kiso-react';
import { useQuery } from '@tanstack/react-query';
import { Link } from '@tanstack/react-router';

import { type SyncEntry, type SyncHost, syncEditsQuery, syncQuery, syncsQuery } from '../api';
import { ErrorAlert } from '../components/ErrorAlert';
import { ListEmpty } from '../components/ListFilters';
import { formatDateTime } from '../format';
import { describeEdit, plural } from './sync';

export function SyncPage() {
  const syncs = useQuery(syncsQuery);
  return (
    <>
      <PageHeader
        actions={
          <Button size="sm" variant="primary" asChild>
            <Link to="/sync/new">New sync</Link>
          </Button>
        }
      >
        <PageHeaderTitle>Sync</PageHeaderTitle>
      </PageHeader>
      <PendingEdits />
      {syncs.isError && <ErrorAlert error={syncs.error} thing="sync" onRetry={() => void syncs.refetch()} />}
      {syncs.isPending && <Skeleton />}
      {syncs.data?.length === 0 && (
        <ListEmpty title="No syncs yet">
          Add a host and give it a role. Then start a sync to install what the role lists.
        </ListEmpty>
      )}
      {syncs.data && syncs.data.length > 0 && <RecentSyncs syncs={syncs.data} />}
    </>
  );
}

function PendingEdits() {
  const edits = useQuery(syncEditsQuery);
  if (edits.isError) return <ErrorAlert error={edits.error} thing="edits" onRetry={() => void edits.refetch()} />;
  const list = edits.data?.edits ?? [];
  const latest = list.at(-1);
  if (!latest) return null;
  return (
    <p className="muted">
      {plural(list.length, 'edit')} since the last sync, the latest: {describeEdit(latest)}
    </p>
  );
}

const statusNames = { planning: 'Planning', ready: 'Waiting for a signature', applying: 'Applying', done: 'Done' };

function RecentSyncs({ syncs }: { syncs: SyncEntry[] }) {
  return (
    <section className="stack-sm">
      <h2 className="t-caps">Recent syncs</h2>
      <TableFrame data-fill="false">
        <Table aria-label="Recent syncs">
          <TableHeader>
            <TableRow>
              <TableHead>Started</TableHead>
              <TableHead>By</TableHead>
              <TableHead>Hosts</TableHead>
              <TableHead>Status</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {syncs.map((sync) => (
              <TableRow key={sync.id}>
                <TableCell>
                  <Link to="/sync/$syncId" params={{ syncId: sync.id }}>
                    {formatDateTime(sync.created_at)}
                  </Link>
                </TableCell>
                <TableCell>{sync.created_by}</TableCell>
                <TableCell>{sync.host_count}</TableCell>
                <TableCell>
                  <SyncState sync={sync} />
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
        <div className="table-footer">{plural(syncs.length, 'sync')}</div>
      </TableFrame>
    </section>
  );
}

function stepState(host: SyncHost, applying: boolean): StepState {
  if (host.step === 'applied' || host.step === 'in_sync') return 'done';
  if (host.step === 'skipped') return 'skipped';
  if (host.step === 'applying') return 'running';
  if (host.step === 'failed' || host.step === 'replan') return 'failed';
  if (host.step === 'waiting') return applying ? 'running' : 'pending';
  return applying ? 'pending' : 'running';
}

function SyncState({ sync }: { sync: SyncEntry }) {
  const done = sync.status === 'done';
  const failures = done && sync.failed_count > 0;
  const detail = useQuery({ ...syncQuery(sync.id), enabled: !done });
  const badge = (
    <StatusBadge
      tone={failures ? 'danger' : done ? 'success' : 'neutral'}
      pulse={sync.status === 'planning' || sync.status === 'applying'}
    >
      {failures ? 'Done with failures' : statusNames[sync.status]}
    </StatusBadge>
  );
  const hosts = detail.data?.hosts;
  if (done || !hosts?.length) return badge;
  const applying = sync.status === 'applying';
  const steps = hosts.map((host) => ({ key: host.id, label: host.name, state: stepState(host, applying) }));
  const finished = steps.filter((step) => step.state !== 'pending' && step.state !== 'running').length;
  return (
    <div className="row sync-state">
      {badge}
      <StepBar label={`${statusNames[sync.status]}: ${finished} of ${hosts.length} hosts done`} steps={steps} />
      <span className="muted">
        {finished} of {hosts.length}
      </span>
    </div>
  );
}
