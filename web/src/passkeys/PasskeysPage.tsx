import {
  Button,
  PageHeader,
  PageHeaderTitle,
  Table,
  TableBody,
  TableCell,
  TableFrame,
  TableHead,
  TableHeader,
  TableRow,
} from '@momoi-labs/kiso-react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { getRouteApi } from '@tanstack/react-router';
import { Plus } from 'lucide-react';
import { useState } from 'react';

import { type Passkey, passkeysQuery, revokePasskey } from '../api';
import { ConfirmDialog } from '../components/ConfirmDialog';
import { ErrorAlert } from '../components/ErrorAlert';
import { countOf, ListEmpty, ListFilters, NoMatchRow } from '../components/ListFilters';
import { SkeletonRows } from '../components/SkeletonRows';
import { formatDateTime } from '../format';
import { AddPasskeyDialog } from './AddPasskeyDialog';
import { MissingPasskeyNotice, PendingSyncNotice } from './PasskeyGuide';
import { PinGuide } from './PinGuide';
import { useMyPasskeys } from './useMyPasskeys';

const route = getRouteApi('/passkeys');
const COLUMNS = 4;

export function PasskeysPage() {
  const passkeys = useQuery(passkeysQuery);
  const [adding, setAdding] = useState(false);
  const { returnTo } = route.useSearch();
  const queryClient = useQueryClient();
  const [revoking, setRevoking] = useState<Passkey | null>(null);
  const revoke = useMutation({
    mutationFn: (id: string) => revokePasskey(id),
    onSuccess: async () => {
      await queryClient.invalidateQueries({ queryKey: passkeysQuery.queryKey });
      setRevoking(null);
    },
  });
  const { login } = useMyPasskeys();
  const lastOne = passkeys.data?.length === 1;
  const [query, setQuery] = useState('');
  const typed = query.trim().toLowerCase();
  const shown = (passkeys.data ?? []).filter((passkey) => `${passkey.name} ${passkey.login}`.toLowerCase().includes(typed));
  const add = (
    <Button size="sm" variant="primary" onClick={() => setAdding(true)}>
      <Plus className="icon" aria-hidden="true" />
      Add a passkey
    </Button>
  );

  return (
    <>
      <PageHeader actions={add}>
        <PageHeaderTitle>Passkeys</PageHeaderTitle>
      </PageHeader>
      {returnTo && <PendingSyncNotice syncId={returnTo.replace('/sync/', '')} />}
      <MissingPasskeyNotice />
      {passkeys.isError && <ErrorAlert error={passkeys.error} onRetry={() => void passkeys.refetch()} />}
      {passkeys.isSuccess && passkeys.data.length === 0 ? (
        <ListEmpty title="No passkeys yet">Agents apply nothing until they trust a passkey.</ListEmpty>
      ) : (
        !(passkeys.isError && !passkeys.data) && (
          <>
            <ListFilters
              thing="passkeys"
              query={query}
              onQuery={setQuery}
              filtering={typed !== ''}
              onClear={() => setQuery('')}
            />
          <TableFrame data-fill="false">
            <Table aria-label="Passkeys" aria-busy={passkeys.isFetching && !passkeys.data}>
              <TableHeader>
                <TableRow>
                  <TableHead className="col-tight">Name</TableHead>
                  <TableHead>Login</TableHead>
                  <TableHead>Added</TableHead>
                  <TableHead aria-label="Actions" />
                </TableRow>
              </TableHeader>
              <TableBody>
                {passkeys.isPending ? (
                  <SkeletonRows columns={COLUMNS} />
                ) : shown.length === 0 ? (
                  <NoMatchRow thing="passkeys" columns={COLUMNS} />
                ) : (
                  shown.map((passkey) => (
                    <TableRow key={passkey.id}>
                      <TableCell className="col-tight">{passkey.name}</TableCell>
                      <TableCell className="mono">
                        {passkey.login}
                        {passkey.login === login && <span className="muted"> (you)</span>}
                      </TableCell>
                      <TableCell>
                        <time dateTime={passkey.created_at}>{formatDateTime(passkey.created_at)}</time>
                      </TableCell>
                      <TableCell className="cell-actions">
                        <Button
                          size="sm"
                          variant="ghost"
                          className="btn-danger-ghost"
                          aria-label={`Revoke ${passkey.name}`}
                          onClick={() => {
                            revoke.reset();
                            setRevoking(passkey);
                          }}
                        >
                          Revoke
                        </Button>
                      </TableCell>
                    </TableRow>
                  ))
                )}
              </TableBody>
            </Table>
            {passkeys.data && (
              <div className="table-footer">{countOf(shown.length, passkeys.data.length, 'passkeys')}</div>
            )}
          </TableFrame>
          </>
        )
      )}
      <PinGuide />
      <ConfirmDialog
        open={revoking !== null}
        onClose={() => setRevoking(null)}
        title={`Revoke ${revoking?.name ?? 'this passkey'}?`}
        description={
          <>
            Revoking stops new approvals and removes this key from <code>/approvers</code>. Hosts keep trusting it until
            you run <code>sewa-agent pin --from-controller</code> on each.
          </>
        }
        action="Revoke passkey"
        variant="destructive"
        busy={revoke.isPending}
        onConfirm={() => revoking && revoke.mutate(revoking.id)}
      >
        {lastOne && (
          <p className="text-danger">This is the last active passkey. Nobody can sign plans until someone adds one.</p>
        )}
        {revoke.isError && <ErrorAlert error={revoke.error} thing="passkey" />}
      </ConfirmDialog>
      <AddPasskeyDialog open={adding} onOpenChange={setAdding} />
    </>
  );
}
