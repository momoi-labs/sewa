import { Button } from '@momoi-labs/kiso-react';
import { Link } from '@tanstack/react-router';

import { Notice } from '../components/Notice';
import { useMyPasskeys } from './useMyPasskeys';

export function PendingSyncNotice({ syncId }: { syncId: string }) {
  const { mine } = useMyPasskeys();
  return (
    <Notice
      title="A sync is waiting for your signature"
      action={
        <Button size="sm" variant={mine.length > 0 ? 'primary' : undefined} asChild>
          <Link to="/sync/$syncId" params={{ syncId }}>
            Return to pending sync
          </Link>
        </Button>
      }
    >
      <span>
        {mine.length > 0
          ? 'Pin your passkey on each host, then go back and sign.'
          : 'Add a passkey and pin it on each host, then go back and sign.'}
      </span>
    </Notice>
  );
}

export function MissingPasskeyNotice() {
  const { ready, mine, all } = useMyPasskeys();
  if (!ready || mine.length > 0) return null;
  return (
    <Notice tone="warning" title="Your login has no passkey">
      <span>
        {all.length > 0 ? 'Only another admin has one here. Add your own to sign plans.' : 'Add one to sign plans.'}
      </span>
    </Notice>
  );
}
