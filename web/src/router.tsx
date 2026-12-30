import type { QueryClient } from '@tanstack/react-query';
import { useQueryErrorResetBoundary } from '@tanstack/react-query';
import {
  createRootRouteWithContext,
  createRoute,
  createRouter,
  type ErrorComponentProps,
  type RouterHistory,
} from '@tanstack/react-router';

import { ErrorPage } from './components/ErrorPage';
import { NotFound } from './components/NotFound';
import { Shell } from './components/Shell';
import { HostPage } from './hosts/HostPage';
import { HostsPage } from './hosts/HostsPage';
import { NewRolePage } from './desired/NewRolePage';
import { RolePage } from './desired/RolePage';
import { RolesPage } from './desired/RolesPage';
import { PasskeysPage } from './passkeys/PasskeysPage';
import { NewSyncPage } from './sync/NewSyncPage';
import { SyncPage } from './sync/SyncPage';
import { SyncRunPage } from './sync/SyncRunPage';

function RootError({ error, reset }: ErrorComponentProps) {
  const queryReset = useQueryErrorResetBoundary();
  return (
    <ErrorPage
      error={error}
      onRetry={() => {
        queryReset.reset();
        reset();
      }}
    />
  );
}

const rootRoute = createRootRouteWithContext<{ queryClient: QueryClient }>()({
  component: Shell,
  errorComponent: RootError,
  notFoundComponent: NotFound,
});

const hostsRoute = createRoute({ getParentRoute: () => rootRoute, path: '/', component: HostsPage });

const hostRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/hosts/$hostId',
  component: HostPage,
});

const rolesRoute = createRoute({ getParentRoute: () => rootRoute, path: '/roles', component: RolesPage });

const newRoleRoute = createRoute({ getParentRoute: () => rootRoute, path: '/roles/new', component: NewRolePage });

const roleRoute = createRoute({ getParentRoute: () => rootRoute, path: '/roles/$roleId', component: RolePage });

const syncRoute = createRoute({ getParentRoute: () => rootRoute, path: '/sync', component: SyncPage });

const newSyncRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/sync/new',
  component: NewSyncPage,
  validateSearch: (search: Record<string, unknown>): { role?: string } =>
    typeof search.role === 'string' ? { role: search.role } : {},
});

const syncRunRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/sync/$syncId',
  component: SyncRunPage,
});

const PENDING_SYNC = /^\/sync\/[\w-]+$/;

const passkeysRoute = createRoute({
  getParentRoute: () => rootRoute,
  path: '/passkeys',
  component: PasskeysPage,
  validateSearch: (search: Record<string, unknown>): { returnTo?: string } =>
    typeof search.returnTo === 'string' && PENDING_SYNC.test(search.returnTo) ? { returnTo: search.returnTo } : {},
});

const routeTree = rootRoute.addChildren([
  hostsRoute,
  hostRoute,
  rolesRoute,
  newRoleRoute,
  roleRoute,
  syncRoute,
  newSyncRoute,
  syncRunRoute,
  passkeysRoute,
]);

export function createAppRouter(queryClient: QueryClient, history?: RouterHistory) {
  return createRouter({ routeTree, context: { queryClient }, history });
}

declare module '@tanstack/react-router' {
  interface Register {
    router: ReturnType<typeof createAppRouter>;
  }
}
