import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
  Spinner,
} from '@momoi-labs/kiso-react';
import type { ReactNode } from 'react';

import { returnFocus } from './returnFocus';

type Props = {
  open: boolean;
  onClose: () => void;
  title: string;
  description: ReactNode;
  action: string;
  cancel?: string;
  variant?: 'primary' | 'destructive';
  busy?: boolean;
  onConfirm: () => void;
  children?: ReactNode;
};

export function ConfirmDialog({
  open,
  onClose,
  title,
  description,
  action,
  cancel = 'Cancel',
  variant = 'primary',
  busy = false,
  onConfirm,
  children,
}: Props) {
  return (
    <AlertDialog open={open} onOpenChange={(next) => !next && !busy && onClose()}>
      <AlertDialogContent onCloseAutoFocus={returnFocus}>
        <AlertDialogHeader>
          <AlertDialogTitle>{title}</AlertDialogTitle>
          <AlertDialogDescription>{description}</AlertDialogDescription>
        </AlertDialogHeader>
        {children && <div className="stack-sm confirm-body">{children}</div>}
        <AlertDialogFooter>
          <AlertDialogCancel disabled={busy}>{cancel}</AlertDialogCancel>
          <AlertDialogAction
            variant={variant}
            aria-busy={busy}
            onClick={(event) => {
              event.preventDefault();
              if (!busy) onConfirm();
            }}
          >
            {busy && <Spinner size="sm" />}
            {action}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  );
}
