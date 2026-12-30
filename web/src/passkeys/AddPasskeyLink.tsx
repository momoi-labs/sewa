import { Button } from '@momoi-labs/kiso-react';
import { Link } from '@tanstack/react-router';

export function AddPasskeyLink({ syncId }: { syncId?: string }) {
  return (
    <Button size="sm" asChild>
      <Link to="/passkeys" search={syncId ? { returnTo: `/sync/${syncId}` } : {}}>
        Add a passkey
      </Link>
    </Button>
  );
}
