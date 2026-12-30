import { Alert, AlertContent, AlertDescription, AlertTitle } from '@momoi-labs/kiso-react';

import { ApiFailure } from '../api';
import { AddPasskeyLink } from '../passkeys/AddPasskeyLink';
import { PasskeyFailure } from '../webauthn';
import { ErrorAlert } from './ErrorAlert';
import { Notice } from './Notice';

const messages: Record<string, { title: string; body: string }> = {
  unsupported: {
    title: 'This browser cannot use passkeys here',
    body: 'Passkeys need HTTPS or localhost and a browser that supports them. Open the web app at its HTTPS address.',
  },
  no_algorithm: {
    title: 'This authenticator cannot create a passkey that agents check',
    body: 'Use one that offers ML-DSA-65, ML-DSA-87, ML-DSA-44, ES384, or RS256, such as 1Password 8.12.48 or later. Older ES256 passkeys still sign, but you cannot add new ones.',
  },
  cancelled: {
    title: 'The passkey prompt closed',
    body: 'The browser got no answer from an authenticator. Try again and confirm on the device.',
  },
  exists: {
    title: 'This authenticator has a passkey already',
    body: 'Use another authenticator to add a second passkey.',
  },
  failed: {
    title: 'The passkey did not work',
    body: 'The browser reported an error. Try again, or use another authenticator.',
  },
};

type Props = { error: unknown; thing?: string; syncId?: string };

export function PasskeyError({ error, thing, syncId }: Props) {
  if (error instanceof ApiFailure && error.code === 'no_passkey') {
    return (
      <Notice tone="warning" title="You have no passkey" action={<AddPasskeyLink syncId={syncId} />}>
        <span>Nothing was signed. Add a passkey and pin it on each host, then come back to this sync.</span>
      </Notice>
    );
  }
  if (!(error instanceof PasskeyFailure)) return <ErrorAlert error={error} thing={thing} />;
  const message = messages[error.reason] ?? messages.failed!;
  return (
    <Alert variant={error.reason === 'cancelled' ? 'warning' : 'error'}>
      <AlertContent>
        <AlertTitle>{message.title}</AlertTitle>
        <AlertDescription>{message.body}</AlertDescription>
      </AlertContent>
    </Alert>
  );
}
