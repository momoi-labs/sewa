# Kiso in sewa

The web app follows Kiso. This file records only what Kiso leaves to the
product. The rules live in the installed contracts. If this file and a
contract disagree, the contract wins and this file has a bug.

## Contracts

- Package: `@momoi-labs/kiso-react` 0.44.1 and `@momoi-labs/kiso` 1.23.1 in
  `web/`.
- Contracts: `web/node_modules/@momoi-labs/kiso/kiso/`. Start at `AGENTS.md`.

## Paths

| What | Where |
| --- | --- |
| Screens | `web/src/hosts/`, `web/src/desired/`, `web/src/sync/`, `web/src/passkeys/` |
| Product components | `web/src/components/`, `web/src/hosts/`, `web/src/desired/`, `web/src/sync/`, `web/src/passkeys/` |
| Product CSS | `web/src/product.css`: only what Kiso leaves to the product: a LogView height, the logo and its inset, the opaque topbar, the numbered form steps, the edge-to-edge EmptyState in a list Card, the roles list on a host's desired state, the full-width new sync form, the host picker layout, the role item tables (the full-width role form and the phone cards, see Exceptions), the sync plan tables, the wrapping step row, the signing scope, the summary and pin command cards, the sticky actions and toast offsets, and the sync run's tab row, tally, status filter, host list, detail and activity feed. `web/src/components/ErrorPage.css` sizes the error illustration. |

## Product components

| Component | Use |
| --- | --- |
| `Shell` | Kiso's `ConsoleShell` (collapsible sidebar, header toggle, `BottomNav` below 700 px, header breadcrumb, the version alone in the topbar, and an account popover with the Tailscale login and the theme selector) with the Hosts, Roles, Sync and Passkeys destinations. Its brand is the sewa lockup and its `brandMark` is the cat symbol. A route change moves focus to the page's `h1` (`useHeadingFocus`). The breadcrumb starts at `location.host`, then the list page and record name (shared with each page's query cache). Sign out shows a toast explaining that authentication follows Tailscale. |
| `BrandSymbol`, `Lockup` | The sewa cat in the shell's brand: the symbol in the rail and the phone header, the lockup in the open sidebar and the drawer. Each renders the light and the dark drawing, and CSS shows the one for the theme. The files are in `web/src/brand/`, copies of `docs/brand/`. |
| `HostStatusBadge` | A host's status: waiting, connected, disconnected, or disabled. No dot pulses. |
| `ListFilters` | The `.list-filters` row above a list's TableFrame: a Search first, then the list's own filters (a Status Select on Hosts), then "Clear filters" while a filter is on. It shows even with a few rows. `NoMatchRow` is the row "No things match your filters.", `countOf` the footer "N of M things", and `ListEmpty` the empty list: a Card with only an EmptyState and no button. |
| `ErrorAlert` | An API failure, with what happened and what to do. |
| `Notice` | A page or form notice: a Kiso `Alert` with a tone, a title, body lines and one optional action. |
| `ConfirmDialog` | The one AlertDialog for a confirmation: a title, one or two sentences, Cancel and the named action. It stays open while the action runs and shows its error. Focus returns to the control that opened it (`returnFocus`). |
| `LeaveGuard` | Asks before a draft with unsaved edits is lost: a `ConfirmDialog` inside the app, and the browser's own prompt when the tab closes. Saving clears the draft before the page moves on. |
| `AffectedHosts` | The hosts a role change reaches, as links or chips. |
| `ErrorPage` | The screen when a page's data fails to load with `not_admin`, a 5xx, or no answer: a brand illustration, the code, a title, one line, and one action. It fills the page with no shell, and the root route renders it. |
| `Unknown` | A missing value: a muted dash with a tooltip that says why. |
| `SkeletonRows` | Table rows while a list loads. |
| `NotFound` | The screen for an unknown path, inside the shell: the `error-404` art, the code, an `h1`, one line and "Go to the hosts". |
| `AddHostDialog` | Creates a host and shows its install command once. It warns when the login has no passkey, and says whether nobody has one or only another admin does. Closing `InstallStep` with the command not copied asks inside the same dialog, with "Keep open" and "Close anyway"; a copy clears the question. |
| `HostActions` | The host page's header: the title, then one `Lifecycle` with the `HostStatusBadge` and the actions ("Host actions" when they collapse): Disable or Enable, and a ghost danger "Delete host". Disable opens a `ConfirmDialog` that says it revokes the credentials and fails open syncs. Enable opens the install command in a Dialog (`InstallStep`). Delete opens a `ConfirmDialog` that names what goes with the host, with Cancel and a destructive "Delete host", then returns to the list. |
| `ItemChips` | A role's items or a host's adjustments as two ChipInputs, Packages and Mise tools. A chip shows the name, the version (edit in place) and, on a role, the `os=` option. An item for every OS shows "+ os" in its place. A chip that the server would refuse is invalid, and a ValidationMessage under the box says why. An `os=` value that sewa does not support, such as `os=windows`, keeps the text, blocks the save, and offers "Use os=linux", "Use os=macos" and a way to keep the last value. The suggestions come from the other roles. On a host, the version `absent` leaves a role item out. |
| `ItemTable` | The built-in role's items, read-only, as tables, one per source (OS default, Homebrew, Cask, pacman, AUR, mise tools), each in a Disclosure with its count. A Search filters the rows. |
| `SaveRoleDialog` | The hosts a role save reaches, then the items it adds, changes, and removes, and the button that saves them. Only a rename adds the line about the order of roles. |
| `HostPicker` | The Hosts step of a new sync: a filter column (OS, Status, Role, each value a Checkbox with its host count; a host whose agent has not reported its OS counts as Unknown; values in a group are OR, groups are AND), a Search, the buttons "Select shown (N)", "Clear shown" and "Clear all", an "X of Y selected" counter, one line with "Show them" and "Clear filters" while a filter hides selected hosts, and a sortable table of Checkbox, Host, OS, Roles and Status (`HostStatusBadge`). The table is nested in a panel, so it has `data-shadow-style="none"`. The first two buttons and the header Checkbox act only on the hosts shown; "Clear all" acts on every host. A host that connects while the form is open is not selected. Below 1024 px the filters sit above the table. |
| `PlanByPackage` | The Plans step of a sync by package: Install, Update and Remove tables, each under a heading with an icon (Package, Manager, Version or from and to, Hosts), each with its count and hidden when empty. A row merges the hosts that make the same change with the same versions. The Hosts cell says "all (N)", the names, or "build-1, build-2 +6" with a Popover that lists every host. A Search and an "only host" Select narrow the rows. Hosts with no plan to sign go in one line at the end, by reason. A plan error shows in an Alert per host: error when the plan failed, warning when the other changes still plan. The page owns the filter, so the Sign step knows what it hides. `HostPlan` is the variant for one host: no Hosts column and no filters. |
| `SignScope` | The signing scope above the Sign button, from the server's plans: hosts, change counts, each removal, and the hosts not covered. `HiddenChanges` holds the signature while a filter hides a change, until "Review all changes". `PlanChanges` names the plans that changed, appeared or went away since the review, and holds the signature until the person confirms the new plans. |
| `Stalled` | The warning when a run's updates stop: the age of the data and "Refresh now". |
| `PlanView` | A mise bootstrap plan as a table, removals first and in danger. |
| `PasskeyError` | A failed passkey prompt, or an API failure through `ErrorAlert`. An authenticator with no accepted algorithm gets the list of accepted ones. A missing passkey gets a link to Passkeys that returns to the sync. |
| `AddPasskeyDialog` | Names a passkey, then lets the browser create it. |
| `MissingPasskeyNotice`, `PendingSyncNotice` | The Passkeys page notices: this login has no passkey, and a link back to the sync in `?returnTo=`. |
| `PinGuide` | The pin command for Linux and for macOS, each with Copy, and one line on why each host needs it. |
| `AdoptDialog` | Adds an undeclared package to the host's adjustments or to a role the host already has. A chosen role shows its hosts. |

## Product rules

- The appearance attributes on `<html>` in `web/index.html` are the
  product's Kiso config. Change them there only.
- Kiso's stylesheet loads no fonts. `web/index.html` loads Inter and
  JetBrains Mono from Google Fonts with a `<link>` in the head, after the
  theme script, so the theme still applies before first paint.
- `data-theme` is always `light` or `dark`. `web/public/theme.js` sets it
  before first paint from the saved choice, or from the OS mode when the
  choice is "system".
- Panels come from `Card` and `TableFrame`, which render the panel shadow.
- Only a top-level panel keeps the soft shadow. A panel inside another
  panel has none: a table inside a card, such as the role item tables and
  the sync plan tables, and a panel inside tabs. Set
  `data-shadow-style="none"` on the nested `TableFrame`, `Card` or `Tabs`.
  `frame="none"` alone does not remove the shadow, because a later, more
  specific Kiso rule still sets it.

## Pattern choices

| Screen | Pattern |
| --- | --- |
| Hosts (`/`) | List-detail, separate screens: the list screen. `ListFilters` above a TableFrame with `data-fill="false"`; an empty list is a `ListEmpty`. |
| Add a host | CRUD: a small record created in a dialog. |
| Host (`/hosts/$hostId`) | List-detail, separate screens: the detail screen. The Tabs use `sections`. The Desired state tab is a draft form in steps (Roles, then Adjustments in `ItemChips`) with a sticky FormActions: nothing saves until Save, which sends every edit at once. The Events table sits in a `TableFrame frame="none"`. |
| Roles (`/roles`) | List-detail, separate screens: the list screen. `ListFilters` above a TableFrame with `data-fill="false"`; an empty list is a `ListEmpty`. |
| Disable, enable and delete a host | Destructive actions: the Lifecycle actions in the page header. Disable and Delete confirm in a `ConfirmDialog`. Enable shows the new install command in a Dialog. A disabled host has an info Alert under the header, and a waiting host a two-line card with its checks in a closed Disclosure. |
| New role (`/roles/new`) | Console form page: a Card (`form-page role-form`) with the Role and Items steps and a sticky FormActions with Cancel and "Create role". The role is created with its items. |
| Role (`/roles/$roleId`) | Configuration form in numbered steps (`.form-steps`): Role, then Items in `ItemChips`. One card under the header links the hosts that have the role and offers "Plan a sync of these hosts", which opens `/sync/new?role=<id>`. There is no Delete role: the API has no endpoint for it. A step with complete fields shows a check. FormActions is sticky and shows unsaved edits, then "Saved." with no toast. Hosts get roles on the host page, not here. The built-in role shows its items read-only, with one line that sewa manages it, and no FormActions. |
| Save a role | Confirmations: a dialog with the affected hosts, the item diff (added, changed, removed) and "Save". |
| Sync (`/sync`) | List: the recent syncs in a table, "New sync" in the header, and one line with the edits since the last sync. A StatusBadge per sync pulses while planning or applying; a finished sync with failed or changed plans reads "Done with failures". While a sync runs, a StepBar "Apply progress" of its hosts with "x of y". |
| New sync (`/sync/new`) | Console form page: a Card (`form-page wide-form`) with the steps Edits since the last sync and Hosts (`HostPicker`), and a sticky FormActions with "N of M hosts selected", Cancel and "Plan N hosts". `?role=<id>` selects the connected and disconnected hosts of that role. Hosts that cannot sync are listed with the reason. |
| Sync run (`/sync/$syncId`) | Before signing: a StepList of the run: Pick hosts (one summary line, "N hosts: X Linux, Y macOS, Z disconnected", with "Show all" for the names), Plans (a `PlanByPackage`, not one plan per host), Sign (`SignScope`). A run done with no plan to sign shows a warning Alert, "New sync" and "Hosts", and keeps the Plans step open. After signing: one Card. Its top holds the finished Alert, a one-line `Steps` (Pick hosts, Plans, Sign, Apply) and the "Apply progress" `Progress` bar with its count, then a tally that leaves out the zero counts. Below, full-width `Tabs` "Activity" and "Hosts", each with a count Badge, share a tab row with the filters: Search (Activity only), a "Status" filter, a "Newest first" or "Oldest first" segmented `RadioGroup` on one line, with its "Order" label hidden (Activity only) and "Clear filters", disabled while no filter is set. Kiso has no multi-select, so the Status filter is a `Popover` with a Checkbox group (Failed, Plan changed, Applying, Waiting, Applied, In sync, Skipped, each with its host count), as the ChipInput contract advises for several values from a short list. The trigger reads "Status", "Status: Failed" or "Status: N selected", with a count Badge. The filter applies to both tabs, by the host's current status. Activity, the default tab, is a full-width feed of signed, started, step, applied, failed and plan changed events (time, host, event) in its own scroll box, newest first. When new events arrive while the user is scrolled away, a "N new" button jumps back to them; oldest first follows the bottom until the user scrolls up. A host row opens the Hosts tab with that host selected, scrolled into view and focused, and clears the host search. Hosts is master-detail: a host list (Search, ordered failed, replan, applying, waiting, applied, in sync, skipped) and the selected host's detail (status, plan, log, Retry). An applying host has a pulsing success Dot and StatusBadge with the label "Applying", a line with its current step and start time (or a warning when it stops reporting), and its live log. A signed host's detail has a StepList: Signed, Checked, Native packages (only when reported), mise, Reported; an agent that sends no progress shows only Signed and Reported. The first failed host is selected by default, and the selection holds while the data refreshes. When another host is selected, one inline link goes to the failed one. Retry signs only that host, and is off with a reason when the host is disabled or has no plan. On a phone everything is one column, the filters wrap and the detail opens inline under the tapped row. |
| Passkeys (`/passkeys`) | CRUD: a list, with each passkey created in a dialog. The own rows have "(you)". Each row has "Revoke", which confirms in a `ConfirmDialog` and adds a line when it is the last active passkey. `PinGuide` sits below the list. No page description: the empty state says why a passkey matters. |
| Sign a sync | The Sign step: the plans above it, then the signing scope and "Sign N plans" with a passkey. There is no confirmation dialog before the passkey prompt. A failed host has "Retry", which signs its plan again. |
| Adopt a package | CRUD: a small edit made in a dialog. |
| Revert and Ignore drift | Plain actions on the host's Drift tab. Revert starts a sync of that host, which still needs a signature; Ignore confirms in one sentence and only hides. |
| Error page | Permission denied (403 `not_admin`): a locked screen that replaces the whole page, shell included, with the hatch over the viewport and one centered column, with "Check again". Errors (5xx, no answer): the same composition with "Retry". An unknown path (404): the same column inside the shell, with "Go to the hosts". Other load errors, and a failed refresh of data already on screen, keep `ErrorAlert`. |

## Exceptions

- The shell's brand shows the sewa cat in place of a BrandMark. Kiso's
  BrandMark holds a letter or a 14 px line icon on the primary fill, and the
  cat cannot be read at that size. The drawings keep their own colors, not
  Kiso tokens, so they keep them with any accent.
- Logo rules (from Kiso's `ConsoleShell`, with sewa's drawings):
  - One drawing per theme (`mark.svg`, `mark-dark.svg`, `lockup.svg`,
    `lockup-dark.svg`). Both `<img>` render and CSS shows the one for
    `:root[data-theme]`, or for `prefers-color-scheme` when no theme is set.
  - The symbol is a square of `--size-control-lg` (40 px, viewBox
    `0 0 256 256`). The lockup is `--size-control-lg` high (viewBox
    `0 0 648.95 256`), so its cat has the exact same size and position as the
    symbol. The cat does not move or resize when the sidebar collapses.
  - `web/index.html` sets `data-brand-stripe="none"`, so the shell has no
    brand stripe.
  - Kiso's `ConsoleShell` owns the header breadcrumb, the account popover, and
    the phone `BottomNav` below 700 px. The product overrides
    `--app-shell-brand-inset` and the nav padding on
    `.app-shell[data-shell-layout]`, because the 40 px cat needs a wider rail
    inset than Kiso's 32 px mark.
- The topbar is opaque, so a table does not show through it on scroll.
- Toasts keep clear of the page's controls: they sit above the sticky
  FormActions, and above the `BottomNav` on a phone.
- FormActions is sticky below 1024 px on every form, so Save and Plan stay in
  reach. On a phone it rests on the `BottomNav`.
- sewa has no login page or session logout; `ConsoleShell`'s Sign out button
  shows a toast noting that access comes from Tailscale. The favicon is the
  cat, as before. The recipe's PNG app icons are not added.
- `ErrorPage` is a full page: the `hatch` fills the viewport and one
  column (`.empty` with Kiso's title, description and actions) holds a brand
  illustration, about 192 px high. It uses that composition for 5xx errors
  too, and it is not inside an EmptyState panel. Kiso prefers a
  small icon in EmptyState and an Alert for errors. The brand asks for the
  illustrated page when the whole screen cannot load. The page keeps Kiso's
  copy order (what, why, now), uses no danger color, and the 5xx page is an
  `alert` region. The illustrations are the brand's files in
  `web/src/components/error-art/`, inlined in the bundle, not Kiso tokens. Kiso has no illustration size token, so the
  height is `--spacing-4xl` times 3.
- The role form is as wide as the page. Kiso keeps `.form-page` at most
  720 px, and a role with many items needs the room for its chips, and the
  built-in role for its Name, Manager, Version and OS columns.
  `product.css` lifts the limit for `.role-form` and for the new sync
  form (`.wide-form`), whose host picker has a filter column and a table.
- On a phone each row of a role's item tables is a card: the name and the
  remove button, then the manager, then the version and the OS. Kiso keeps
  table rows on a phone and drops columns, or scrolls sideways. Here every
  column is an input the person edits, so none can go, and the user asked
  for no sideways scroll at 390 px. The cards keep the table markup, so the
  column names stay in the accessibility tree: the header row is hidden from
  view only. The sync plan tables use
  the same cards, with a "Hosts" label, so 20 hosts and long names fit.
- The plan of one host in a run sits in a narrow detail column. A container
  query turns its rows into the same cards when the column is narrow, so the
  Package cell keeps at least 140 px.
- Host rows in a run are at least `--size-touch-min` high on a phone and with a
  coarse pointer. Long host names wrap, in buttons (`.btn-wrap`) and dialogs
  too.
- A StepList row wraps (`.step-row`), so a long step meta such as "16
  plans, 2 in sync, 2 offline, 1 failed" goes under the label on a phone.
  Kiso keeps `.step-meta` on one line, which scrolled the page sideways.

## Verify

1. In `web/`, run `npm ci`.
2. Run `npm run lint`, `npm test`, and `npm run build`. The build runs the
   typecheck first.
3. Build and run the controller (see [api.md](api.md#web-app)), then open
   `/` on its address in both themes and at 390px wide.
