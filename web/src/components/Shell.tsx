import {
  type ApplicationShellGroup,
  type ConsoleCrumb,
  ConsoleShell,
  useToast,
} from '@momoi-labs/kiso-react';
import { useQuery } from '@tanstack/react-query';
import { Link, Outlet, useNavigate, useRouterState } from '@tanstack/react-router';
import { KeyRound, Layers, RefreshCw, Server } from 'lucide-react';
import { type MouseEvent, useState } from 'react';

import { hostQuery, instanceQuery, roleQuery, syncQuery } from '../api';
import { formatDateTime } from '../format';
import { BrandSymbol, Lockup } from './Logo';
import { useHeadingFocus } from './useHeadingFocus';
import { applyTheme, savedTheme, type Theme } from './theme';

const AREAS: Record<string, { label: string; to: string }> = {
  hosts: { label: 'Hosts', to: '/' },
  roles: { label: 'Roles', to: '/roles' },
  sync: { label: 'Sync', to: '/sync' },
  passkeys: { label: 'Passkeys', to: '/passkeys' },
};

function useBreadcrumb(site: string): ConsoleCrumb[] {
  const navigate = useNavigate();
  const pathname = useRouterState({
    select: (state) => state.location.pathname,
  });
  const [first, id] = pathname.split('/').filter(Boolean);
  const area = AREAS[first ?? 'hosts'];
  const detail = first === 'hosts' || first === 'roles' || first === 'sync' ? id : undefined;
  const host = useQuery({
    ...hostQuery(id ?? ''),
    enabled: first === 'hosts' && !!id,
    throwOnError: false,
  });
  const role = useQuery({
    ...roleQuery(id ?? ''),
    enabled: first === 'roles' && !!id && id !== 'new',
    throwOnError: false,
  });
  const run = useQuery({
    ...syncQuery(id ?? ''),
    enabled: first === 'sync' && !!id && id !== 'new',
    throwOnError: false,
  });

  const go = (to: string) => (event: MouseEvent<HTMLAnchorElement>) => {
    if (event.button !== 0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    event.preventDefault();
    void navigate({ to });
  };

  if (!area) return [{ label: site, href: '/', onClick: go('/') }];

  const name =
    first === 'hosts'
      ? host.data?.name
      : first === 'roles'
        ? id === 'new'
          ? 'New role'
          : role.data?.name
        : id === 'new'
          ? 'New sync'
          : run.data && formatDateTime(run.data.created_at);

  const root: ConsoleCrumb = { label: site, href: '/', onClick: go('/') };
  if (!detail) return [root, { label: area.label }];
  return [root, { label: area.label, href: area.to, onClick: go(area.to) }, { label: name ?? '…' }];
}

export function Shell() {
  const navigate = useNavigate();
  const toast = useToast();
  const pathname = useRouterState({ select: (state) => state.location.pathname });
  useHeadingFocus(useRouterState({ select: (state) => state.resolvedLocation?.pathname }));
  const [theme, setTheme] = useState<Theme>(savedTheme);
  const site = window.location.host;
  const instance = useQuery(instanceQuery);
  const breadcrumb = useBreadcrumb(site);

  const navigation: ApplicationShellGroup[] = [
    {
      destinations: [
        {
          href: '/',
          label: 'Hosts',
          leading: <Server className="icon" aria-hidden="true" />,
          active: pathname === '/' || pathname.startsWith('/hosts/'),
          onClick: () => void navigate({ to: '/' }),
        },
        {
          href: '/roles',
          label: 'Roles',
          leading: <Layers className="icon" aria-hidden="true" />,
          active: pathname.startsWith('/roles'),
          onClick: () => void navigate({ to: '/roles' }),
        },
        {
          href: '/sync',
          label: 'Sync',
          leading: <RefreshCw className="icon" aria-hidden="true" />,
          active: pathname.startsWith('/sync'),
          onClick: () => void navigate({ to: '/sync' }),
        },
        {
          href: '/passkeys',
          label: 'Passkeys',
          leading: <KeyRound className="icon" aria-hidden="true" />,
          active: pathname.startsWith('/passkeys'),
          onClick: () => void navigate({ to: '/passkeys' }),
        },
      ],
    },
  ];

  return (
    <ConsoleShell
      brandMark={<BrandSymbol />}
      brand={
        <Link to="/" className="console-brand" aria-label="sewa, home">
          <Lockup />
        </Link>
      }
      navigation={navigation}
      navigationLabel="Main"
      breadcrumb={breadcrumb}
      status={instance.data ? <span className="muted mono">v{instance.data.version}</span> : undefined}
      account={{
        identity: instance.data?.login ?? site,
        theme,
        onThemeChange: (next) => {
          const chosen = next as Theme;
          setTheme(chosen);
          applyTheme(chosen);
        },
        onSignOut: () => {
          toast(
            'neutral',
            'Your session is your Tailscale login',
            'Disconnect this device from the tailnet to sign out.',
          );
        },
      }}
    >
      <Outlet />
    </ConsoleShell>
  );
}
