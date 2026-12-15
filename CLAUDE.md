# CLAUDE.md

Guidance for Claude Code working in this repository. This file is the **lean
architecture + conventions** reference: how the app is put together and the
rules that apply everywhere. It is loaded into every session, so keep it
that way; per-service prose goes in `docs/SERVICES.md`.

The app ("nebaz") is a read-only Azure resource browser TUI (ratatui +
tokio + `azure_core`/`azure_identity`, calling ARM REST directly). It is the
Azure sibling of neboto (`neboto/neboto-tui`, the AWS one) and was built by
**copying** neboto's provider-neutral modules, never depending on them
(ADR 0001). neboto is stable and is not touched to serve nebaz.

**Where else to look:**

| For | Read |
|---|---|
| What each service shows, its state rule, its links, its ARM call | [`docs/SERVICES.md`](docs/SERVICES.md) — **before editing `src/azure/services/<svc>.rs`** |
| What a service actually renders today | the service file itself; it is the reference |
| The ARM actions per service, the one role to assign | [`PERMISSIONS.md`](PERMISSIONS.md) |
| The project's own vocabulary (subscription, location, ARM id, Lazy, LazyStore, epoch, state ladder, Related section, guard…) | [`CONTEXT.md`](CONTEXT.md) |
| Why a design is the way it is | [`docs/adr/`](docs/adr) — 0001 copy-not-depend, 0002 scoping, 0003 auth, 0004 Graph, 0005 copied commands, 0006 `@changes` fetches, 0007 audit checks are pure, 0008 the update check, 0009 governance reads from the subscription, 0010 Defender is its own tab, 0011 Advisor is its own tab |
| What `v0.1.0` is and is not | [`docs/SPEC-v0.1.md`](docs/SPEC-v0.1.md) |
| What is not built yet, and what is parked | [GitHub issues](https://github.com/neboto/nebaz/issues) (`gh issue list`); the parity roadmap is #55 |
| What came from neboto and what changed | [`docs/PORTED-FROM-NEBOTO.md`](docs/PORTED-FROM-NEBOTO.md) |
| How a release is cut, how users install | [`docs/RELEASING.md`](docs/RELEASING.md) |
| Demo mode (`--demo`): the story, the ids, how to add a fixture | [`docs/DEMO.md`](docs/DEMO.md) |

Prefer a grep the reader can run over a count they have to trust.

## Commands

```bash
cargo build                         # debug
cargo run -- -s vm                  # needs `az login`; -s sub / rg / all / vmss / asg / gallery / arc / arck8s / arcpls / avd / storage / vnet / dns / kv / id / sp / appreg / aks / acr / app / swa / sql / sqlmi / cosmos / foundry / search / law / appi / malert / ag / alert / aca / aci / redis / amr / pg / mysql / sb / eh / apim / logic / apiconn / eg / egst / egd / agw / afd / waf / pls / tm / er / vgw / cn / lgw / vwan / hub / fw / fwp / ipg / ngfw / rulestack / backup / bvault / gov / mg / budget / automation / deploy / subdeploy / stack / ts / defender / advisor / changes
cargo run -- ls vm / get <ARM id>   # headless (src/headless.rs): JSON/md to stdout, exit codes in src/headless/contract.json
cargo run -- open <ARM id> --charts 7d   # the TUI at a resource, a section or its charts (src/open.rs); --bookmark NAME
cargo run -- doctor -o md           # proxy, certificates, az login, ARM, Graph, the release check: each failure in full
cargo run -- --debug f.log ls eg    # one line per request (path, status, error code, request ids) in f.log (src/debug_log.rs)
cargo test                          # unit tests + the read-only guard (tests/readonly_guard.rs)
NEBAZ_BLESS=1 cargo test contract   # record an addition to the headless output contract
cargo test --test readonly_guard    # just the guard
cargo clippy --all-targets -- -D warnings   # CI fails on any warning
scripts/smoke.sh                    # offline pty run with a fake az (manual, not a CI gate)
cargo run -- --demo                 # the made-up offline tenant (docs/DEMO.md); NEBAZ_DEMO_TRACE=<file> logs what answered each request
```

## Architecture

**Event-driven async core** (`src/main.rs`, `src/event.rs`, `src/app.rs`):
one `App` owns all state; a tokio task per load sends `Event`s over a
channel (`ResourcesPartiallyLoaded` per page, `ResourcesLoaded` /
`FullyLoaded`, `ResourceLoadWarning`, `ResourceLoadError`, plus the one
**apply-closure event** every lazy fetch returns through). The draw loop
never blocks; `Ctrl-L` clears and repaints. A list load's events carry its
generation; every bump goes through `App::supersede_loads`, which also
aborts the superseded fetch so it stops paging ARM (`ListLoad`).

**Scoping** (ADR 0002): `subscription` is the `P` slot, the one thing the
app is pointed at; every list is subscription-wide. `location` is a
client-side `R` filter over rows already fetched, never a call scope;
`global` rows pass every filter (`Location::admits`).
Resource group is the `rg:` search token. The **ARM id** is the universal
key: row identity, portal link, cache and lazy key, the copied command's
argument.

**Auth** (ADR 0003, `src/azure/auth.rs`, `src/azure/arm.rs`):
`AzureCliCredential` (az CLI login) behind a `BearerTokenAuthorizationPolicy`,
**one pipeline per tenant** built on demand by `AzureClients`
(`src/azure/client.rs`). The `P` picker reads `az account list` across
tenants; choosing a subscription chooses its tenant. Not being logged in is
one app-wide status line (`AuthError`), never per-service errors.

**The ARM client** (`src/azure/arm.rs`): the single request constructor
(`get_request`, `Method::Get` only), `nextLink` paging (`list_pages`), and
`ReadOnlyPolicy`, which refuses any non-GET at runtime. Connection failures
name the host and the root cause.

**Service / Resource traits** (`src/azure/service.rs`, `src/azure/resource.rs`):
`ServiceType` is the tab strip and the routing prefixes; `JumpView` is the
sub-tab and `JumpView::for_arm_id` routes an ARM id to a view. `Resource`
is the row: `id`, `name`, `location`, `tags`, `state()` through the **state
ladder** (`state_ladder`, `provisioning_rung`), `related()` (the Related
section), `cli_command()`, `portal_url()`. `src/azure/services/mod.rs`
holds what every provider shares: `ArmBase` (the ARM envelope), the
`arm_row!` boilerplate, `Scope` (pipeline + current subscription, page
streaming, `finish_stream`), `overview_rows` / `related_rows` /
`lazy_list_rows`, and the `json` pointer readers.

**Sub-tabs** (`src/ui/widgets/subtab_bar.rs`): every sub-tab is one
subscription-wide list or flattened from one (embedded children). Lazy
children (containers, secret and key names) are sections on the parent,
never sub-tabs.

**Split detail pane** (`src/sections.rs`, `src/ui/widgets/details_pane.rs`):
each type declares a **section descriptor** (`*_SECTIONS` in its service
file: label + optional on-enter hook); digit keys, `Tab`, reset, snapshot
and flat view all derive from it. `App::section_lines_for` dispatches by
downcast to the type's `*_section_lines`, except **Access** (RBAC) and
**Activity** (the activity log), which every type carries just before
Related and the app renders once, matched on the label
(`src/azure/services/{access,activity}.rs`). Every type has Overview
first, then its own sections, Access, Activity, **Related**, Tags last. `details_scroll` is the body's
line cursor (the pane scrolls to keep it visible); `detail_visual_anchor`
is the vim-style linewise selection (`V`, `J`/`K`, `Ctrl-A`; `y` copies
the range); `detail_flat_mode` (`\`, config `detail_flat`) renders every
section in one scroll with `━━ Name ━━` headers, digits and Tab jumping
between headers, and `App::flat_tick` firing every lazy section once per
focused resource. `App::detail_body` is what every key indexes and the
pane draws: the rows narrowed by the `/` filter (`filter_detail_rows`,
group-aware, keeps a match's `━━` header; recomputed on each read, so a
lazy section landing later is filtered; cleared when the pane loses
focus), so the cursor, `V`, `y` and `⏎` act on the visible line; never
index `get_detail_lines` with the cursor. `[[`/`]]` jump group headers;
`Ctrl-W` (config `detail_wrap`) wraps long values in the renderer only
(`layout_body`), rows stay logical. `H`/`L` step sub-tabs from either
pane (from the detail pane the new tab's first row opens there, via
`pending_detail_focus`).

**Syntax colours** (`src/ui/syntax.rs`, config `syntax_highlight`):
render-only. `CodeBlocks` in `details_pane.rs` finds runs of plain content
rows that read as JSON / YAML / shell, so a pane emits code as plain rows
and declares nothing; the rows stay plain text for copy, export and `/`.

**Lazy loading** (`src/lazy.rs`): `LazyStore` owns every `LazyMap`
(instance views, containers, vault secrets, vault keys) keyed by ARM id,
stamped with an **epoch**, and is replaced wholesale on subscription
switch. Triggering a present key is a no-op, so on-enter hooks may fire
repeatedly. `App::trigger_selected` is the one way to start a fetch.

**List cache** (`src/azure/cache.rs`): keyed `(service, subscription,
sub-tab)`, survives a subscription switch (switching back is instant),
untouched by a location change. The `P` fan-out (`src/app/subscription_fanout.rs`,
config `subscriptions`) fills other subscriptions' slots directly, under its
own `ListLoad` (an auth retry supersedes it, a subscription switch does
not); `ls --subscriptions` drives the same fan-out headlessly.

**Network access lens** (`N`; `src/azure/nsg_eval.rs`, `src/app/network_lens.rs`,
`src/ui/widgets/network_lens.rs`): owns the detail pane while open; NSG
rules computed client-side from GETs (never the POST effective calls),
`SERVICES.md` rule 14.

**Watch mode** (`w`, `-w`, config `watch`; `src/app/watch.rs`, #228): each
`Tick` asks `watch_tick` whether a pass is due. A list pass re-runs the
sub-tab's streaming load into `watch_staging` (the rows on screen stay until
`ResourcesFullyLoaded` swaps the set in, the row kept by id); a failed pass
keeps the rows and is said once (`WatchState::report`); search, modals, a
visual selection, an export and the `N`/`U`/`W` lenses hold it over. With
the charts open watch refetches them instead, never under a minute
(`CHART_FLOOR`), a failed series keeping its points. Every list read and
chart fetch restarts the interval.

**Metrics** (`m`; `src/azure/metrics.rs`, `src/app/metrics.rs`,
`src/ui/widgets/metrics_overlay.rs`): Azure Monitor platform metrics,
owning the detail pane the same way; the default set is keyed by ARM
type (`curated_metrics`, which also gates the hint), `SERVICES.md` rule 19.
The WAF view (`src/azure/waf_metrics.rs`, `src/ui/widgets/metrics_waf.rs`)
is the same view with dimension-split calls: actions, block rate, rule
tables; a policy opens its gateway's or profile's.
The chart draws the `W` timeline's events as markers (`App::chart_timeline`,
fetched through the timeline's own `fetch_timeline`, never a second path);
`W` from the chart parks the view and `Esc` returns to it. A metric
alert watching the resource draws its static threshold on the matching
chart (`chart_thresholds`, from the warm metric alert list the charts
load; a rule the chart would misread is named with why, never drawn, #230).

**`@audit`** (`src/audit.rs`, `src/audit/checks.rs`, `src/app/audit.rs`;
ADR 0007, `SERVICES.md` rule 25): a virtual service (`is_virtual()`, never
cached) whose rows are findings computed by pure checks over the warm
lists and lazy store; a check can never fetch. `r` there loads the
missing sources into their own cache slots; `nebaz audit` is the same `r`
on a headless `App` (exit 3 at or above `--fail-on`).

**Jumps**: the Related section is the jump mechanism (the lens's `⏎` aside). `Enter` on an
ARM-id line → `jump_to_arm_id` → `NavLocation` (service, view,
subscription, selected id) → `restore_nav_location`, with `pending_jump`
resolving once the target list loads (lifting the location filter, with
a toast). The landing is `JumpView::landing_for_arm_id`: the typed
sub-tab, else **All resources** for a top-level resource nebaz does not
browse yet; a child of an unbrowsed type is in no list, so its id is
copied instead. In All resources, Enter on a browsed row opens it in its
typed tab. A jump records the place it leaves with the open lens (`N`,
`U`, `W`, the `m` charts at their window and row: `NavLocation::lens`,
`NavLens`) before closing it, so back reopens the lens on that row; the lens is history only (`#[serde(skip)]`),
never in a bookmark or a `|` place (#229).

**Keys, help and hints** (`src/commands.rs`, #149): one table of rows
(section, key, label, optional gate) is the `?` help, help's **Here**
section, the status bar's conditional hints and the `:` key picker
(`src/ui/widgets/key_picker.rs`; not `C`, the az-command picker). A new
`App::supports_*` gate goes on its row (a test fails until it does); `⏎` in
`:` replays the row's key through the event channel. `: ? q` are pinned on
the bar and never trimmed.

**Info cards** (`i`; `src/cards.rs`, `src/ui/widgets/info_card.rs`, the
text in `docs/cards/`, whose README is the format): a modal per sub-tab on
what the service is, its key ideas, what nebaz shows of it, and Microsoft
Learn links (`o` opens the one under the cursor, `1`–`9` copy one;
nothing is fetched). The cursor, `V`,
`Ctrl-A` and `y` work on blocks (a paragraph, a bullet), not wrapped
lines, so a copy pastes unwrapped. Built in with
`include_str!`; every sub-tab has one (`every_sub_tab_has_a_card`). The
"In nebaz" part follows `docs/SERVICES.md`, which stays the reference.

**Split out** (`|`, `src/split.rs`, `src/app/split.rs`; neboto #326 / #328):
a second nebaz process in a new pane of the host multiplexer / terminal
(else a tab or window; each `Launch` says which, and whether to wait for
it), started with the session flags and a hidden `--at` (base64url
`split::Place`: the `NavLocation` plus the charts' window and metric). The new process
restores it through `restore_nav_location`; its rows are never loaded yet,
so `pending_place` finishes the section and the charts when the pending
jump lands. No in-process panes: `App` owns the whole screen. The login is
az's, on disk, so only `split::FORWARDED_VARS` go along, never a secret.
`nebaz open` and `--bookmark NAME` (`src/open.rs`, neboto #334) are the
public way in to the same restore: `open::plan` builds the `Place` before
the TUI starts (a typo exits 2), `PendingPlace` carries the section, the
chart window and metric, and a name given with `--in` resolves once the
list has loaded. `open`'s flags are in the headless contract; `--at` is not.
`Ctrl-Y` copies the way back (`open::open_command`, `App::copy_open_command`),
which `plan` reads back to the same place (a contract test holds that).
`|` is checked ahead of the in-pane views; one that takes typed text must
keep it a character there. The guard lets `src/split.rs` start a process.

**Copy** (`src/clipboard.rs`): OSC 52 to the terminal (tmux passthrough)
plus one long-lived arboard handle; `y` copies the id. `C` opens the
command picker (#47; catalogue `src/azure/cli_actions.rs`, glue
`src/app/command_picker.rs`, widget `src/ui/widgets/command_picker.rs`):
the row's `az` commands in Inspect / Connect / Change tiers, read command
first, `/` filters, `⏎`/`y` copies; one command copies straight away.
**Export** (`src/export.rs`, `src/app/export.rs`): `X` arms a
wait that fires every section's hook and writes once nothing reads
`Loading…` (2-minute limit, `Esc` cancels); every format comes from the
same captured sections. The list pane's visual selection
(`src/app/list_visual.rs`, `list_visual_anchor`) is positional and
cleared by `update_search`; `X` over it arms the same wait per row. Search (`src/search/`), macros (`src/macros.rs`), bookmarks,
export (`src/export.rs`), themes and `$EDITOR` are neboto's, ported
verbatim where the concept is unchanged.

## Adding a service or sub-tab

1. Decide with `docs/SERVICES.md` open: is the new type a subscription-wide
   list (sub-tab), an embedded child (sub-tab flattened from the parent's
   list, named `parent/child`, inheriting the parent's location) or a lazy
   child (a section on the parent, one call per parent)?
2. `ServiceType` / `JumpView` in `src/azure/service.rs`: the tab, the
   sub-tab, the routing prefix, the `for_arm_id` arm.
3. `src/azure/services/<svc>.rs`: the row struct via `ArmBase` +
   `arm_row!`, `from_json`, the state through `state_ladder`, `related()`,
   `cli_command()` (`show --ids` unless the command takes none), the
   `*_SECTIONS` descriptor, `*_section_lines`, and the `Service` impl using
   `Scope::stream` / `finish_stream`. Unit-test the row parse and the
   section labels.
4. `src/azure/client.rs`: register in `service(ServiceType)`.
5. `src/app.rs`: the `section_lines_for` downcast arm; a lazy section also
   needs a `LazyMap` in `src/lazy.rs`, a `trigger_*` fn and the on-enter
   hook.
6. `src/harness_tests/mocks.rs`: a mock row for the new sub-tab's type
   (`every_sub_tab_has_a_mock` fails until there is one).
7. Docs: the row in `docs/SERVICES.md` (catalog **and** call table), the
   action in `PERMISSIONS.md`, the build line in `README.md`. The
   read-only guard will tell you if the `az` verb or the path is wrong.
8. Demo fixtures (`docs/DEMO.md`): rows for the new sub-tab in the area
   that owns it; `src/headless/demo_tests.rs` fails until it lists rows
   and opens them without a `⚠`.
9. The info card (`docs/cards/`, its README is the format; registered in
   `src/cards.rs`): a new card, or the sub-tab added to the card of the
   same idea. `every_sub_tab_has_a_card` fails until it has one.

## Conventions & gotchas

- **Read-only, three layers** (`PERMISSIONS.md`): only `arm.rs` builds
  requests and only GETs; `tests/readonly_guard.rs` fails the build on a
  `Method::` elsewhere, an HTTP client crate, a data-plane host
  (`vault.azure.net`, `blob.core.windows.net`, …) in non-test code, an
  `az` literal without a read verb (Connect / Change verbs are allowed
  in `src/azure/cli_actions.rs` only, copied never run, ADR 0005;
  destructive and secret-revealing commands nowhere), or a non-`/read` action in
  `PERMISSIONS.md`; `Reader` at subscription scope is the whole RBAC
  requirement. Test fixtures may carry a `vaultUri`; live code may not.
  A credential the ARM `GET` itself returns (App Insights' instrumentation
  key and connection string) is stripped before `ArmBase` keeps the raw
  JSON, so the `e` view cannot show it either.
  A data-plane endpoint the ARM body returns (a SQL FQDN, a registry's
  login server, a Cosmos document endpoint) is shown as text and never
  requested; the guard forbids the host only as a literal in `src/`.
- **Microsoft Graph** (ADR 0004): directory reads only, GET only, through
  the same client flavoured for Graph; every Graph path and host lives in
  `src/azure/graph.rs` (the guard allows the host nowhere else). A 403 is
  a section warning; never `getByIds` (POST), never a Graph `$select`
  (it would return a certificate's `key`). Directory rows key on a
  synthetic `graph:/…` id, not an ARM id (`SERVICES.md` rule 13).
- **State**: never a per-type state table. `state_ladder(provisioning,
  runtime)` and the native word lowercased as the label
  (`native_state_label`).
- **Partial failures**: a second-phase or lazy failure sends
  `ResourceLoadWarning` and keeps streaming; `ResourceLoadError` (fatal)
  only when nothing can stream. Sending the error mid-stream clears
  `loading` and drops every later page. A failed lazy or secondary fetch
  renders as a `⚠` line with the error (`error_rows`, or a footer when the
  failure only costs names), never as "No …" or a "loading" that never ends.
- **Errors** (`src/error.rs`): `From<azure_core::Error>` keeps the whole
  cause chain (`cause_chain`, `root_cause`); a 4xx reads
  `{status} {code}: {message}` from the ARM / Graph error body
  (`service_error`); `AuthError::classify` only
  calls something an auth condition when the text says so (a transport
  "retry policy expired" is not a token expiry).
- **Paths** (`src/paths.rs`): config, cache and home directories (and `~/`
  expansion) go through it, never `HOME`/`XDG_*` directly; Windows uses
  `%APPDATA%` / `%LOCALAPPDATA%` / `%USERPROFILE%`. Resolvers take the
  environment as a parameter so every OS tests both shapes.
- **Colors** (`src/ui/theme.rs`): the palette is runtime-selected and
  read through accessors (`theme::accent()`, …). Never hardcode
  `Color::White` and friends for UI text; that is what breaks the light
  preset.
- **`is_noise()`** is a session-wide toggle (`a`); only mark a category
  noise when the non-noise subset is normally non-empty (today: only
  non-Enabled subscriptions).
- **Embedded children** (`SubnetRow`, `NodePoolRow`) expose the
  `parent/child` display name from `name()` (`#[allow(clippy::misnamed_getters)]`
  on purpose) and carry the parent's location.
- **`az` commands** are the name form for the `show` commands that take
  no `--ids` (`SERVICES.md` rule 9 lists them); every other row is
  `show --ids`. Check the CLI's parameter table (`id_part`) before
  assuming either. The `C` catalogue's extra commands follow the same
  rule per command (an `exec`, `logs` or `list-instances` often resets
  `id_part`); a value-taking one is prefilled with the current value.
  The app never runs a copied command; it runs `az account list` and, via
  azure_identity, `az account get-access-token`, plus `$EDITOR` (`e`) and
  the system's link opener (`src/browser.rs`: `O` opens the portal, `o` a
  card's Learn link; only an `https://` link on its host allowlist, and
  over SSH it copies instead). The guard keeps process spawning to
  `auth.rs`, `editor.rs` and `browser.rs`.
- **Clipboard**: no `eprintln!` anywhere in the TUI path; arboard's
  dropped-handle warning over the raw terminal was a real rendering bug.
- **Copied files carry a one-line origin header**; the per-file table in
  `docs/PORTED-FROM-NEBOTO.md` is how a neboto fix gets ported deliberately.
  There is no sync.
- **`CHANGELOG.md`**: a user-facing PR adds a line under `## Unreleased`
  (the key or command to try, not the PR title); the release PR turns it
  into the version's section, which becomes the release's Highlights.
- **Counts rot**: say "the list in `ServiceType`", not "twelve sub-tabs".

## Key files

| File | What |
|---|---|
| `src/app.rs` | all state, key handling, jumps, lazy triggers, `section_lines_for` |
| `src/main.rs` | terminal setup, draw loop, event dispatch |
| `src/azure/arm.rs` | the ARM client: the one GET constructor, paging, `ReadOnlyPolicy` |
| `src/azure/auth.rs` | CLI credential, `az account list`, `AuthError` |
| `src/azure/client.rs` | per-tenant pipelines, `service(ServiceType)`, lazy fetch builders |
| `src/azure/service.rs` | `ServiceType`, `JumpView`, routing prefixes, `for_arm_id` |
| `src/azure/resource.rs` | `Resource` trait, state ladder, ARM-id helpers, `scope_related` |
| `src/azure/services/mod.rs` | `ArmBase`, `arm_row!`, `Scope`, shared section builders, `json` |
| `src/azure/services/{subscriptions,compute,scale_sets,storage,network,network_edge,network_hub,network_private,network_dns,keyvault,identity,aks,container_registry,app_service,sql,cosmos,foundry,monitor,container_apps,redis,messaging,postgres_mysql,edge,hybrid,firewall,private_link,traffic_manager,flow_logs,network_asg,gallery,backup,governance,budgets,defender,advisor,virtual_wan,alerts,sql_managed,ai_search,container_instances,static_web_apps,automation,arc,virtual_desktop,deployments,deployment_stacks,api_management,logic_apps,event_grid}.rs` | one file per service |
| `src/headless.rs`, `src/app/headless.rs` | `nebaz services / ls / get`: a terminal-less `App`, the output contract, `skills/nebaz/SKILL.md` |
| `src/lazy.rs` | `Lazy`, `LazyMap`, `LazyStore`, epoch |
| `src/azure/cli_actions.rs` | the `C` catalogue: every copyable `az` command per type, tiers; the one file the guard lets spell a Connect / Change verb |
| `src/azure/nsg_eval.rs` | the network lens's evaluation: rule order, shadowing, layers, resolution |
| `src/azure/metrics.rs` | the metrics view's default sets, request builder, parsers and fetch |
| `src/azure/waf_metrics.rs` | the WAF view: split queries, action kinds, block rate, rule rows, policy → resource |
| `src/audit.rs`, `src/audit/checks.rs` | `@audit`: the finding row, `run`, and every check (pure, fixture-tested) |
| `src/azure/cache.rs` | the list cache |
| `src/sections.rs` | section descriptors and the section index |
| `src/commands.rs` | the command table: help rows, status-bar gates and hints, the `:` picker's rows |
| `src/cards.rs`, `docs/cards/` | the `i` info cards: sub-tab → card, the Markdown subset they use |
| `src/clipboard.rs` | OSC 52 + arboard |
| `tests/readonly_guard.rs` | the guard |
| `src/harness_tests/` | the offline wiring harness (`Harness`), its mocks and tests |
| `scripts/smoke.sh`, `scripts/smoke/` | the offline pty run and its fake `az` |

## Testing

Unit tests live next to the code (row parsing, section labels, the state
ladder, `for_arm_id`, the config example, auth classification, the
clipboard encoding). The read-only guard is an integration test under
`cargo test`. **The wiring harness** (`src/harness_tests/`, module doc
for the API) drives the real `App` offline: fixture subscriptions, a
dead endpoint, a credential that never yields a token (no network, no
`az`, every fetch stays in flight); a test opens a sub-tab, lands rows
as the current load's stream events, presses keys and asserts on the
state or a `TestBackend` frame. A wiring bug (a key, a jump, a stale
stream, a missing downcast arm) gets a harness test.
`scripts/smoke.sh` drives the binary in a pty with a fake
`az` and a dead endpoint and greps the screen (manual; needs python3).
Live behaviour is
checked by hand on a machine with `az` (this dev machine has none):
`docs/SPEC-v0.1.md` carries the tour checklist.

## Permissions

nebaz is read-only. `PERMISSIONS.md` names the one role and the ARM action
per service; the guard keeps it honest.
