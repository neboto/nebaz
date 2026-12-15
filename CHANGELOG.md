# Changelog

What changed for someone using nebaz, a few lines per release, naming the
key or command to try. The full PR list is on each
[GitHub release](https://github.com/neboto/nebaz/releases); the Release
workflow puts the section for the tagged version on top of it.

A release PR renames `Unreleased` to the new version and date
(`docs/RELEASING.md`); a test fails while `Cargo.toml`'s version has no
section here.

## Unreleased

- **`Ctrl-Y`** copies the `nebaz open …` command for where you are: the resource, and the section or the charts at their window and metric. Paste it to a teammate or into another terminal.
- **Charts** (`m`): `⌫` / `Ctrl-O`, `Ctrl-F` and `` ` `` work from the charts, and going back to a place you left from them reopens the charts at the same window, metric and row.
- **Search** (`/`): a new query lands on its best match, not on the row you were on that still matches. A page streaming in, watch or a sort still keeps your row.
- Switching subscription (`P`) stops the reads still running for the one you left, including what `r` in `@audit` started, instead of letting them page ARM to the end.
- **`--debug FILE`** (the TUI or any subcommand): one line per request with its path, api-version, status, timing, request ids and the error's code and message; `grep status=4` finds the failing call. Never a token, a query value or a response body; the file is owner-only. A pane split out with `|` logs to the same file.

## v0.11.0 — 2026-12-07

- **API Management** (`@apim`): instances with their network, hostnames and certificate expiry, TLS settings, and on demand their APIs, products, backends and named values. A named value's value, certificate passwords and backend credentials are never kept.
- **Logic Apps** (`@logic`, `@apiconn`): Consumption workflows with an outline of their definition, who may call the trigger, trigger state and the last 25 runs; API connections with their status and the workflows that use them. Action bodies, headers and parameter values are never kept.
- **Event Grid** (`@eg`, `@egst`, `@egd`): topics, system topics and domains, and on demand each one's event subscriptions: where they deliver (`⏎` opens it), filter, retries and dead-letter, with `⚠` when one is not delivering or has no dead-letter. Access keys and a webhook's full URL are never read.
- **`@audit`**: two Event Grid checks, a topic that takes keys from any IP and a subscription that is not delivering or drops what it cannot deliver. `r` also reads the event subscriptions it needs.
- **Charts** (`m`): a metric alert that watches the resource draws its threshold on the matching chart; a rule the chart would misread (dynamic, per dimension, another aggregation) is named, not drawn.
- **This changelog** (`CHANGELOG.md`); its section for each release now heads the release notes.
- `url` 2.5.9 for RUSTSEC-2026-0592.

## v0.10.0 — 2026-11-19

- **Deployments** (`deploy`, `subdeploy`, `stack`, `ts`): resource group and subscription deployments with their operations and errors, deployment stacks and template specs. Five new `@audit` checks; the ownership ribbon says when a stack manages a resource.
- **Watch mode**: `w` (or `-w`) re-reads the list every 30 s without blanking it; over the charts it refetches them once a minute. `+` / `-` set the interval.
- **`nebaz open <ARM id>`** starts the TUI at a resource, a section (`--section`) or its charts (`--charts 7d`); `--bookmark NAME` opens a bookmark.
- Back (`⌫`) from a row followed out of `N`, `U` or `W` reopens the lens; `|` from the charts keeps the metric.
- The bookmarks file is written owner-only on Unix.

## v0.9.1 — 2026-11-08

There is no v0.9.0; that tag was refused. v0.9.1 is everything since v0.8.0.

- **New tabs:** Virtual WAN, alert rules and action groups, SQL Managed Instance, AI Search, Container Instances, Static Web Apps, Automation, Azure Arc, Azure Virtual Desktop, plus ASGs, Compute Gallery and budgets.
- **Info cards** (`i`): what each sub-tab's service is, what nebaz shows of it and Learn links; `o` opens one, `O` opens the portal.
- **`|` splits out**: this place in a new pane of your multiplexer or terminal.

## v0.8.0 — 2026-11-05

- **Azure Advisor** (`@advisor`, `@advscore`, `@snooze`): recommendations by impact with estimated savings, the score and its history, suppressions. Security ones repeat Defender's and hide until `a`.
- **Charts:** the `m` chart marks changes from the `W` timeline; Application Gateway and Front Door get a WAF view (actions, per-rule tables).
- ratatui 0.30; `cargo audit` clean.

## v0.7.0 — 2026-11-04

- **Windows** builds (x64, ARM64) and `install.ps1`.
- **`nebaz doctor`**: proxy, certificates, `az login`, ARM, Graph and the release check, each failure in full.
- **Defender for Cloud**: recommendations, alerts, secure score, plans.
- `:` runs any key by name; `?` filters and opens on **Here**; `/` edits mid-query, `↑` recalls history, and the list follows matches across sub-tabs.
- JSON, YAML and shell in the detail pane are coloured (`syntax_highlight`).

## v0.6.0 — 2026-10-30

- **Governance**: policy assignments, exemptions, definitions, locks, management groups, and policy checks in `@audit`.
- **Identity**: search apps and service principals by redirect or identifier URI; Single sign-on and Claims on service principals, Token configuration on app registrations.

## v0.5.0 — 2026-10-27

- **New tabs:** Bastion and DDoS plans, ExpressRoute and VPN gateways, Azure Firewall and Cloud NGFW, VM scale sets, Private Link services, Traffic Manager, flow logs, Backup vaults.
- `@audit` network and hybrid checks.
- `Ctrl-F` goes forward after back.

## v0.4.0 — 2026-10-24

- **`nebaz --demo`**: a made-up offline tenant with an outage to track down and planted findings for `@audit`.
- **New tabs:** Redis, Service Bus and Event Hubs, PostgreSQL and MySQL, application gateways, Front Door and WAF.
- **`@audit`**: security findings from what is loaded; `nebaz audit --fail-on` for CI.
- `P` row counts across subscriptions and `ls --subscriptions`; `--show-keys`; a daily update check.

## v0.3.0 — 2026-10-24

- **New tabs:** Container Apps, DNS, Power Platform policies, and Microsoft Graph identity (service principals, app registrations).
- **Lenses:** `N` network access, `U` referenced by, `W` change timeline, `@changes`, the ownership ribbon.
- `m` metrics, `X` export, `C` copy `az` commands, `@*` search across lists.
- **Headless:** `nebaz services`, `ls`, `get`.

## v0.2.0 — 2026-10-23

- **New tabs:** Foundry, App Service, SQL, Container Registry, Cosmos DB, Log Analytics and App Insights, managed identities, more networking.
- **Access** (role assignments) and **Activity** on every resource; **All resources**.

## v0.1.0 — 2026-09-24

- The first release: subscriptions and resource groups, VMs, storage accounts, virtual networks, Key Vault (names, never values) and AKS, read through `az login` with GETs only.
