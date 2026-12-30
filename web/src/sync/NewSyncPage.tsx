import {
  Button,
  Card,
  Form,
  FormActions,
  PageHeader,
  PageHeaderDescription,
  PageHeaderTitle,
  Skeleton,
  Spinner,
} from '@momoi-labs/kiso-react';
import { useQuery } from '@tanstack/react-query';
import { getRouteApi, Link } from '@tanstack/react-router';
import { type FormEvent, useState } from 'react';

import { hostsQuery, type ListedHost, syncEditsQuery } from '../api';
import { ErrorAlert } from '../components/ErrorAlert';
import { Notice } from '../components/Notice';
import { formatDateTime } from '../format';
import { byName } from './byPackage';
import { HostPicker } from './HostPicker';
import { describeEdit, plural } from './sync';
import { useStartSync } from './useStartSync';

const SHOWN_EDITS = 8;

const route = getRouteApi('/sync/new');

export function NewSyncPage() {
  return (
    <>
      <PageHeader>
        <PageHeaderTitle>New sync</PageHeaderTitle>
        <PageHeaderDescription>
          Pick the hosts to bring to the desired state. Nothing changes until you review the plans and sign them.
        </PageHeaderDescription>
      </PageHeader>
      <NewSync />
    </>
  );
}

function HostNotes({ away, excluded }: { away: ListedHost[]; excluded: ListedHost[] }) {
  if (away.length === 0 && excluded.length === 0) return null;
  return (
    <ul className="fact-list muted" aria-label="Hosts that may not sync">
      {away.length > 0 && (
        <li>
          {away.map((host) => host.name).join(', ')}: disconnected. sewa uses the last plan if it is current; otherwise
          the host is skipped when you sign.
        </li>
      )}
      {excluded.map((host) => (
        <li key={host.id}>
          <Link to="/hosts/$hostId" params={{ hostId: host.id }}>
            {host.name}
          </Link>{' '}
          cannot sync:{' '}
          {host.status === 'disabled'
            ? 'it is disabled. Enable it first.'
            : 'its agent has not enrolled. Run the install command first.'}
        </li>
      ))}
    </ul>
  );
}

function NewSync() {
  const { role } = route.useSearch();
  const navigate = route.useNavigate();
  const edits = useQuery(syncEditsQuery);
  const hosts = useQuery(hostsQuery);
  const start = useStartSync();
  const [picked, setPicked] = useState<Set<string> | null>(null);
  const [known, setKnown] = useState<Set<string> | null>(null);

  const all = [...(hosts.data ?? [])].sort((a, b) => byName(a.name, b.name));
  const inRole = (host: ListedHost) => !role || host.roles.some((one) => one.id === role);
  const canSync = (host: ListedHost) => host.enrolled_at !== null && host.status !== 'disabled';
  const enrolled = all.filter(canSync);
  if (hosts.data && known === null) {
    setKnown(new Set(enrolled.map((host) => host.id)));
    setPicked(new Set(enrolled.filter(inRole).map((host) => host.id)));
  }
  const chosen = picked ?? new Set<string>();
  const fresh = known ? enrolled.filter((host) => !known.has(host.id) && !chosen.has(host.id)) : [];
  const excluded = all.filter((host) => !canSync(host) && inRole(host));
  const away = enrolled.filter((host) => chosen.has(host.id) && host.status !== 'connected');

  const list = edits.data?.edits ?? [];
  const since = edits.data?.since;
  const chosenIds = enrolled.filter((host) => chosen.has(host.id)).map((host) => host.id);
  const count = chosenIds.length;

  function submit(event: FormEvent) {
    event.preventDefault();
    if (count > 0 && !start.isPending) start.mutate(chosenIds);
  }

  return (
    <Card className="form-page wide-form">
      <Form onSubmit={submit} noValidate>
        <div className="form-body">
          {edits.isError && <ErrorAlert error={edits.error} thing="edits" onRetry={() => void edits.refetch()} />}
          {start.isError && <ErrorAlert error={start.error} thing="sync" />}
          <ol className="form-steps">
            <li data-done>
              <p className="t-caps">Edits since the last sync</p>
              {edits.isPending ? (
                <Skeleton />
              ) : list.length === 0 ? (
                <p className="muted">
                  {since ? `No edits since the sync of ${formatDateTime(since)}.` : 'No edits yet.'} A sync still
                  brings back a host that drifted.
                </p>
              ) : (
                <ul className="stack-sm">
                  {list.slice(-SHOWN_EDITS).map((edit) => (
                    <li key={edit.id}>{describeEdit(edit)}</li>
                  ))}
                  {list.length > SHOWN_EDITS && (
                    <li className="muted">and {plural(list.length - SHOWN_EDITS, 'earlier edit')}</li>
                  )}
                </ul>
              )}
            </li>
            <li data-done={count > 0 || undefined}>
              <p className="t-caps">Hosts</p>
              {hosts.isPending ? (
                <Skeleton />
              ) : enrolled.length === 0 ? (
                <p className="muted">
                  No host is enrolled yet. <Link to="/">Add a host</Link> first.
                </p>
              ) : (
                <>
                  {fresh.length > 0 && (
                    <Notice title={`${plural(fresh.length, 'new host')} enrolled since you opened this page`}>
                      <span>
                        {fresh.map((host) => host.name).join(', ')} {fresh.length === 1 ? 'is' : 'are'} not selected.
                        Select {fresh.length === 1 ? 'it if you want it' : 'them if you want them'} in this sync.
                      </span>
                    </Notice>
                  )}
                  <HostPicker hosts={enrolled} chosen={chosen} onChange={setPicked} />
                  <HostNotes away={away} excluded={excluded} />
                </>
              )}
            </li>
          </ol>
        </div>
        <FormActions sticky message={`${count} of ${enrolled.length} hosts selected`}>
          <Button type="button" size="sm" onClick={() => void navigate({ to: '/sync' })}>
            Cancel
          </Button>
          <Button type="submit" size="sm" variant="primary" disabled={count === 0} aria-busy={start.isPending}>
            {start.isPending && <Spinner size="sm" />}
            Plan {plural(count, 'host')}
          </Button>
        </FormActions>
      </Form>
    </Card>
  );
}
