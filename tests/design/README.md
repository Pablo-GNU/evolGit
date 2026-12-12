# EvolGit desktop design tests

These checks exercise the four standalone HTML boards in `design/evolgit-desktop/`. They check the offline prototype, not the behavior of a packaged EvolGit app.

## Run

Use Node.js 20 or newer and Chrome or Chromium. There are no npm dependencies or install steps. The browser runs headlessly with a fresh temporary profile. Set `CHROME_BIN` to an executable path if Chrome isn't found on PATH or in a standard Windows/macOS installation. Run these commands from the **repository root**:

```sh
node tests/design/run.mjs
node tests/design/run.mjs --list
node tests/design/run.mjs --only notifications-inbox
node tests/design/run.mjs --only commit-composer
node tests/design/run.mjs --only stash
node tests/design/run.mjs --only working-tree
node tests/design/run.mjs --only pull-request
node tests/design/run.mjs --only pr-editor
node tests/design/run.mjs --only server-view
node tests/design/run.mjs --only issue-actions
node tests/design/run.mjs --only capabilities
node tests/design/run.mjs --only pr-actions
node tests/design/run.mjs --only branches
node tests/design/run.mjs --only permissions
node tests/design/run.mjs --only issue-create
node tests/design/run.mjs --only context-menus
node tests/design/run.mjs --only avatars
node tests/design/run.mjs --only connections
node tests/design/run.mjs --only settings-overlay
node tests/design/run.mjs --only workbench --only settings --bail
node tests/design/specs/static-invariants.spec.mjs
node tests/design/tools/probe-settings-sandbox.mjs
```

Edit `design/evolgit-desktop/02-settings.html` as the source for Settings, then run `node tests/design/tools/sync-settings-embed.mjs` from the repository root. It regenerates the inert JSON in Workbench, Conflicts and Inbox. The static spec checks that all three copies match the source byte for byte.

A spec can also be run directly to see its individual PASS lines and diagnostics. The runner matches any repeated `--only` substring, runs specs sequentially, and prints each duration and a final summary. `--bail` stops after the first failure. The default per-spec timeout is 120 seconds; set `DESIGN_TEST_TIMEOUT_MS` to override it in milliseconds. Run browser specs one at a time. For the larger audits, use `DESIGN_TEST_TIMEOUT_MS=480000 node tests/design/run.mjs --only a11y-axe` (or replace the filter with `themes-contrast`).

## Coverage

| Spec | Checks |
| --- | --- |
| `static-invariants` | Manifest, shared theme and favicon, script syntax, offline-only assets and APIs, external-link rules, removed copy (including `Close tab` and `Custom hunk`) and root MIT license; no browser required. |
| `workbench-header-and-tabs` | Header alignment, global shortcuts, per-tab close targets and confirmations, neighbour focus, independent staging, and empty-state recovery; the one-line scrolling strip with the active tab in view and every tab keyboard reachable, `Ctrl+W` on a focused tab, and the close dialog's draft line only for a tab with a draft. |
| `workbench-open` | Recent status and tab reuse, path and worktree validation, simulated Browse, keyboard submission, and independent state in newly opened tabs. |
| `workbench-clone` | URL source, the disabled accounts source with its visible reason, destination validation, progress and reduced motion, Stop and demo outcomes, and opening successful clones. |
| `workbench-host-key` | First-time and changed SSH host keys from the Clone demo states: host, port, algorithm, SHA-256 fingerprint, environment and the `known_hosts` note; Reject focused by default, Escape as reject, polite announcements, focus return, and no way to accept a changed key. |
| `workbench-repos-and-refs` | Repo switching, independent staging, ref inspection, worktree roles, palette and diff keyboard behavior. |
| `workbench-visibility` | Tree menus, checked-out ref protection, hide/solo/show, group actions, Undo and per-repo state. |
| `workbench-chips-and-multiref` | Commit chips, focus and menus, shared state with the tree and independent actions on multiple refs on one commit. |
| `workbench-external-changes` | Demo menu and palette, terminal commits and branch deletion, coalesced updates and focus, drift and lock retries, missing/restored tabs, watching limits and F5. |
| `commit-composer` | Stable `Commit…` trigger and native commit editor, amend, command previews and options, hook outcomes and recovery, keyboard shortcuts and focus, live feedback, per-tab drafts and modal layout at 1440 × 900 and 1024 × 640. |
| `working-tree` | Responsive toolbar, file accordion and global diff layout, staging, inline per-hunk, per-file and bulk discard with a pointer-only double-click guard, exact paths and opt-in for untracked or staged-new deletion, Undo and invalidation, pending updates, drift and lock retries, keyboard palette and per-tab state. |
| `stash` | Repository-wide entries, composer drafts and command previews, Pop/Apply/Drop/Undo, conflicts and branch creation, keyboard palette, per-tab state, terminal changes, lock retries and narrow layout. |
| `pull-request` | Workbench entry points, templates and editor modes, request details and draft options, GitHub and Gitea creation, 403 recovery and web fallback, success and retry, independent repository drafts, focus and narrow layout. |
| `pr-editor` | Default Visual mode and per-tab Markdown drafts, exact source round trips and block-local edits, toolbar and shortcuts, template notes and raw blocks, paste/drop safety, provider payloads, and layout at 1440 × 900 and 1024 × 640. |
| `server-view` | Per-repository Workspace, Pull requests, Issues and Branches tabs; keyboard and palette; filters, counts and pagination; GitHub and Gitea details; first-load errors and retained 403 snapshots; rate reset, refresh, live updates and hostile long text at both viewport sizes. |
| `capabilities` | Per-repository Permissions dialog; role, token and PR readiness gates; explanations in the accessibility tree; live role downgrade and mergeability re-check. |
| `permissions` | Tab-row placement and styling, native dialog and focus, four accessible tables, selected-item reasons, live Demo updates, different repositories and five-theme axe. |
| `pr-actions` | Reviews, guarded merge and close, provider request previews and branch deletion defaults, stale confirmations, partial failure and retry, focus, independent repositories and responsive layout. |
| `issue-actions` | GitHub and Gitea Comment and Close/Reopen, Read and unknown capabilities, request previews, counts and filters, guarded confirmations and refusals, repository isolation and layout at both viewport sizes. |
| `branches` | Compact rows, selected detail and narrow Back; counts, filters and PR hand-off; guarded single and bulk deletes, provider refusals, refresh and Restore, accessible permission reasons and cached states. |
| `issue-create` | Entry points and gating, provider templates and exact editor round trips, replacement guard, metadata and provider requests, success, failure and retry, independent tab drafts and axe. |
| `context-menus` | Trusted native-menu suppression, object and text actions, disabled reasons, guarded writes, keyboard and pointer positioning, dismissal and focus, Settings overlay and five-theme axe. |
| `avatars` | Offline portraits and stable initials across boards, empty image alt text, unchanged accessible names and Tab stops, picture settings and fallback geometry, no network requests and five-theme contrast. |
| `notifications-global` | Global dialog, filters and keyboard, detail variants, provider controls and cross-repo navigation without staging changes. |
| `notifications-inbox` | Filters, read state, offline/stale handling, toast preview, Settings link and available/missing provider runs. |
| `settings` | Sections and deep links, Appearance groups and layout at 1440 × 900 and 1024 × 640, notification controls, Accounts and SSH previews, WSL fixtures, Stash and pull request defaults, absence of per-account pull request switches, shortcut search, and About. |
| `connections` | Provider cards, native add/edit/test guide, offline authentication and check results, token masking, clearing and leak checks, inline removal, capability and scope copy, Profile pictures and cache clear/refill, keyboard search and layout at 1440 × 900 and 1024 × 640. |
| `settings-auto-refresh` | Git deep link, matching keyboard-operable switches, polite updates, interval and watch-limit help, and Refresh shortcut search by action and key. |
| `settings-ca-trust` | Self-hosted guide and edit dialog: per-instance CA trust and fingerprints, replace/remove, check gating, URL changes that drop trust and credentials, and narrow layout. |
| `settings-overlay` | In-place Settings in Workbench, Conflicts and Inbox; real inputs, entry-point sections, drafts, focus and backdrop, all five themes applied live and kept on close, live avatars, `srcdoc` without a `src` URL, source and payload validation for ready/init and live messages, and standalone Workbench return. |
| `settings-deeplinks` | All nine Settings hashes on load and hashchange, Appearance fallback, scroll reset, and theme preservation. |
| `conflicts` | Editable full-file result, markers and staging, side choices, connectors, Base and source colors. |
| `conflicts-external-changes` | Disk-change status and write blocking, unedited reload, edited-result confirmation and focus, completed/aborted read-only states and themed navigation. |
| `hidden-attribute` | No `[hidden]` elements are rendered during demo events, Workbench dialogs and empty state, all nine Settings sections (including Connections and Profile pictures interactions), or Inbox selection and offline mode. |
| `themes-contrast` | Text contrast in all five themes across interaction states, including translucent backgrounds. |
| `a11y-axe` | Vendored axe-core audit of default and interactive board states in EvolGit and Latte, plus all five themes for Working tree, Connections and Profile pictures states and the Markdown editor and Visual link form; includes target size, color contrast and accessible input names. The file hash is checked first. |
| `a11y-tree` | Chrome accessibility roles, names, states, descriptions and live regions, including header shortcuts, dialogs, Clone progress, update chips, demo menus, the missing tab and panel, and external-change statuses. |
| `links-new-tab` | Direct-file links open exactly one new tab at the requested address without opener access; no provider contacted. |
| `layout` | Horizontal overflow on every board at 900 × 640, 1024 × 640 and 1280 × 720, plus Open, Clone, the empty Workbench, external-change popovers, Not found and the Replace dialog at 1024 × 640. |

Both audits cover Open with a focused Recent row and an invalid path; Clone in both source modes, with validation, in progress and on failure; close confirmation, empty Workbench and new tabs; the Settings connection list, guide (including CA trust, check success/failure, and edit), remove confirmation, Profile pictures and clear-cache confirmation; and WSL inventory with tool-owned distributions shown. External-change coverage includes the two status-chip popovers, the demo menu, Not found, Still busy with lock details, drift, the merge disk-change banner and Replace dialog, both read-only merge states, and Auto-refresh on and off.

Commit layout checks cover the compact trigger below history, modal viewport fit without page scrolling, Body height, overlap, clipping and scroll regions, visible Subject and primary action, and disclosures that open downward. The axe, contrast, accessibility-tree, layout and hidden-attribute specs exercise the trigger and the modal with local or published amend, skip confirmation, hook failure, a long-running hook, and the Advanced and Command disclosures. They also exercise the stash composer, detail, drop confirmation, conflict banner and branch form. Settings tests the default Drop confirmation and its switch locally; the standalone boards do not share that setting. They also exercise the pull request form with a template, rendered Visual description, Markdown editor, Visual link form, open Request details, 403 permission and push failures, existing and partial-success cards, an enabled Gitea form, and an unreadable template. Real Git, hook execution, signing, IME behavior and provider integration need the manual checklist.

The layout, hidden-attribute, accessibility-tree, axe and contrast audits also cover the Working tree by default, expanded and collapsed, plus inline file and bulk discard confirmations, the new-file deletion opt-in, the slice 5 disabled controls and the offline Undo strip. In Workbench, choose **Demo events › Toggle slice 5 availability** to see Stash and Discard disabled with visible reasons while staging remains available. Choose it again to return to the offline reference, whose Undo is not real Git recovery. In that reference, single staged-new and untracked files require an unchecked deletion opt-in; a whole-file addition patch cannot open deletion from its Discard hunk control. The focused spec also checks accessible confirm names, patch scope, exact patch and staged-state restoration, and that a later write invalidates Undo. Pointer clicks cannot retarget or confirm a pointer-opened review within 600 ms, and a blocked Confirm announces “Press again to confirm.” once. The pointer guard does not delay a deliberate keyboard Confirm (Enter or Space); focus starts on Cancel, where Enter closes the review without writing. The prototype has no public clock control; the spec does not wait 30 seconds to check expiry. Follow the [manual checklist](MANUAL-CHECKLIST.md) for real reverse-patch behavior and hunk identity after refresh.

The layout, hidden-attribute, accessibility-tree, axe and contrast audits also cover the PR list and detail, Issues, rate limiting, missing permission, loading, mixed portraits and initials in history, and pictures hidden. Axe and contrast cover those states in all five themes. All five audits also cover the open Permissions dialog, PR merge, review, close and denial states, the Branches list, single and bulk deletion review, and the Restore strip in all five themes. See the [S33 migration ledger](specs/MIGRATION-S33.md) for the relocated assertions. All five also cover issue Comment and Close panels, issue permission denials, and the Visual editor's refused-edit status in all five themes. The axe audit checks color contrast, target size and allowed ARIA attributes. Branch Restore is checked through a completed restore, not by waiting for expiry: the board has no public clock control.

The axe, contrast, hidden-attribute and layout audits also cover the Settings overlay in Workbench, Conflicts and Inbox in all five themes. The hosts load Settings from `srcdoc`, not a nested board URL, and send initial section, theme and picture settings only after the iframe signals readiness. Axe and contrast scan the host and Settings documents separately so origin isolation does not hide iframe results.

The standalone Settings board keeps the real, inert Workbench background on direct `file:` opens and on non-sandboxed origins. In the opaque HTTP canvas it uses only the native dim backdrop. The local sandbox probe uses opaque `file:` frames for the three overlay hosts and an opaque `about:srcdoc` frame for standalone Settings. It measures layout and scans both overlay documents with axe-core in all five themes at 1440 × 900 and 1024 × 640. It does not exercise the real canvas HTTP response headers.

## Read a failure

A failed spec prints its captured output, including the assertion and stack location. Rerun it with `--only` or run the spec directly. Contrast failures name the board, theme, state, selector, text and ratio. axe violations include the rule, affected runs and a sample selector; `incomplete` counts are review items, not automated passes or failures. A fixture-size change shouldn't fail the suite: totals are read from the initial page, and the tests compare deltas, identities, or restored state. A named fixture can still be required when it supplies an interaction the suite is meant to test (for example a branch and tag on the same commit).

The vendored axe-core is pinned. See [its refresh instructions](vendor/axe-core/README.md) to verify and update it. These checks do not replace a real screen reader, OS display testing, real Windows/WSL, provider integration, or installed-app testing. Use the [manual checklist](MANUAL-CHECKLIST.md) for those.
