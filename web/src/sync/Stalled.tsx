import { Button, Spinner } from '@momoi-labs/kiso-react';
import { useEffect, useState } from 'react';

import { Notice } from '../components/Notice';

export function Stalled({ updatedAt, busy, onRefresh }: { updatedAt: number; busy: boolean; onRefresh: () => void }) {
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const timer = setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(timer);
  }, []);
  const seconds = Math.max(0, Math.round((now - updatedAt) / 1000));
  return (
    <Notice
      tone="warning"
      title="Live updates stopped"
      action={
        <Button type="button" size="sm" aria-busy={busy} onClick={onRefresh}>
          {busy && <Spinner size="sm" />}
          Refresh now
        </Button>
      }
    >
      <span>
        This state is <span aria-live="off">{seconds < 60 ? `${seconds} s` : `${Math.floor(seconds / 60)} min`}</span>{' '}
        old. Agents keep applying signed plans.
      </span>
    </Notice>
  );
}
