import {
  Button,
  Dialog,
  DialogContent,
  Lifecycle,
  Spinner,
  useToast,
} from '@momoi-labs/kiso-react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { useNavigate } from '@tanstack/react-router';
import { type ReactNode, useRef, useState } from 'react';

import { type Created, deleteHost, disableHost, enableHost, type Host } from '../api';
import { ConfirmDialog } from '../components/ConfirmDialog';
import { ErrorAlert } from '../components/ErrorAlert';
import { returnFocus } from '../components/returnFocus';
import { InstallStep } from './AddHostDialog';
import { HostStatusBadge } from './HostStatusBadge';

export function HostActions({ host, children }: { host: Host; children: ReactNode }) {
  const queryClient = useQueryClient();
  const toast = useToast();
  const navigate = useNavigate();
  const [deleting, setDeleting] = useState(false);
  const [disabling, setDisabling] = useState(false);
  const leaveRef = useRef<(() => boolean) | null>(null);
  const [created, setCreated] = useState<Created | null>(null);
  const refresh = () => queryClient.invalidateQueries({ queryKey: ['hosts'] });

  const disable = useMutation({
    mutationFn: () => disableHost(host.id),
    onSuccess: async () => {
      setDisabling(false);
      await refresh();
      toast('success', `${host.name} disabled`, 'Its credentials are revoked. Its history stays.');
    },
  });
  const enable = useMutation({
    mutationFn: () => enableHost(host.id),
    onSuccess: async (result) => {
      setCreated(result);
      await refresh();
    },
  });
  const remove = useMutation({
    mutationFn: () => deleteHost(host.id),
    onSuccess: async () => {
      setDeleting(false);
      await navigate({ to: '/' });
      queryClient.removeQueries({ queryKey: ['hosts', host.id] });
      await refresh();
      toast('success', `${host.name} deleted`);
    },
  });

  return (
    <>
      <div className="between">
        {children}
        <Lifecycle
          status={<HostStatusBadge status={host.status} />}
          actionsLabel="Host actions"
          actions={
            <>
              {host.status === 'disabled' ? (
                <Button size="sm" aria-busy={enable.isPending} onClick={() => enable.mutate()}>
                  {enable.isPending && <Spinner size="sm" />}
                  Enable
                </Button>
              ) : (
                <Button
                  size="sm"
                  onClick={() => {
                    disable.reset();
                    setDisabling(true);
                  }}
                >
                  Disable
                </Button>
              )}
              <Button
                size="sm"
                variant="ghost"
                className="btn-danger-ghost"
                onClick={() => {
                  remove.reset();
                  setDeleting(true);
                }}
              >
                Delete host
              </Button>
            </>
          }
        />
      </div>
      {enable.isError && <ErrorAlert error={enable.error} />}
      <Dialog
        open={created !== null}
        onOpenChange={(open) => !open && (leaveRef.current?.() ?? true) && setCreated(null)}
      >
        <DialogContent onCloseAutoFocus={returnFocus}>
          {created && <InstallStep created={created} leaveRef={leaveRef} onClose={() => setCreated(null)} />}
        </DialogContent>
      </Dialog>
      <ConfirmDialog
        open={disabling}
        onClose={() => setDisabling(false)}
        title={`Disable ${host.name}?`}
        description="This revokes the agent credentials and unused install tokens, skips this host in unsigned syncs, and marks waiting or applying syncs failed, even if a running apply finishes on the host. The history stays, and Enable gives you a new install command."
        action="Disable host"
        variant="destructive"
        busy={disable.isPending}
        onConfirm={() => disable.mutate()}
      >
        {disable.isError && <ErrorAlert error={disable.error} />}
      </ConfirmDialog>
      <ConfirmDialog
        open={deleting}
        onClose={() => setDeleting(false)}
        title={`Delete ${host.name}?`}
        description="This removes the host with its events, inventory, roles, plans and tokens. A sync that covers only this host goes too. This cannot be undone. Disable the host instead to keep its history."
        action="Delete host"
        variant="destructive"
        busy={remove.isPending}
        onConfirm={() => remove.mutate()}
      >
        {remove.isError && <ErrorAlert error={remove.error} />}
      </ConfirmDialog>
    </>
  );
}
