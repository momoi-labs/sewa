import {
  Alert,
  AlertContent,
  AlertDescription,
  AlertTitle,
  Button,
  CodeBlock,
  Dialog,
  DialogBody,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  Form,
  FormField,
  Spinner,
} from '@momoi-labs/kiso-react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { useNavigate } from '@tanstack/react-router';
import { type FormEvent, type MouseEvent, type RefObject, useEffect, useRef, useState } from 'react';

import { ApiFailure, type Created, createHost, hostsQuery } from '../api';
import { ErrorAlert } from '../components/ErrorAlert';
import { Notice } from '../components/Notice';
import { returnFocus } from '../components/returnFocus';
import { formatClock } from '../format';
import { AddPasskeyLink } from '../passkeys/AddPasskeyLink';
import { useMyPasskeys } from '../passkeys/useMyPasskeys';
import { HostStatusBadge } from './HostStatusBadge';

const NAME = /^[A-Za-z0-9._-]{1,63}$/;

type Props = { open: boolean; onOpenChange: (open: boolean) => void };

export function AddHostDialog({ open, onOpenChange }: Props) {
  const [busy, setBusy] = useState(false);
  const leaveRef = useRef<(() => boolean) | null>(null);
  return (
    <Dialog open={open} onOpenChange={(next) => (next || (!busy && (leaveRef.current?.() ?? true))) && onOpenChange(next)}>
      <DialogContent onCloseAutoFocus={returnFocus}>
        {open && <AddHostForm onBusy={setBusy} leaveRef={leaveRef} onClose={() => onOpenChange(false)} />}
      </DialogContent>
    </Dialog>
  );
}

type Leave = RefObject<(() => boolean) | null>;

function PasskeyPrerequisite() {
  const { ready, mine, all } = useMyPasskeys();
  if (!ready || mine.length > 0) return null;
  return all.length > 0 ? (
    <Notice tone="warning" title="Your login has no passkey" action={<AddPasskeyLink />}>
      <span>Only another admin has one here, so you cannot sign plans for this host until you add your own.</span>
    </Notice>
  ) : (
    <Notice tone="warning" title="This controller has no passkeys" action={<AddPasskeyLink />}>
      <span>
        The installer pins the passkeys that exist when it runs, so add one first or this host refuses every plan.
      </span>
    </Notice>
  );
}

function AddHostForm({ onBusy, onClose, leaveRef }: { onBusy: (busy: boolean) => void; onClose: () => void; leaveRef: Leave }) {
  const queryClient = useQueryClient();
  const [name, setName] = useState('');
  const [checked, setChecked] = useState(false);
  const [created, setCreated] = useState<Created | null>(null);
  const mutation = useMutation({
    mutationFn: () => createHost(name.trim()),
    onMutate: () => onBusy(true),
    onSettled: () => onBusy(false),
    onSuccess: async (result) => {
      setCreated(result);
      await queryClient.invalidateQueries({ queryKey: hostsQuery.queryKey });
    },
  });
  const code = mutation.error instanceof ApiFailure ? mutation.error.code : null;
  const nameError =
    checked && !name.trim()
      ? 'Enter a name.'
      : checked && !NAME.test(name.trim())
        ? 'Use up to 63 letters, digits, dots, dashes or underscores.'
        : code === 'name_taken'
          ? 'A host has this name. Choose another.'
          : undefined;

  function submit(event: FormEvent) {
    event.preventDefault();
    setChecked(true);
    if (mutation.isPending || !NAME.test(name.trim())) return;
    mutation.mutate();
  }

  if (created) return <InstallStep created={created} onClose={onClose} leaveRef={leaveRef} />;

  return (
    <Form onSubmit={submit} noValidate>
      <DialogHeader>
        <DialogTitle>Add a host</DialogTitle>
        <DialogDescription>sewa gives you a command to run on the host. It installs the agent, which reports the host's OS.</DialogDescription>
      </DialogHeader>
      <DialogBody className="stack">
        <PasskeyPrerequisite />
        {mutation.isError && code !== 'name_taken' && <ErrorAlert error={mutation.error} />}
        <FormField
          name="name"
          label="Name"
          placeholder="build-1"
          hint="Letters, digits, dots, dashes and underscores."
          autoComplete="off"
          autoFocus
          maxLength={63}
          value={name}
          onChange={(event) => {
            setName(event.target.value);
            if (mutation.isError) mutation.reset();
          }}
          error={nameError}
        />
      </DialogBody>
      <DialogFooter>
        <Button type="button" variant="ghost" disabled={mutation.isPending} onClick={onClose}>
          Cancel
        </Button>
        <Button type="submit" variant="primary" aria-busy={mutation.isPending}>
          {mutation.isPending && <Spinner size="sm" />}
          Add host
        </Button>
      </DialogFooter>
    </Form>
  );
}

type Copy = 'no' | 'yes' | 'failed';

function useCopied(text: string) {
  const [copy, setCopy] = useState<Copy>('no');
  useEffect(() => {
    const listen = (event: ClipboardEvent) => {
      const from = event.target;
      const copied = from instanceof HTMLTextAreaElement ? from.value : document.getSelection()?.toString();
      if (copied?.includes(text)) setCopy('yes');
    };
    document.addEventListener('copy', listen);
    return () => document.removeEventListener('copy', listen);
  }, [text]);
  const onButton = (event: MouseEvent) => {
    if (!(event.target as HTMLElement).closest('button') || !navigator.clipboard) return;
    navigator.clipboard.writeText(text).then(
      () => setCopy('yes'),
      () => setCopy((now) => (now === 'yes' ? now : 'failed')),
    );
  };
  return [copy, onButton] as const;
}

export function InstallStep({ created, onClose, leaveRef }: { created: Created; onClose: () => void; leaveRef: Leave }) {
  const navigate = useNavigate();
  const [copy, onButton] = useCopied(created.install_command);
  const [asked, setAsked] = useState<'close' | 'open' | null>(null);
  const copied = copy === 'yes';
  const asking = copied ? null : asked;
  const hosts = useQuery(hostsQuery);
  const host = hosts.data?.find((item) => item.id === created.host.id) ?? created.host;

  useEffect(() => {
    leaveRef.current = () => {
      if (!copied) setAsked('close');
      return copied;
    };
    return () => {
      leaveRef.current = null;
    };
  }, [leaveRef, copied]);

  const finish = (then: 'close' | 'open') => {
    onClose();
    if (then === 'open') void navigate({ to: '/hosts/$hostId', params: { hostId: created.host.id } });
  };
  const ask = (then: 'close' | 'open') => (copied ? finish(then) : setAsked(then));

  return (
    <>
      <DialogHeader>
        <DialogTitle>Install the agent on {host.name}</DialogTitle>
        <DialogDescription>Run this command on {host.name} in a terminal. It needs sudo.</DialogDescription>
      </DialogHeader>
      <DialogBody className="stack">
        <Alert variant="warning">
          <AlertContent>
            <AlertTitle>The command shows only once</AlertTitle>
            <AlertDescription>
              Its token works once and is valid for 1 hour, until {formatClock(created.token_expires_at)}. Copy it now.
            </AlertDescription>
          </AlertContent>
        </Alert>
        <div onClickCapture={onButton}>
          <CodeBlock terminal code={created.install_command} copy="command" />
        </div>
        {copy !== 'no' && (
          <p role="status" className={copied ? 'muted' : 'text-danger'}>
            {copied
              ? 'Copied. You can close this now.'
              : 'The browser blocked the copy. Select the command and copy it by hand.'}
          </p>
        )}
        <p className="row-wrap" role="status">
          <HostStatusBadge status={host.status} />
          <span className="muted">
            {host.status === 'waiting'
              ? 'This updates when the agent enrolls.'
              : `The agent on ${host.name} answered.`}
          </span>
        </p>
        {asking && (
          <Alert variant="warning" role="alert">
            <AlertContent>
              <AlertTitle>Close without copying the command?</AlertTitle>
              <AlertDescription>
                sewa cannot show this command again. If you lose it, Disable {host.name} and Enable it to get a new one.
              </AlertDescription>
            </AlertContent>
          </Alert>
        )}
      </DialogBody>
      <DialogFooter>
        {asking ? (
          <>
            <Button variant="ghost" autoFocus onClick={() => setAsked(null)}>
              Keep open
            </Button>
            <Button variant="destructive" onClick={() => finish(asking)}>
              Close anyway
            </Button>
          </>
        ) : (
          <>
            <Button variant="ghost" className="btn-wrap" onClick={() => ask('open')}>
              Open {host.name}
            </Button>
            <Button variant="primary" onClick={() => ask('close')}>
              Done
            </Button>
          </>
        )}
      </DialogFooter>
    </>
  );
}
