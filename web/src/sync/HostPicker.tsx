import {
  Button,
  Checkbox,
  Search,
  Table,
  TableBody,
  TableCell,
  TableFrame,
  TableHead,
  TableHeader,
  TableRow,
} from '@momoi-labs/kiso-react';
import { ArrowDown, ArrowUp, ArrowUpDown } from 'lucide-react';
import { useId, useState } from 'react';

import type { ListedHost } from '../api';
import { Unknown } from '../components/Unknown';
import { osNames } from '../format';
import { HostStatusBadge } from '../hosts/HostStatusBadge';
import { byName } from './byPackage';
import { plural } from './sync';

type Filters = { os: Set<string>; status: Set<string>; role: Set<string> };
const noFilters: Filters = { os: new Set(), status: new Set(), role: new Set() };

type Column = 'name' | 'os' | 'roles' | 'status';

const statuses = [
  ['connected', 'Connected'],
  ['disconnected', 'Disconnected'],
] as const;

const osOf = (host: ListedHost) => host.os ?? 'unknown';
const osLabels: Record<string, string> = { ...osNames, unknown: 'Unknown' };

const roleNames = (host: ListedHost) => host.roles.map((role) => role.name).join(', ');

const sortKeys: Record<Column, (host: ListedHost) => string> = {
  name: (host) => host.name,
  os: (host) => `${osLabels[osOf(host)]} ${host.name}`,
  roles: (host) => `${roleNames(host)} ${host.name}`,
  status: (host) => `${host.status === 'connected' ? '1' : '0'} ${host.name}`,
};

function matches(host: ListedHost, filters: Filters) {
  return (
    (filters.os.size === 0 || filters.os.has(osOf(host))) &&
    (filters.status.size === 0 || filters.status.has(host.status)) &&
    (filters.role.size === 0 || host.roles.some((role) => filters.role.has(role.id)))
  );
}

export function HostPicker({
  hosts,
  chosen,
  onChange,
}: {
  hosts: ListedHost[];
  chosen: Set<string>;
  onChange: (chosen: Set<string>) => void;
}) {
  const [query, setQuery] = useState('');
  const [filters, setFilters] = useState(noFilters);
  const [sort, setSort] = useState<{ column: Column; direction: 1 | -1 }>({ column: 'name', direction: 1 });

  const typed = query.trim().toLowerCase();
  const key = sortKeys[sort.column];
  const shown = hosts
    .filter((host) => matches(host, filters) && host.name.toLowerCase().includes(typed))
    .sort((a, b) => byName(key(a), key(b)) * sort.direction);
  const [reveal, setReveal] = useState(false);
  const selected = hosts.filter((host) => chosen.has(host.id));
  const hidden = selected.filter((host) => !shown.includes(host));
  const picked = shown.filter((host) => chosen.has(host.id)).length;
  const header: boolean | 'indeterminate' = picked === 0 ? false : picked === shown.length ? true : 'indeterminate';

  const roles = new Map<string, { name: string; count: number }>();
  for (const host of hosts)
    for (const role of host.roles) roles.set(role.id, { name: role.name, count: (roles.get(role.id)?.count ?? 0) + 1 });
  const groups: { key: keyof Filters; label: string; values: { value: string; label: string; count: number }[] }[] = [
    {
      key: 'os',
      label: 'OS',
      values: Object.entries(osLabels)
        .map(([value, label]) => ({ value, label, count: hosts.filter((host) => osOf(host) === value).length }))
        .filter((entry) => entry.count > 0),
    },
    {
      key: 'status',
      label: 'Status',
      values: statuses.map(([value, label]) => ({
        value,
        label,
        count: hosts.filter((host) => host.status === value).length,
      })),
    },
    {
      key: 'role',
      label: 'Role',
      values: [...roles]
        .map(([value, { name, count }]) => ({ value, label: name, count }))
        .sort((a, b) => byName(a.label, b.label)),
    },
  ];

  const toggleFilter = (group: keyof Filters, value: string, on: boolean) => {
    const next = new Set(filters[group]);
    if (on) next.add(value);
    else next.delete(value);
    setFilters({ ...filters, [group]: next });
  };
  const setShown = (on: boolean) => {
    const next = new Set(chosen);
    for (const host of shown) {
      if (on) next.add(host.id);
      else next.delete(host.id);
    }
    onChange(next);
  };
  const clearFilters = () => {
    setQuery('');
    setFilters(noFilters);
  };
  const sortBy = (column: Column) =>
    setSort(sort.column === column ? { column, direction: sort.direction === 1 ? -1 : 1 } : { column, direction: 1 });
  const heading = (column: Column, label: string) => {
    const on = sort.column === column;
    const Icon = !on ? ArrowUpDown : sort.direction === 1 ? ArrowUp : ArrowDown;
    return (
      <TableHead aria-sort={!on ? 'none' : sort.direction === 1 ? 'ascending' : 'descending'}>
        <Button type="button" variant="ghost" size="sm" className="sort-button" onClick={() => sortBy(column)}>
          {label}
          <Icon className="icon" aria-hidden="true" />
        </Button>
      </TableHead>
    );
  };
  const id = useId();

  return (
    <div className="stack-sm">
      <div className="host-picker">
        <div className="host-filters" role="group" aria-label="Filter hosts">
          {groups.map(
            (group) =>
              group.values.length > 0 && (
                <fieldset key={group.key} className="host-filter">
                  <legend className="t-caps">{group.label}</legend>
                  {group.values.map(({ value, label, count }) => (
                    <label key={value} className="host-filter-row">
                      <Checkbox
                        checked={filters[group.key].has(value)}
                        onCheckedChange={(checked) => toggleFilter(group.key, value, checked === true)}
                      />
                      <span>{label}</span>
                      <span className="muted mono">{count}</span>
                    </label>
                  ))}
                </fieldset>
              ),
          )}
        </div>
        <div className="stack-sm host-main">
          <Search
            aria-label="Filter hosts by name"
            placeholder="Filter by name"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
          />
          <div className="row-wrap">
            <Button
              type="button"
              size="sm"
              disabled={shown.length === 0 || picked === shown.length}
              onClick={() => setShown(true)}
            >
              Select shown ({shown.length})
            </Button>
            <Button type="button" size="sm" disabled={picked === 0} onClick={() => setShown(false)}>
              Clear shown
            </Button>
            <Button
              type="button"
              size="sm"
              variant="ghost"
              disabled={selected.length === 0}
              onClick={() => onChange(new Set())}
            >
              Clear all
            </Button>
            <span className="muted host-count" role="status">
              {selected.length} of {hosts.length} selected
            </span>
          </div>
          {hidden.length > 0 && (
            <div className="row-wrap" role="group" aria-label="Hidden selection">
              <span role="status">
                {plural(hidden.length, 'selected host')} hidden
                {reveal && <span className="mono wrap-anywhere">: {hidden.map((host) => host.name).join(', ')}</span>}
              </span>
              <Button type="button" size="sm" aria-expanded={reveal} onClick={() => setReveal(!reveal)}>
                {reveal ? 'Hide them' : 'Show them'}
              </Button>
              <Button type="button" size="sm" variant="ghost" onClick={clearFilters}>
                Clear filters
              </Button>
            </div>
          )}
          {shown.length === 0 ? (
            <p className="muted" role="status">
              No host matches the search and the filters.
            </p>
          ) : (
            <TableFrame className="host-table" data-shadow-style="none">
              <Table density="compact" aria-label="Hosts to sync">
                <TableHeader>
                  <TableRow>
                    <TableHead className="host-check">
                      <Checkbox
                        aria-label="Select the shown hosts"
                        checked={header}
                        onCheckedChange={() => setShown(header !== true)}
                      />
                    </TableHead>
                    {heading('name', 'Host')}
                    {heading('os', 'OS')}
                    {heading('roles', 'Roles')}
                    {heading('status', 'Status')}
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {shown.map((host) => (
                    <TableRow key={host.id} data-state={chosen.has(host.id) ? 'selected' : undefined}>
                      <TableCell className="host-check">
                        <Checkbox
                          id={`${id}-${host.id}`}
                          aria-label={host.name}
                          checked={chosen.has(host.id)}
                          onCheckedChange={(checked) => {
                            const next = new Set(chosen);
                            if (checked === true) next.add(host.id);
                            else next.delete(host.id);
                            onChange(next);
                          }}
                        />
                      </TableCell>
                      <TableCell className="mono host-name">
                        <label htmlFor={`${id}-${host.id}`}>{host.name}</label>
                      </TableCell>
                      <TableCell>{host.os ? osNames[host.os] : <Unknown reason="The agent reports the OS when it connects" />}</TableCell>
                      <TableCell>{host.roles.length ? roleNames(host) : <span className="muted">None</span>}</TableCell>
                      <TableCell>
                        <HostStatusBadge status={host.status} />
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </TableFrame>
          )}
        </div>
      </div>
    </div>
  );
}
