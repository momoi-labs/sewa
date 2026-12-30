import { useBlocker } from '@tanstack/react-router';

import { ConfirmDialog } from './ConfirmDialog';

export function LeaveGuard({ when, what }: { when: boolean; what: string }) {
  const blocker = useBlocker({
    shouldBlockFn: ({ current, next }) => when && current.pathname !== next.pathname,
    enableBeforeUnload: () => when,
    withResolver: true,
  });
  return (
    <ConfirmDialog
      open={blocker.status === 'blocked'}
      onClose={() => blocker.reset?.()}
      title="Leave without saving?"
      description={`Your edits to ${what} are not saved. Leaving this page drops them.`}
      action="Leave and drop edits"
      cancel="Keep editing"
      onConfirm={() => blocker.proceed?.()}
    />
  );
}
