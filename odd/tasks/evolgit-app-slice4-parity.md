# Slice 4 parity map — the board's Open, Clone, host-key and tab assertions against the app

Task [T14](evolgit-app-slice4.md#t14) of [the slice 4 tracker](evolgit-app-slice4.md). For every assertion of the four
executable contracts named in [S11](evolgit-app-slice4.md#s11) this map says what reproduces it in the app: a
`ui/scripts/*-check.mjs` scenario run against the mock build (`pnpm --dir ui build:mock`), a Vitest file in `ui/src`, or
the slice 4 screenshots (`ui/scripts/slice4-shots.mjs`). The status is one of:

- `reproduced` — an app check or unit test asserts the same observable behaviour on the app.
- `out of scope` — [S14](evolgit-app-slice4.md#s14) or [D16](evolgit-app-slice4.md#d16) leaves it to another row
  (palette, context menus, permissions, notifications, missing-repository state, demo scaffolding, staging).
- `deviation` — the board and the app differ; the entry names the difference and where it is recorded. The two
  deviations that kept [T14](evolgit-app-slice4.md#t14) open are fixed ([L18](evolgit-app-slice4.md#log)); what remains
  are the differences the app keeps on purpose.

The board writes a `PASS:` line per group of assertions; the rows below follow those groups and name the individual
assertions inside them. Repeated assertions that a check reproduces once (an empty `errors` array, a dialog being the
only modal) are named where they first appear.

## `tests/design/specs/workbench-open.spec.mjs`

| Assertion / test name | Reproduced by | Status |
| --- | --- | --- |
| Only one modal, titled "Open repository", from the header control | `open-check.mjs` — "opens as the only modal, titled Open repository, on the first enabled Recent row" | reproduced |
| The header control is the board's: `aria-haspopup`, `aria-controls`, `Control+O`, title, folder icon | `open-check.mjs` — "the header has the board's Open control instead of the old path form" | reproduced |
| Recent rows are unique name + path pairs, each with environment and path | `open-check.mjs` — "opens as the only modal …" (the mock's three pinned rows) | reproduced |
| Every enabled row reads `Open tab` for an open repository, `Closed` otherwise | `open-check.mjs` — "a repository open in a background tab reads Open tab in Recent" | reproduced |
| A row of a distribution that is not enabled is disabled, says `Distribution not enabled` and carries the themed `Enable in Settings` link | `open-check.mjs` — "a Recent row with a distribution that is not enabled is disabled and carries the link" (the app's link opens the Settings overlay on `#ssh-environments`; the board's `<a href="02-settings.html#ssh-environments">` is the same target in board form) | reproduced |
| Activating a Recent row of an open repository goes to its tab and adds none | `open-check.mjs` — "a repository open in a background tab reads Open tab in Recent" and "going to a repository open in a background tab focuses that tab and adds none" | reproduced |
| A ready path says `Ready to open` and enables `Open` | `open-check.mjs` — "the Location validation speaks every state of the board, politely and atomically" | reproduced |
| An already open path says `Already open` with `Go to tab` | `open-check.mjs` — "a repository that is already open says so and the button reads Go to tab" | reproduced |
| A subfolder says `Ready to open · Repository root: <root>` | `open-check.mjs` — "the Location validation …" | reproduced |
| Browse lists the board's folder fixtures (`Not a repository`, `Folder not found`) and fills the path | `open-check.mjs` — "Browse… is the native folder picker: it fills the path and validates it" | deviation — the board's `#open-folders` list does not exist in the app: the picker is the native folder dialog (recorded in T9) |
| An invalid path cannot be submitted, by Enter or by the button | `open-check.mjs` — "the Location validation …" | reproduced |
| A worktree folder says `Worktree of <repo> · opens the repository with this worktree selected` | `open-check.mjs` — "the Location validation …" (message) and `ui/src/view/worktrees.test.ts` — "selects the opened root, else the first non-bare worktree, else the first" (selection) | reproduced |
| The staging worktree opens as the working tree, not read-only history | `ui/src/view/worktrees.test.ts` — "selects the opened root …" plus `tabs-check.mjs` — "switching restores each tab's own worktree, changes, draft and environment" | reproduced |
| The `/mnt/c` path carries `Slow path · WSL access to mounted Windows drives can be slower.` | `open-check.mjs` — "the Location validation …" | reproduced |
| A distribution that is not enabled says `WSL · <distro> is not enabled.` with `Enable in Settings`, and its select option is disabled | `open-check.mjs` — "a distribution that is not enabled is refused, with the themed Enable in Settings link" | reproduced |
| Escape closes the dialog and returns focus to the control that opened it | `open-check.mjs` — "Escape closes the dialog and returns focus to the Open control" | reproduced |
| Opening a closed Recent row creates a tab whose history, diff, file and worktrees differ from the other tabs, and a same-named remote ref exists in two repositories | `tabs-check.mjs` — "switching restores each tab's own worktree, changes, draft and environment" (per-tab changes, worktree and draft) | reproduced for the tab boundary; the board's ref tree and revisions belong to rows 2–5, which this slice does not build |
| Hiding a remote branch through the ref tree's context menu, and that hidden state following the tab while cycling | — | out of scope — context menus are row `10a` ([S14](evolgit-app-slice4.md#s14)) and the app has no ref tree |
| Alt+PageUp/PageDown cycling keeps every other tab unchanged and adds no duplicate | `tabs-check.mjs` — "one line of tabs with horizontal scroll; arrows, Home/End and Alt+Page keys reach every tab" and "every open repository is one tab …" | reproduced |
| Open fits at 1024 × 640 with no horizontal overflow and no clipped control | `open-check.mjs` — "at 1024 × 640 the dialog fits with no clipped or overlapping controls" | reproduced |
| Enter submits a ready path and the repository opens | `open-check.mjs` — "Enter submits a ready path and the repository opens" | reproduced |
| The dialog keeps its tokens in every theme, with no page errors | `open-check.mjs` — "the dialog keeps its tokens in latte/evolgit" and the final `errors` assertion in every check script | reproduced |

## `tests/design/specs/workbench-clone.spec.mjs`

| Assertion / test name | Reproduced by | Status |
| --- | --- | --- |
| Only one modal, titled "Clone repository"; the header control's popup, controls, `Control+Shift+O` and title | `clone-check.mjs` — "the header carries the board's Clone control, and Ctrl+Shift+O opens its dialog" and "the dialog is the only modal, with the board's source tablist and its disabled accounts source" | reproduced |
| The source tablist: `From URL` selected, `From my accounts` present, disabled, out of the tab order, with its panel hidden | `clone-check.mjs` — "the dialog is the only modal …" | reproduced |
| The accounts reason reads `Unavailable until a connection exists` with its link | `clone-check.mjs` — "the dialog is the only modal …" (link text `Add a connection`) | deviation — the app opens the Settings overlay, which has no Accounts section yet; provider accounts are rows `6`/`6a` ([S14](evolgit-app-slice4.md#s14)) |
| The four URL forms read into Host, Owner / repository and Transport, with the HTTP warning | `clone-check.mjs` — "it reads the board's four URL forms into Host, Owner / repository and Transport" | reproduced |
| A URL with spaces is refused in the board's words, the facts hide and the button disables | `clone-check.mjs` — "it reads the board's four URL forms …" | reproduced |
| A disabled source tab cannot take focus with ArrowRight | `clone-check.mjs` — "the dialog is the only modal …" | reproduced |
| Browse… lists destinations and names the folder the URL creates | `clone-check.mjs` — "Browse… is the native folder picker: the picked folder holds the clone the URL names" | deviation — the board's `#clone-folders` list does not exist in the app: the picker is the native folder dialog (recorded in T10) |
| The environment select lists the host and the distributions, a not-enabled one disabled | `clone-check.mjs` — "the destination speaks the board's states, one muted keys line and the not-enabled note" | reproduced (the mock's distribution names differ from the board's fixture; the state is the same) |
| `#clone-environment-settings` names the distribution and links to Settings › SSH & Environments | `clone-check.mjs` — "the destination speaks the board's states …" | reproduced |
| The single muted `Uses the SSH keys and credentials of <environment>` line, and nothing else about keys or credentials | `clone-check.mjs` — "the destination speaks the board's states …" | reproduced |
| `Destination available.` for a destination Git can create | `clone-check.mjs` — "the destination speaks the board's states …" | reproduced |
| `Folder exists and is not empty · Nothing is overwritten.` | `clone-check.mjs` — "the destination speaks the board's states …" | reproduced |
| An absolute Windows path with invalid characters is refused | `clone-check.mjs` — "the destination speaks the board's states …" | reproduced |
| `Parent folder is missing · It will be created.` | `clone-check.mjs` — "the destination speaks the board's states, one muted keys line and the not-enabled note" (`/demo/missing/clone-target`); `ui/src/view/clone-dialog.test.ts` — "speaks every destination state of the board, and only enables a clone it can describe" | reproduced (the mock answers a folder inside `/demo/missing` as missing, as the real check does) |
| The `/mnt/c` destination carries the slow-path line | `clone-check.mjs` — "the destination speaks the board's states …" | reproduced |
| A destination in a distribution that is not enabled is refused with its themed link | `clone-check.mjs` — "the destination speaks the board's states …" | reproduced |
| `Already cloned here` with the button reading `Open`, and submitting it opens that clone without cloning again | `clone-check.mjs` — "Already cloned here: the destination holds that clone, and Open shows it without cloning" (both the first Open and the second, which goes to that tab and adds none); `ui/src/view/clone-dialog.test.ts` — "speaks every destination state of the board …" (the state, the `Open` label and that it survives a failure of the source); `src-tauri/src/ipc/tests.rs` — "a clone destination that already holds that clone answers already_cloned" (the read-only, native decision) | reproduced on the native route ([L18](evolgit-app-slice4.md#log)). A destination inside an enabled distribution keeps the refusal below, because the agent's read-only probes report no remote |
| The board's `Demo outcome` selector in the footer | — | out of scope — demo scaffolding that never ships ([S11](evolgit-app-slice4.md#s11)) |
| A successful clone opens a new tab, selects it and focuses it, announces `Cloned <name> to <path>` politely, and adds it to Open Recent | `clone-check.mjs` — "cloned: the dialog closes, the new repository is shown and its path is announced" (tab, selection, the selected tab's focus, `#status` role and text) and `open-check.mjs` — "a repository open in a background tab reads Open tab in Recent" (the Recent row) | reproduced ([L18](evolgit-app-slice4.md#log)) |
| An authentication failure keeps every input, says what happened and offers the next step and `Try again` | `clone-check.mjs` — "a failed clone keeps the inputs, explains what happened and holds Try again for 600 ms" | reproduced |
| A network failure keeps every input, says `Network unreachable. Check your connection, then try again.` and offers `Try again` | `clone-check.mjs` — the same scenario (`/network/` URL), `ui/src/ipc/mock-clone.test.ts` — "keeps every input of a refused clone and its typed failure" | reproduced (the mock scenario was added by T14) |
| A not-found failure keeps every input and says `Repository not found or no access. …` | `clone-check.mjs` — the same scenario | reproduced |
| An early `Try again` during the 600 ms cooldown keeps the failure and starts nothing | `clone-check.mjs` — the same scenario (M2) | reproduced |
| Progress: `#clone-milestone` is a polite status, the meter shows, and only milestones are announced | `clone-check.mjs` — "progress rises through Git's phases and only its milestones are announced" | reproduced |
| The milestones are `Counting objects`, `Receiving objects`, `Resolving deltas` | `clone-check.mjs` — the same scenario | deviation — the app also announces Git's real `Updating files` (and can announce `Compressing objects`), which the board's demo does not draw (`ui/src/view/clone-dialog.ts:269-278`); recorded in [L17](evolgit-app-slice4.md#log), no fix needed |
| The meter starts at 0 and only increases | `clone-check.mjs` — the same scenario (non-decreasing) | reproduced |
| Stop labels the result `Clone stopped`, clears the milestone, keeps every input and re-enables the same clone | `clone-check.mjs` — "Stop says what it left at the destination, keeps every input and respects reduced motion" | reproduced |
| Escape during progress stops the clone and keeps the dialog open | `clone-check.mjs` — the same scenario | reproduced |
| Reduced motion disables the meter animation | `clone-check.mjs` — the same scenario | reproduced |
| The dialog fits at 1024 × 640 and keeps its tokens in every theme | `clone-check.mjs` — "at 1024 × 640 the dialog fits …", "the dialog keeps its tokens in latte/evolgit" | reproduced |

## `tests/design/specs/workbench-header-and-tabs.spec.mjs`

| Assertion / test name | Reproduced by | Status |
| --- | --- | --- |
| Open and Clone share the main header band with the other global actions | `open-check.mjs` and `clone-check.mjs` — their header-control scenarios | out of scope for the band's full set — the app has no palette or Notifications control; those rows ([S14](evolgit-app-slice4.md#s14), [D16](evolgit-app-slice4.md#d16)) own them. Open, Clone and Settings are in the band |
| Ctrl+O opens Open and Ctrl+Shift+O opens Clone, one modal at a time, Escape returns focus to the control | `open-check.mjs` — "Ctrl+O opens the dialog, and never over another dialog or while a repository opens"; `clone-check.mjs` — "the header carries the board's Clone control …" | reproduced |
| Ctrl+P / Ctrl+Alt+P opens the palette and its shortcut returns focus | — | out of scope — the palette is row `4` ([D16](evolgit-app-slice4.md#d16)) |
| Alt+N opens Notifications and returns focus | — | out of scope — notifications are another row ([S14](evolgit-app-slice4.md#s14)) |
| The strip holds only a tab and its adjacent close control per repository, and no generic "Close tab" control | `tabs-check.mjs` — "every open repository is one tab with an adjacent close button, and the newest is selected and focused" | reproduced |
| The close control is a 26 × 26 px button beside (never inside) the tab, with the tab's roving tabindex | `tabs-check.mjs` — the same scenario | reproduced |
| Alt+PageDown/Alt+PageUp from a close control move to the next/previous tab | `tabs-check.mjs` — "one line of tabs with horizontal scroll …" | reproduced |
| The close confirmation repeats the board's copy: title, disk line, changed files, paused merge | `tabs-check.mjs` — "the close confirmation copies the board: title, the disk line, the changed files and the paused merge" | reproduced |
| Escape closes the confirmation and restores focus to the close control that opened it | `tabs-check.mjs` — the same scenario | reproduced |
| A tab with no changes and no paused merge shows only the disk line | `tabs-check.mjs` — the same scenario | reproduced |
| Staging a hunk in one tab survives closing another tab | — | out of scope — this slice never stages ([S14](evolgit-app-slice4.md#s14)); the tab-boundary part is `tabs-check.mjs` — "switching restores each tab's own …" |
| Delete on a focused tab opens the confirmation; Cancel is focused and Enter on Cancel keeps every tab | `tabs-check.mjs` — "Delete and Ctrl+W open the same confirmation, and Escape/Cancel restore the control that opened it" | reproduced |
| Tab to the confirm button, Enter closes only that tab, and the neighbour is selected and focused | `tabs-check.mjs` — "a confirmed close removes only that tab, selects the neighbour and finally shows the empty state" | reproduced |
| A refused close keeps the tab and the same close waits 600 ms (M2) | `tabs-check.mjs` — "a refused close is reported in context, the tab stays, and the same close waits 600 ms (M2)" | reproduced |
| Closing the last tabs one by one reaches the empty state, "No repository open", focus on `#empty-open` | `tabs-check.mjs` — "no tab open shows the board's empty state, with Open and Clone" and "a confirmed close … finally shows the empty state" | reproduced (the heading is the app's `h2`, recorded in T12) |
| `#empty-clone` and `#empty-open` open their dialogs and give focus back | `tabs-check.mjs` — "no tab open shows the board's empty state, with Open and Clone" | reproduced |
| Reopening a closed repository from Recent reads `Closed`, adds one focused tab and renders its diff | `open-check.mjs` — "Enter submits a ready path and the repository opens" and "a repository open in a background tab reads Open tab in Recent"; `tabs-check.mjs` — "switching restores each tab's own …" (`#main` content) | reproduced |
| The palette's `Repository: Close current` opens the same confirmation | — | out of scope — palette row `4` ([D16](evolgit-app-slice4.md#d16)) |
| Ctrl+, opens the themed Settings, focuses it, never navigates, and Escape returns focus | `tabs-check.mjs` — "Ctrl+, opens the themed Settings overlay and Escape returns focus to the header" | reproduced (the board's overlay is an iframe of `02-settings.html`; the app renders the same sections in an in-app dialog, a structural difference with no visual state) |
| The strip is one line, `nowrap`, with horizontal scroll and no tab limit | `tabs-check.mjs` — "one line of tabs with horizontal scroll …" | reproduced |
| One tab is in the tab order; every tab's `aria-keyshortcuts` and title carry `Control+W` | `tabs-check.mjs` — the same scenario | reproduced |
| Home/End and Alt+PageUp/PageDown reveal the selected tab, and a focused off-screen tab is revealed | `tabs-check.mjs` — "one line of tabs with horizontal scroll …" and "the active tab is scrolled into view when the strip changes selection" | reproduced |
| Ctrl+W opens the same confirmation, and the draft line shows only for the tab with a draft | `tabs-check.mjs` — "Ctrl+W opens the same confirmation and the draft line shows only for the tab with a draft" and "the draft line shows only for a tab with a draft, and closing that tab discards it" | reproduced |

## `tests/design/specs/workbench-host-key.spec.mjs`

| Assertion / test name | Reproduced by | Status |
| --- | --- | --- |
| Both host-key screens are reachable from the Clone dialog's offline demo states | — | out of scope — the board's `Demo outcome` selector is scaffolding; the app reaches the same states through the mock's `/hostkey/` and `/changedkey/` URL segments (`ui/src/ipc/mock-clone.ts`) |
| An unknown key opens a modal confirmation over the Clone dialog with Host, Port, Key algorithm, SHA-256 fingerprint, Environment, the copy, the write note and Reject focused | `host-key-check.mjs` — "the confirmation shows host, port, algorithm, SHA-256 fingerprint and the destination environment" | reproduced |
| The confirmation is announced politely once, and the failed clone keeps its result and `Try again` | `host-key-check.mjs` — the same scenario and "the confirmation and its rejection are announced politely, once each" | reproduced |
| Escape rejects, announces politely, restores focus to the Clone control and leaves the clone retryable | `host-key-check.mjs` — "Escape and Reject keep the key untrusted, restore focus and leave the clone retryable" | reproduced |
| Accept is an explicit action, carries the key that was shown, announces the acceptance and retries the clone | `host-key-check.mjs` — "Accept is explicit and guarded, carries the key shown and retries that clone" | reproduced |
| A changed key cannot be accepted by any route (click, pointer, `requestSubmit`, a dispatched submit, a focused button) | `host-key-check.mjs` — "a changed host key cannot be accepted by any route of the screen" and "a changed host key accepts nothing from a click, a submit or a focused Accept" | reproduced |
| A changed key's screen offers Reject only and stays rejectable | `host-key-check.mjs` — "a changed host key cannot be accepted by any route of the screen" | reproduced |
| A refused `known_hosts` write is reported in the Clone dialog and the clone stays retryable (the backend's own state) | `host-key-check.mjs` — "a refused known_hosts write is reported in the Clone dialog and the clone stays retryable" | reproduced |
| The confirmation fits at 1024 × 640 and keeps its tokens in every theme | `host-key-check.mjs` — "the confirmation fits …", "the confirmation keeps its tokens in latte/macchiato" | reproduced |
| The board's environment fixture (`Windows`) | `host-key-check.mjs` — the app names the real destination environment (`Linux` on a Linux host) | deviation — recorded in [L16](evolgit-app-slice4.md#log): the real environment is shown instead of the board's stand-in fixture |

## Deviations this map found

New in [L17](evolgit-app-slice4.md#log) and **fixed** in the [T14](evolgit-app-slice4.md#t14) app fixes
([L18](evolgit-app-slice4.md#log)) — they no longer keep T14 open:

1. **`Already cloned here` / `Open` is not implemented** — `ui/src/view/clone-dialog.ts` (the label was only
   `Clone`/`Try again`) and `:241-246` (a repository destination was always refused). Board:
   `design/evolgit-desktop/01-workbench.html:9565`, `:9578-9579`; [S11](evolgit-app-slice4.md#s11) footer labels and
   [T10](evolgit-app-slice4.md#t10). Fixed: `check_location` carries the Clone dialog's URL, the native backend reads
   the destination's `origin` remote read-only and answers `alreadyCloned`, and the app offers the clone with `Open`.
2. **A successful clone loses the new tab's focus** — `ui/src/components/clone-dialog.ts` closed the dialog before
   `onCloned`, so the dialog's `close` event put focus back on `#clone-repository` after `showActive(true)` in
   `ui/src/app.ts` focused the tab. Board assertion: `workbench-clone.spec.mjs` — "successful clone opens and focuses a
   new tab"; [T10](evolgit-app-slice4.md#t10). Fixed: the `cloned` outcome no longer returns the focus to the opener.

Recorded without an app fix:

3. `Already cloned here` is answered on the native route only. A destination inside an enabled distribution keeps
   `Folder exists and is not empty · Nothing is overwritten.`, because the agent's read-only probes
   (`open_repository`, `path_state`, protocol 4) report no remote; a protocol change was out of scope, so the agent
   protocol stays 4 ([L18](evolgit-app-slice4.md#log)).
4. The app announces Git's real extra phases (`Updating files`, and `Compressing objects` when Git prints it) beyond
   the board's three (`ui/src/view/clone-dialog.ts:269-278`).
5. The board always shows the `#clone-environment-settings` note because its fixture names a disabled distribution;
   the app shows it only when the chosen environment is a distribution that is not enabled.
6. The app's `.control` sets `white-space: nowrap` where the board's controls do not; no text wraps in these states.
7. The app's `.repo-tab-close` has `padding: 0` where the board's has `padding: 3px 9px`; both are 26 × 26 px and the
   icon is centred in both.
8. The app names the host environment by the path form: on a Linux host the tab and the credentials line say `Linux`
   where the board's fixture says `Windows` (the same difference already recorded for the host-key screen in L16).
9. The app's body has a 900 px minimum width (`ui/src/styles/app.css:5`), so below 900 px the document scrolls where
   the board is fluid; the strip itself scrolls and keeps every tab reachable on both.
10. Opening a clone that is already open announces `Switched to <name>.`, where the board's Open dialog would read
    `Go to tab`; the tab itself is the same one, selected and focused.
