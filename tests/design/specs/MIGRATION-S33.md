# S33 assertion migration

Line numbers in the left column refer to the specs before migration. Unlisted action outcomes, request bodies, keyboard and pointer guards, focus assertions, counts, and repository isolation checks are unchanged.

| Before | After |
| --- | --- |
| `capabilities.spec.mjs:67–81` — the closed disclosure summary is visible, the open summary says “Your access” and expands downward, and hidden rows are absent from Chrome’s accessibility tree | The Permissions button is visible, the dialog starts closed, the named title appears on opening, and the repository permission row is exposed only while open. Disclosure wording/downward expansion no longer applies to a modal; `permissions.spec.mjs` verifies its placement, modal semantics, focus and dismissal. |
| `capabilities.spec.mjs:82–89` — chip and flat-list state, icon and reason | The dialog role chip and area-specific Permission/State/Reason cells; the state and hidden icon still agree, and the reason is checked against the same expectation. Provider role name `Read` replaces `Read only`; the write-denial reason remains unchanged. |
| `capabilities.spec.mjs:90–94` — expanded rows are exposed, Space on summary collapses and hides them | Open dialog rows are exposed; full Space on Close dismisses the modal and removes them from the accessibility tree. |
| `capabilities.spec.mjs:100,105,131` — GitHub and Gitea Write rows, create/approve/merge states, own-PR and required-check reasons | Same states and reasons in Pull requests, and `Create pull requests` in Repository. |
| `capabilities.spec.mjs:141–142` — Read role denies five PR operations, create PR, delete branch, comment and close issues | Pull requests’ `Approve`, `Request changes`, `Comment`, `Merge` and `Close`; Repository `Create pull requests`; Branches `Delete branch` on a non-default branch; Issues `Comment` and `Close`. Each table must contain the same role denial. |
| `capabilities.spec.mjs:190,197,206,223,230,239,243` — merge unknown, denied, downgraded, computing, granted, computing again and unchecked | Same states and reasons in Pull requests’ `Merge` row. |
| `pr-actions.spec.mjs:205–207` — flat-list Merge 405 denial | Pull requests’ `Merge` state is `Denied` with the exact 405 reason. |
| `issue-actions.spec.mjs:59–62,68,72,86,102,113,118–119` — summary, provider role badge, Comment unknown/granted, Reopen granted and Read Comment/Close denied | Open Permissions, check its Write or Read chip, compare Issues’ `Comment`, `Reopen`, and `Close` cells (including the Read author-exception reason), then close. The provider check is unchanged. |
| `issue-actions.spec.mjs:168,174,207` — unchecked Close and later token, provider-refusal or Read denial | Issues’ `Close` has the same state and reason before and after the operation or downgrade. |
| `branches.spec.mjs:31–32,50,52–55` — counts transition, last commit and author, worktree note and PR chip in list rows | Select the same branches and check `Computing…`, settled counts, commit and author, worktree note, and the exact chip and PR navigation in the detail pane. The row still carries `Not merged`. |
| `branches.spec.mjs:68,74` — stale label and counts used by Ahead sort in their rows | Select the stale or ahead branch and check the same facts in the detail pane before testing sort. |
| `branches.spec.mjs:81–90` — default/protected and unknown Delete, and Create PR shows exact remote head, base and return focus | Select each branch and exercise its `#branch-detail-…` action. The disabled default/protected controls still block review; Create shows the same head and base, and Back focuses the detail Create button. |
| `branches.spec.mjs:94,100–101,117,129,139` — open the row Delete control, and focus it after Escape | Open Delete for the same selected branch in the detail pane; Escape returns to that control. The original confirmation, write and refusal assertions still apply. |
| `branches.spec.mjs:175–183` — denied Delete in both row and detail, enabled Delete in another row, denial in Your access and Chrome AX | Check refusal once in the detail; select the other branch to check its enabled detail control. Permissions’ `Delete branch` row and accessible text carry the refusal. Duplicate row control no longer exists; the compact-row scenarios assert no nested controls. |
| `branches.spec.mjs:197` — inspect the denied row Delete during bulk 403 | After checking the bulk choice and Settings link, dismiss the review and check the same disabled Delete and token reason in the selected branch detail. |
| `branches.spec.mjs:217–221` — unavailable counts and retry in row, recovery focuses row | Retry in detail, same visible and accessible Retry name and count recovery; focus moves to Delete in that detail when Retry disappears. The old row Retry target no longer exists. |
| `branches.spec.mjs:247` — no Delete row control on initial 403 without snapshot | No branch detail Delete on that initial 403. |
| `branches.spec.mjs:258–264` — Read role, view granted, bulk and row writes disabled with reason | Dialog role and Branches’ `View branches` grant; bulk and selected-branch writes remain disabled and inert. Default Delete now explains the stronger default-branch rule; non-default Delete, Create PR and bulk Delete still explain Read access. |
| `branches.spec.mjs:268,279–280,291–294` — select no row before acting on its Delete/confirm; focus returns to row Delete; two-width layout | Select each required branch before opening the same action and check detail Delete focus. Check list and detail layout separately; at narrow width return to the list via Back before invoking bulk. |
| `a11y-tree.spec.mjs:304,313,328–329`, shared state setups originally in `lib/helpers.mjs:397,406,408` — expanded native disclosure, PR actions, branch controls/chip in rows, branch review and Restore via row Delete | Exercise the named Permissions dialog/table/row header, then close it and check the same PR controls. Check the same branch controls and PR chip via selection. The same five audit consumers set up the Permissions dialog and open the branch review and Restore from detail. |

| `a11y-tree.spec.mjs:90–96` — visibility menu named for a ref, with enabled Hide and disabled Show all | Full Shift+F10 exposes one `Ref tree` menu with a named ref-visibility group. The same accessible action states, real Hide activation and live status are asserted. |

The `run.mjs` runner discovers `*.spec.mjs` automatically; shared setup modules in the specs directory are not spec entries.

## Confirmation and Demo inventory follow-up

| Before | After |
| --- | --- |
| `workbench-header-and-tabs.spec.mjs:98–100` — Enter immediately closes the tab opened via Delete | `workbench-header-and-tabs.spec.mjs:98–109` — Enter on initially focused Cancel keeps all tabs and returns focus to the tab’s Close control. Reopen, Tab to Confirm, and press Enter again to close only that tab. |
| `workbench-header-and-tabs.spec.mjs:108,115–116` — Enter immediately confirms Close from the tab strip or palette | `workbench-header-and-tabs.spec.mjs:117–120,126–130` — both paths start on Cancel; Tab to Confirm before the next Enter. |
| `issue-create.spec.mjs:110,112–115` — immediate pointer and keyboard activation refuse Replace; Enter works after a wait | `issue-create.spec.mjs:113–124` — immediate pointer refusal is unchanged. Enter repeat and carry-over from the title are refused; fresh Enter on Replace works without waiting. |
| `issue-create.spec.mjs:181,208–212` — pointer submits and retries a 404 or 422 | `issue-create.spec.mjs:216–222,245–258` — retain the immediate pointer refusal, hold Enter from the title through the failed write, then refuse CDP repeat and carry-over on Submit after 600 ms. A later deliberate Enter creates one issue. |
| `workbench-external-changes.spec.mjs:68,74–75` — Demo menu and palette compare against the original ordered inventory | `workbench-external-changes.spec.mjs:24–25,70,75–76` — both ordered lists include `Server: token cannot create issues`, `Server: issues disabled`, `Server: issue title rejected`, and `Issue: template unreadable` before Pictures. These remain Demo scaffolding. |
| `context-menus.spec.mjs:142–148,185–186` — a menu action opens the confirmation without writing | `context-menus.spec.mjs:168–181,218–220` — Enter held across menu activation and focus changes leaves Drop stash, repository close and issue close open and writes nothing. A real double-click on the repository Close menu item leaves its confirmation open on Cancel. |
| `context-menus.spec.mjs:210` — two ordinary clicks on a menu item leave branch deletion unconfirmed | `context-menus.spec.mjs:280–283` — a real pointer double-click still leaves the branch review open on Cancel. |

New verifier regressions:

- `issue-create.spec.mjs:180–204`: Gitea **Read again** preserves the selected labels and request IDs; unreachable and rate-limited Create attempts preserve the draft and issue count and announce the refusal once.
- `context-menus.spec.mjs:110–115,153–158,233–269`: a failed copy announces “Could not copy”; an updated patch closes its hunk menu without further input; Create 410 denies Create, Comment, Close and Reopen across controls, menus and Permissions without affecting the other repository.

## Unified activation policy

An early pointer confirmation of a destructive or overwriting action publishes one polite “Press again to confirm.” per panel opening. Early Retry and Submit after a failure are silent; the note remains and nothing is written.

| Before | After |
| --- | --- |
| `pull-request.spec.mjs:267` — click Replace immediately | `pull-request.spec.mjs:267–281` — two early clicks preserve the description and publish one hint. Repeated Enter and Enter carried over from Title also preserve it; fresh Enter applies the template. |
| `pull-request.spec.mjs:361` — immediately retry the rejected push at 1440 × 900 | `pull-request.spec.mjs:344–355,383–386` — early pointer Retry, rapid Enter/Ctrl+Enter on Submit, and rapid double Enter starting on Retry create nothing. A delayed Retry creates exactly one PR at either viewport. |
| `pull-request.spec.mjs` — no PR title-rejection case | `pull-request.spec.mjs:391–411` — the 422 Demo shows the failure and edit hint, keeps Submit disabled after the cooldown, and creates one PR after the title changes. |
| `pull-request.spec.mjs:401` — immediately retry the failed reviewer | `pull-request.spec.mjs:445–448` — an early click leaves the failure intact with no announcement; delayed Retry adds the reviewer without duplicating the PR. |
| `pr-editor.spec.mjs:414,416` — immediately click Replace for both template changes and resets | `pr-editor.spec.mjs:414–423` — each panel preserves the draft and announces one hint for two early clicks; a delayed click applies the template in both editor modes. |
| `branches.spec.mjs:187,207` — Retry immediately opens the next review | `branches.spec.mjs:46–51,193,213` — early Retry is silent and leaves the note. Delayed Retry opens a fresh review with the changed SHA or the remaining branch. |
| `working-tree.spec.mjs:610,638` — immediate Retry after file/hunk drift | `working-tree.spec.mjs:603–608,616–617,645–647` — early Retry leaves the note without announcing again; delayed Retry opens the same file or hunk's refreshed review without discarding it. |
| `working-tree.spec.mjs:655–656,671,682,689` — Retry immediately after lock exhaustion or refreshed drift | `working-tree.spec.mjs:663–665,679–680,691–692,699–700` — early Retry is inert; the delayed attempt still runs the newly armed lock pipeline, opens a fresh bulk review after drift, or preserves the destructive opt-in as applicable. |
| `commit-composer.spec.mjs:325–326` — immediately retry failed hooks | `commit-composer.spec.mjs:325–329` — early pointer Retry keeps the failure and commit count with no announcement; delayed keyboard Retry runs both hooks. |
| `conflicts-external-changes.spec.mjs:92–95,106` — no live region in Replace; direct keyboard Replace | `conflicts-external-changes.spec.mjs:92–94,105–110` — only the polite hint is live; two early clicks preserve the edit and announce exactly once, then fresh Enter restores the disk version. |
| `conflicts.spec.mjs` — no edited disk-reload activation regression | `conflicts.spec.mjs:44–87` — Replace refuses repeated Enter after Tab, Space carried over from Cancel, and early clicks; fresh Enter applies the disk version; Cancel and Keep remain immediate. |
| `issue-create.spec.mjs:210,220,249–258` — 422 leaves Submit enabled and tests correction after the first blocked retry | `issue-create.spec.mjs:210,220–221,250–265` — 422 exposes the edit hint and keeps Submit disabled even after the cooldown. Changing the title enables Submit, held/carry-over Enter still cannot create, and a fresh Enter creates one issue. |
| `context-menus.spec.mjs:81,169–176,218–220` — held Enter leaves the review open | `context-menus.spec.mjs:76–88,180–187,229–232` — held Enter cannot Confirm, even if focused there; on Cancel it closes the review without writing. |
| `context-menus.spec.mjs:146` — menu-opened Discard preserves the patch until Escape | `context-menus.spec.mjs:149–157` — early Confirm clicks publish one hint; immediate pointer Cancel still closes the review and the patch remains unchanged. |
| `context-menus.spec.mjs:299` — outside click dismisses the menu and opens Permissions | `context-menus.spec.mjs:311–318` — the click only dismisses the menu. A separate outside double-click on Stage all also dismisses without staging or announcing. |
| `workbench-external-changes.spec.mjs:15,70,75–76` — original ordered Demo and palette inventories | `workbench-external-changes.spec.mjs:15–16,71,76–77` — both Chrome-observed lists add `Pull request: title rejected` after `Pull request: creation failed` and before `Template unreadable`. |

Unchanged out-of-scope failure: `workbench-external-changes.spec.mjs:210` → `:211` still expects the immediate Retry after a persistent Git lock to increase the staged count. In Chrome the count did not increase; the Retry was inside the new cooldown.

## Document input gate, keyed cooldown and per-attempt hints

This follow-up supersedes the earlier one-hint-per-panel rule and resolves the persistent-lock Retry entry above. A real held key is tested with CDP `autoRepeat` or a Space release after moving focus. A fresh key press is not a repeat. The 599/601 ms checks pin only the page’s monotonic reading; Chrome still dispatches real keyboard and pointer input and runs its timers normally.

| Before | After |
| --- | --- |
| `pr-actions.spec.mjs:178` — one hint per double-click | `pr-actions.spec.mjs:178–182` — two early clicks publish two polite hints; PR stays open until fresh Enter merges it. |
| `issue-actions.spec.mjs:135` — one hint per double-click | `issue-actions.spec.mjs:136–139` — two polite hints; issue stays open until fresh Enter closes it. |
| `issue-actions.spec.mjs:148–152` — immediate reopening after a stale refusal, then reopening after refresh | `issue-actions.spec.mjs:149–159` — silent early attempts leave the issue open after each refusal; delayed attempts reach the next review and eventually close the unchanged issue. |
| `branches.spec.mjs:154` — one hint per double-click | `branches.spec.mjs:154–158` — two polite hints, then fresh Enter deletes the branch and still offers Restore. |
| `context-menus.spec.mjs:152,157` — one hint for the two early Discard clicks, Cancel keeps the patch | `context-menus.spec.mjs:152–158,171–174` — two polite hints and Cancel still keeps the patch; a delayed pointer Confirm on the updated hunk discards it. |
| `working-tree.spec.mjs:252` — one hint for the two blocked Confirm clicks | `working-tree.spec.mjs:246–267` — two polite hints and the patch is unchanged; keyboard retargeting is still immediate and a later pointer Confirm writes and offers Undo. |
| `commit-composer.spec.mjs:292–294` — Skip recovery opens immediately after pre-commit failure | `commit-composer.spec.mjs:313–318` — early activation is silent and leaves history and confirmation unchanged; delayed activation opens the same Skip review. |
| `workbench-external-changes.spec.mjs:178` — the immediate second click stages a reviewed file/hunk after drift | `workbench-external-changes.spec.mjs:178–183` — early staging is silent and inert; a delayed deliberate attempt stages the refreshed file/hunk. |
| `workbench-external-changes.spec.mjs:209–211` — immediate Retry after the persistent lock stages the file | `workbench-external-changes.spec.mjs:213–220` — early Retry is silent and preserves Still busy and the index; delayed Retry stages the file. |

New verifier regressions:

- `notifications-global.spec.mjs:101–119`: Enter held from the Notifications header cannot activate Mark all read; the unread list and badge are unchanged. Fresh Enter marks all read.
- `conflicts.spec.mjs:44–73`: held Enter and Space from Ours cannot select Theirs or Both; fresh Enter changes the pressed choice and resolution immediately.
- `pr-actions.spec.mjs:186–212`: persistent lock exhaustion leaves the PR open. At 599 ms, Merge cannot reopen from either the control (silent) or the app menu (one polite wait message); both routes reopen at 601 ms and the reviewed Merge succeeds.
- `stash.spec.mjs:215–229`: conflicting Pop keeps the stash and offers resolution; an early Pop is silent and inert, and a delayed Pop restores files and removes the entry.
- `branches.spec.mjs:199–212`: Delete after stale refusal cannot open at 599 ms; at 601 ms it opens a review of the new SHA and can delete the branch.
- `issue-create.spec.mjs:270–293` and `pull-request.spec.mjs:413–436`: valid title B cannot submit at 599 ms after title A is rejected, but reaches the provider at 601 ms and is rejected too. Returning to A after both cooldowns remains blocked. Title C creates exactly one item.
- `commit-composer.spec.mjs:228–246`: two early Amend clicks leave HEAD intact and publish one polite hint per attempt; fresh Enter works. Ordinary Commit works on the first pointer click.

Observed Chrome failures outside the authorized assertion replacements (kept as written):

| Assertion | Expected | Observed |
| --- | --- | --- |
| `branches.spec.mjs:251` (assertion at `:32`) | Bulk review reopens with Cancel focused immediately after a partial 422 | The review did not focus Cancel; the failed branch is still in cooldown. |
| `context-menus.spec.mjs:89` (callers `:185`, `:234`) | Repeated Enter activates Cancel | The review stayed open; the repeat was ignored. |
| `commit-composer.spec.mjs:180` (assertion at `:74`), `:512` | Button or Ctrl+Enter immediately reopens the native modal after a refused commit | The modal remained closed. |
| `commit-composer.spec.mjs:634` | Immediate Skip after hook failure shows “Skip hooks for this commit?” at both widths | Confirmation text was empty. |
| `issue-create.spec.mjs:121` | The off-target follow-up Enter leaves the edited description intact (GitHub and Gitea) | The second non-repeat CDP keydown applied the chosen template. |
| `issue-create.spec.mjs:263` | The off-target follow-up Enter leaves the issue count at 8 (404 and 422) | The second non-repeat CDP keydown submitted, increasing the count to 9. |
| `pull-request.spec.mjs:271,280` | One polite hint for two clicks, and no replacement from the follow-up Enter | Markdown run observed two hints; Visual run sent a second non-repeat CDP keydown and replaced the draft with the Summary template. |
| `pr-editor.spec.mjs:418` | One polite hint for two early Reset clicks in both modes | Two polite hints in both modes. |
| `static-invariants.spec.mjs:79` | `01-workbench.html` embeds a byte-for-byte match for standalone Settings | The embedded Settings differed. Both the assertion and boards were left unchanged. |

## Round 4: synchronous hints, held keys and Settings guards

The six Chrome specs listed as failures above were rerun individually before edits. The issue-create held-key assertions already passed and were kept; the existing PR carried-over Enter assertion also passed once the hint count was fixed.

| Before | After |
| --- | --- |
| `activation-assertions.mjs:4–9` — wait for repeated exact strings across animation frames | Read the publications immediately, strip the trailing zero-width suffix, and require exactly one polite hint per early attempt. |
| `working-tree.spec.mjs:253`; `context-menus.spec.mjs:158` — compare the second live status or the two retained hints literally | Compare the visible text without the suffix, retaining the exact count and ensuring Cancel adds no publication. |
| `conflicts.spec.mjs:104`; `conflicts-external-changes.spec.mjs:108`; `pull-request.spec.mjs:271`; `pr-editor.spec.mjs:418` — one hint for two early clicks | Require two polite hints. The protected drafts or results stay intact until the original deliberate action. |
| `context-menus.spec.mjs:89` — repeat Enter on Cancel closes the review | Repeat leaves the review open; fresh Enter after keyup closes it without writing. |
| `branches.spec.mjs:251` — immediately reopen bulk review after the partial 422 | Wait 650 ms before reopening; the refused branch still displays its reason and cannot be selected. |
| `commit-composer.spec.mjs:180,512,518,634` — immediately reopen after refused commits or click Skip after hook failure | Wait 650 ms before the deliberate button/shortcut reopenings or Skip. Preserve the modal, focus and hook recovery checks. |
| `connections.spec.mjs:327–329` — pointer Sign out acts immediately | Early pointer Sign out keeps the connection and publishes one hint; fresh Enter signs out. |
| `settings-ca-trust.spec.mjs:78–79,113–115` — immediate pointer CA replacement and endpoint-changing Finish | Early CA replacement leaves the chooser open and the prior check intact. Early Finish leaves the guide open and the saved endpoint and credential unchanged. Each publishes one hint; fresh Enter proceeds. |

New verifier regressions:

- `issue-create.spec.mjs:192–208`: Enter inserts actual newlines in the Markdown textarea. Read template held into a second non-repeat Enter on Replace leaves the draft intact; a fresh key press reads and applies the template.
- `context-menus.spec.mjs:179–198,334–337`: Discard held into a second non-repeat Enter on Confirm writes nothing; a fresh Enter discards only the reviewed file. Held ArrowDown continues moving through menu items.
- `commit-composer.spec.mjs:470–477`: held Tab advances from Subject through Body to the next control in the same modal.
- `working-tree.spec.mjs:608–625`: stale Undo A fails, then Undo B restores its own patch while A is still in cooldown.
- `settings-ca-trust.spec.mjs:122–132` and `context-menus.spec.mjs:446–464`: early Finish keeps the existing credential in standalone Settings and in the Workbench embed; fresh Enter saves the replacement.

Unchanged failure: `connections.spec.mjs:299` expects “Enter a sample access token.” on the immediate retry after 401. Chrome left the error empty while the test attempt was still in cooldown, so the spec stopped before the browser Sign out assertions.

## Round 5: real repeats, lost keyup and Reconnect

The shared keyboard gate refuses repeated activation keydowns and Space releases on a different control. It does not treat a second non-repeat keydown as a held key: a lost keyup must not swallow a fresh press.

- `issue-create.spec.mjs:118–125,199–207,269–290` and `pull-request.spec.mjs:277–283`: CDP `autoRepeat` on the next control keeps the draft or review intact; fresh Enter after keyup still works. For issue creation after a 422, omit keyup, wait 750 ms from the failed attempt, and check that the first fresh Ctrl+Enter creates exactly one issue.
- `context-menus.spec.mjs:179–208`: repeated Enter on Confirm writes nothing. Space pressed on Cancel and released on Confirm also leaves the review and patch intact. The first fresh Enter discards just the reviewed file (3 → 2), both after a normal release and after omitting keyup and waiting 750 ms.
- `connections.spec.mjs:297–302`: wait out the 401 test cooldown before checking empty-token validation. The existing browser Sign out flow now runs and passes.
- `settings-overlay.spec.mjs:381–404`: in standalone Settings and the Workbench iframe, sign out with Enter, then try a pointer Reconnect at 599 ms. It should leave authorization idle and publish exactly one polite hint; fresh Enter should start authorization without waiting.

Chrome failures retained; no boards changed:

| Assertion | Expected | Observed |
| --- | --- | --- |
| `connections.spec.mjs:355` | `Connected as example-user` after Test connection in Edit self-hosted token | Empty identity. An earlier refused test of the same account arms the test cooldown; this assertion is outside the authorized replacements. |
| `settings-overlay.spec.mjs:399` (standalone and Workbench embed) | Empty authorization status after the early Reconnect click | `Waiting for you to authorize…`. The board only arms the Reconnect guard after a pointer Sign out, not after Enter. This failure occurs before the hint and fresh-Enter assertions. |

Seven of nine isolated Chrome specs passed. Static invariants passed, including byte-identical Settings embeds and the removed-copy checks.

## Round 6: Reconnect input and saved-connection retry

- `settings-overlay.spec.mjs:384–427`: a real pointer Sign out arms the Reconnect guard; a second pointer press at 599 ms leaves authorization idle and announces one polite hint, and fresh Enter starts authorization. In a separate run, keyboard Sign out leaves the same early pointer Reconnect unguarded. Both paths run in standalone Settings and the Workbench iframe, using the board's clock for the boundary.
- `connections.spec.mjs:344–365`: after the saved self-hosted connection's 403, Test connection at 599 ms leaves the guide on Connect, the identity empty, and live regions silent. After waiting at least 650 ms on the page clock, the check identifies the saved account as `example-user`.

The isolated Settings overlay spec passed (17.05 s). The isolated connections spec reached the unchanged removal assertion at `connections.spec.mjs:421` (9.25 s): expected 2 cards, observed 3. The immediate pointer confirmation is inside the Remove connection guard. The assertion and boards were left unchanged.

## Round 7: Remove connection and Clone retry

- `connections.spec.mjs:420–432`: a real pointer confirmation at 599 ms on the Settings clock keeps all cards and publishes one polite “Press again to confirm.” Fresh Enter removes each reviewed card. The next guarded confirmation, Clear picture cache, also uses fresh Enter (`:456`); all subsequent assertions are retained.
- `workbench-clone.spec.mjs:135–155`: before migration, the network case read the previous authentication failure (1.15 s); the same-source retry was silently blocked by the action cooldown. An early pointer retry now must preserve the failure, leave Try again available, and stay silent. Each deliberate retry follows at least 650 ms on the Workbench clock. The original error, progress, Stop, reduced-motion and success assertions pass (10.29 s).
- The isolated Settings overlay passed (17.38 s), including the existing iframe-clock checks. The isolated connections spec passed removal and cache clear, then stopped at `connections.spec.mjs:465` (9.87 s). Expected: the Profile pictures switch publishes one polite Off message and one polite On message. Observed: neither announcement. `design/evolgit-desktop/02-settings.html:1764` selects the first status in the group, the hidden cache-confirmation hint (`:335–340`), instead of the visible-to-assistive-technology status at `:343`. The assertion and all boards are unchanged.
