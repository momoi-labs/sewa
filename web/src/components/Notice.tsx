import { Alert, AlertContent, AlertTitle } from '@momoi-labs/kiso-react';
import type { ReactNode } from 'react';

type Props = {
  tone?: 'info' | 'warning' | 'error';
  title: string;
  action?: ReactNode;
  children: ReactNode;
};

export function Notice({ tone = 'info', title, action, children }: Props) {
  return (
    <Alert variant={tone}>
      <AlertContent>
        <AlertTitle>{title}</AlertTitle>
        <div className="alert-body stack-xs">{children}</div>
        {action && <div className="row-wrap notice-actions">{action}</div>}
      </AlertContent>
    </Alert>
  );
}
