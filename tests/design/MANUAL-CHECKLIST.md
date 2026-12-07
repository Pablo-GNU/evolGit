# Manual checks for the EvolGit desktop design

The HTML boards are offline fixtures. Run the screen-reader and display passes on the standalone boards; run integration checks on a packaged build when available. Record OS, app version and screen-reader/provider versions. Mark unavailable checks **not run**, not passed.

## A. Screen reader

1. [ ] On Windows with NVDA, open Workbench with a fresh fixture. Focus Notifications. **Pass:** the button announces “2 unread” along with its name. Repeat this section with Narrator or VoiceOver if available.
2. [ ] Open Notifications and arrow through its rows. **Pass:** the dialog is named; each row reads its repository, state and time.
3. [ ] Open the visibility menu for a branch with nothing hidden (Shift+F10 or Menu key), then move through its items. **Pass:** items have meaningful names and the disabled “Show all” gives the reason “No hidden refs.”
4. [ ] Hide `feature/offline-sync` and return to its tree row. **Pass:** the polite status is announced without interrupting ongoing speech, and the hidden row's name ends with “Hidden.”
5. [ ] Open “Could not refresh” in global Notifications and read the Open run control in browse mode. **Pass:** it is announced as disabled, with its visible no-run reason.

6. [ ] With NVDA, Narrator and VoiceOver, move between the repository tabs and the Workspace, Pull requests, Issues and Branches tablist. **Pass:** the two tablists are distinguishable; labels, counts and selected states are spoken; arrows, Enter/Space and Ctrl+1/2/3/4 work; results, list rows and detail headings are navigable. Check loading, new PRs and pagination announcements once, and focus return from Back/Escape in the narrow view. Author names are spoken once, with no portrait or initials read in their place.

7. [ ] At 1440 × 900 and 1024 × 640, double-click the hunk, file and bulk Discard triggers, then try double-clicking Confirm within 600 ms of opening a review. **Pass:** the same review stays open, nothing is discarded, and the blocked Confirm announces “Press again to confirm.” once. With a fresh review, immediately press Enter on the initially focused Cancel: nothing is discarded. Reopen, Shift+Tab to Confirm and immediately press Enter or Space: exactly the reviewed change is discarded and Undo receives focus. The confirm button names the hunk or file in speech even though its visible label is “Discard hunk” or “Delete file”.

## Settings overlay (browser, assistive technology and canvas)

1. [ ] In Workbench, Conflicts and Inbox, open Settings with NVDA, Narrator and VoiceOver. **Pass:** the dialog and iframe are announced as “Settings,” focus crosses into the frame, and the browse cursor and Tab/Shift+Tab stay in Settings. Escape, Close Settings and the backdrop return focus across the boundary to the exact opener. Repeat over the commit dialog and a PR draft; neither loses edits.
2. [ ] In a Settings text field inside the iframe, enter text with an OS IME, navigate and cancel candidates, and copy/paste non-ASCII text using the system clipboard. **Pass:** composition and clipboard work without triggering host shortcuts, changing the board underneath or closing Settings before composition completes.
3. [ ] Compare direct `file:` boards in supported browsers, and test with nested frames blocked. Record any origin, navigation or clipboard restrictions. **Pass:** a blocked frame never consumes the underlying board or strands focus; the standalone Settings board remains reachable through the real link.
4. [ ] Verify in the real gentle-design canvas (served with CSP `sandbox allow-scripts` and `frame-ancestors`): clicking Settings in every artboard opens the overlay; the Settings artboard itself shows the dim backdrop without a nested Workbench. **Pass:** focus returns to the opener when an overlay closes. If the sandbox refuses the standalone return navigation, Settings stays open and usable.

## B. Display

1. [ ] Turn on Windows forced-colors/high contrast; inspect Workbench, Settings, Conflicts and Inbox. **Pass:** focused, selected, disabled, added/deleted and hidden states remain distinguishable without relying on color alone.
2. [ ] Try 200% zoom and enlarged OS text on all boards. **Pass:** content and controls remain readable and reachable; fixed headers, dialogs and menus do not cover the active control.
3. [ ] Turn on system reduced motion and open dialogs, menus and the conflict editor. **Pass:** interactions stay usable without unnecessary motion.
4. [ ] At 125%, 150% and 200% display scaling, try the proposed 1024 × 640 minimum window. **Pass:** essential actions, the diff and the conflict result remain reachable; menus stay inside the usable area.

## C. Real Windows/WSL

1. [ ] On Windows run `wsl.exe --list --verbose` with real distributions, including `docker-desktop`, and compare its output with the app inventory. **Unverified assumption: UTF-16 decoding. Pass:** the app decodes UTF-16 correctly (including non-ASCII names), shows names, state, version and default status correctly, and hides tool-owned entries unless requested.
2. [ ] With a distribution stopped, list distributions and use Rescan without enabling it. Check its state again. **Unverified assumption: listing does not start a distribution. Pass:** it remains stopped.
3. [ ] Enable a user distribution after confirmation. **Pass:** the agent installs in that distribution, the executable appears in Git settings, and a repository there can use it.
4. [ ] Repeat on a WSL 1 distribution. **Unverified assumption: WSL 1 agent support. Pass:** installation and a real Git operation succeed; if not, record the failure and leave support unverified.

## D. Real providers

1. [ ] Connect to the company Gitea. Record its version and the minimum token scopes that read watched branches and runs. **Pass:** the requested scopes suffice and unnecessary permissions are not required.
2. [ ] Make a conditional Gitea request with an unchanged run. **Unverified assumption: Gitea conditional requests. Pass:** record whether the instance honors the condition (for example `304 Not Modified`); do not rely on it if unsupported.
3. [ ] Connect to a company Gitea served with an internal CA; test another instance and try adding a plain `http://` URL. **Pass:** the CA is trusted only for its configured instance, and plain HTTP is rejected.
4. [ ] Watch a real GitHub branch; poll with its ETag and observe rate-limit and polling headers. **Pass:** an unchanged response is `304`, an authorized `304` does not use a primary-limit request, and the app respects rate limits, `x-poll-interval` and `retry-after` when supplied.
5. [ ] Produce a watched result with EvolGit closed, then launch it. **Pass:** no polling while the app is closed; launch catches up in the inbox without a burst of toasts, and normal polling runs only while the app is open.

### Connections and profile pictures in the packaged app

The standalone board only simulates provider responses and certificate selection. Use disposable accounts and repositories; never enter a real credential in the prototype.

1. [ ] Exercise real GitHub device sign-in: confirm polling honors the interval, slow-down responses and rate limits, and stops on denial, expiry or cancel. Verify Copy puts exactly the displayed device code on the OS clipboard, not an access token.
2. [ ] Compare GitHub App and OAuth App token lifetime and refresh. Verify the GitHub App user token's documented 8-hour expiry and refresh/rotation, and record actual OAuth App expiry and refresh for the registered app rather than assuming equivalent behavior.
3. [ ] Register a public Gitea OAuth2 app with the loopback redirect `http://127.0.0.1`; verify authorization with a generated local port and PKCE S256. Confirm that a redirect mismatch fails clearly and that the listener closes after success or cancellation.
4. [ ] Try each displayed Gitea capability with the minimum token scopes, on hosted and supported self-hosted versions. Record the scopes sufficient for reading pull requests/issues, CI and identity/pictures and for creating a PR; verify separately whether adding labels or assignees requires `write:issue`. Confirm that a refused request preserves the user's work.
5. [ ] Verify access/refresh tokens are held in the OS credential store, never printed in UI or logs, and removed on sign-out, removal or a server change. Revoke a token server-side mid-session and check that the next request fails without leaking the token and gives a working reconnect path.
6. [ ] Use a real internal CA chain, verify the displayed SHA-256 fingerprint against the chosen certificate independently, and inspect expiry, wrong-host, untrusted-chain and replacement behavior. Trust must not carry over to another server or disable verification elsewhere.
7. [ ] Verify version checks and authenticated requests with a server URL containing a port and path prefix. Test same-origin and cross-origin redirects and configured proxies (including proxy authentication and TLS interception); verify that redirects and proxies do not leak credentials or bypass certificate verification.
8. [ ] Confirm pictures are loaded only from an approved provider image URL without forwarding the access token, and that absent pictures use initials without contacting Gravatar. Verify the setting and local-cache clearing in the packaged app, including redownload on demand.

### Server view and provider pictures in the packaged app

The fixture pages cannot verify real provider responses, network behavior or cached data.

1. [ ] Compare real PR/issue lists against GitHub and Gitea: follow GitHub pagination `Link` headers, check Gitea's configured page-size cap, and test a moving feed with duplicate or reordered entries. GitHub Issues must exclude PRs.
2. [ ] Exercise rate-limit headers, reset times, `Retry-After` and secondary limits; verify backoff and re-enabling refresh. Disconnect and reconnect with stale data, then verify timestamps, ETags, conditional requests and `304` behavior independently per repository and view.
3. [ ] Inspect PRs from forks, drafts and merge queues. Verify branch and source identity, state, checks and provider links. Compare long bodies and GitHub/Gitea Markdown differences and extensions against the provider without executing HTML or scripts.
4. [ ] Follow approved `avatar_url` redirects and CDN delivery, including a self-hosted instance behind a private CA. Verify file types, dimensions, limits, corrupt files, cache reuse/expiry, refresh and clearing; confirm image requests never carry provider tokens or other authorization headers to image hosts, even on redirects.
5. [ ] Compare Gitea instances with Gravatar enabled and disabled; verify EvolGit's default never requests Gravatar. Compare a commit author's resolvable, unknown and ambiguous email to the provider account; only a verified identity may use that picture, otherwise show initials.

### PR actions, capabilities and remote branches in the packaged app

Use disposable repositories. The offline prototype cannot verify provider permissions, mutation responses or whether a deleted ref is recoverable.

1. [ ] Compare real capability endpoints for non-admin GitHub and Gitea tokens, including GitHub rulesets versus classic protection. Check read/write scope, hidden private resources, role changes and which rules the token cannot inspect. Unknown must not be reported as denied or granted until there is evidence.
2. [ ] Measure how long GitHub reports `mergeable: null` after opening or updating a PR. Verify re-check, announcement and cancellation when the selection changes. Verify what supported Gitea versions expose while computing readiness.
3. [ ] Exercise required status checks and reviews, linear history, required signed commits, protection bypass, protected and default branch deletions, and fork PRs with different head/base permissions. Record merge queue and auto-merge behavior separately; those flows are not implemented in the prototype.
4. [ ] Repeat request and permission checks on GitHub Enterprise Server and older supported Gitea. Verify method availability, default branch deletion, and stale-head rejection with the reviewed SHA independently of the UI preview.
5. [ ] Trigger rate limits mid-batch on a disposable set of merged branches. Verify the app reports individual outcomes, waits for the provider's retry guidance and does not retry confirmed deletions.
6. [ ] Compare the provider's own Restore behavior with branch restoration by SHA. Test whether the commit is still reachable and whether creating the ref is permitted. Try name reuse, lost commits and an expired restore window; never overwrite a recreated ref or imply a remote merge can be undone locally.

### Issue actions in the packaged app

Use disposable issues and test accounts on real GitHub and Gitea instances; the offline board does not verify provider behavior.

1. [ ] Check Close as Completed and Not planned on GitHub (including supported Enterprise Server versions); record which versions accept and return `state_reason`. Check Close and Reopen without a reason on supported Gitea versions. Verify open counts, filters, audit actor and linked PR state after each transition.
2. [ ] Try Comment and Close/Reopen on locked issues and in archived repositories with Read, Write and permitted author accounts. Verify author-can-close rules and token requirements separately; keep denied controls visible with the provider's reason and do not treat unknown as denied.
3. [ ] Use issues created from GitHub and Gitea issue templates and forms with required fields. Check whether provider validation applies to edits, close/reopen or comments on existing issues, including older issues missing required data; report validation failures in context without losing the draft.
4. [ ] Exercise primary and secondary rate limits for comments. Verify backoff follows provider guidance, an ambiguous response cannot duplicate a comment, and a refused request does not change the count or issue state.
5. [ ] Compare rendered comments with the provider (links, mentions, code fences, lists and HTML). Ensure unsafe content remains inert and comments retain their order, author, and text after refresh.

## E. Desktop notifications

1. [ ] Install the packaged Windows build and trigger a watched notification. **Pass:** the native toast has the installed EvolGit app identity, not PowerShell or a dev host, and corresponds to the correct inbox result.
2. [ ] Repeat on a desktop Linux session. **Pass:** the notification appears through the OS and corresponds to the correct inbox result.

## F. External links

1. [ ] Try a run link and the About repository link inside the design canvas. **Expected limitation:** the sandbox blocks new tabs. Do not treat this as a broken link; test the standalone file and packaged app instead.
2. [ ] Open the board file directly (already automated by `links-new-tab`). **Pass:** each enabled link opens one new tab at the correct address without access to the opener; the board stays put.
3. [ ] Repeat with enabled run and About links in the packaged app. **Pass:** each opens the intended address in the system browser, the app stays put, and an unavailable run has a disabled control with a visible reason.

## G. Real Git and filesystem behavior

Run these on a packaged build using disposable repositories and destinations. The boards simulate these flows; they do not execute Git or touch the filesystem.

1. [ ] Clone over SSH to a host not yet known to the destination environment. The design has no host-key confirmation screen. Verify how the app presents the fingerprint and handles accepting or rejecting it without bypassing verification.
2. [ ] Clone with a locked SSH key or an HTTPS remote that needs credentials. Verify how the real credential or passphrase prompt is routed in Windows and WSL, including cancellation and retry. The board only shows a muted environment note and simulated outcomes.
3. [ ] Clone a large repository on a slow connection. Compare the app's phases and progress with Git's output; verify that progress is accurate where measurable and that completion is not announced early.
4. [ ] Stop or interrupt a clone partway through and inspect the destination before retrying. **Unverified:** what Git leaves behind. Record the remaining files or directories; do not assume Stop cleans them up. Verify that retry never overwrites unrelated files.
5. [ ] Clone the same repository into WSL ext4 and into `/mnt/c` from WSL. Record elapsed time and check that the mounted-drive warning describes the measured difference without blocking the clone.
6. [ ] Open a repository through `\\wsl.localhost\<distro>\…`. Verify that the path resolves to the intended repository and that operations use the correct distribution's Git.
7. [ ] Open a linked worktree folder. Verify that the existing repository opens or is reused, the matching worktree is selected, and the checkout is not changed.
8. [ ] Use Open and Clone with the native folder picker instead of the simulated Browse… list. Verify selection, cancellation, and path/environment handling for Windows and WSL locations.
9. [ ] Try closing a tab with a real operation still running. **Not covered by the design:** whether close is blocked, waits, or offers to cancel the operation. Record the behavior and verify that no work or repository data is silently lost.

## Changes made outside EvolGit (real behaviour)

Use a packaged build and disposable repositories. These integration checks are unverified by the offline prototype.

1. [ ] While inspecting a diff, have an AI agent write many files in a burst. **Unverified assumption: real watcher delivery and the debounce/coalescing window.** Record the window, number of events and refreshes, and time to the final update. Verify one coalesced update for a burst within the window, no update per event, accurate final changes, and unchanged focus/selection. Change the displayed file again just before Stage or Commit; verify the write is blocked until the refreshed diff is reviewed.
2. [ ] Hold a real `.git/index.lock` from a terminal while EvolGit refreshes and then attempts a write. **Unverified assumption: real Git lock contention, lock-free background refresh, and write-retry timing.** Inspect Git invocations: background reads must use `--no-optional-locks`. Release the lock during retries, then repeat holding it past the final attempt. Verify the write applies once after release, that the held lock remains untouched, and that Retry works after release. EvolGit must never delete the lock.
3. [ ] Delete or move the active repository from a terminal, on both Windows and WSL. **Unverified assumption: detection across both filesystems, including locked files and partial deletion.** Record what the OS allows and what remains; verify unavailable writes fail safely, the other tabs stay usable, and Retry distinguishes an absent folder from a restored repository.
4. [ ] Repeat external edits with WSL on `/mnt/c`, on a network drive, and on Linux with the inotify watch limit reached. **Unverified assumption: fallback detection and measured polling cadence on each platform.** Verify the correct reason, the configured periodic check, and that Refresh/F5 detects a change before the next check. Compare with a local repository that supports watching.
5. [ ] Delete an unchecked-out branch from a terminal while its row is selected or its history is being inspected. Verify the obsolete branch and chip disappear, other refs and the checkout are unchanged, and the view falls back to all visible refs when inspection is no longer valid.
6. [ ] Complete, then in a separate run abort, a merge from a terminal while the merge editor has an unsaved result. Verify the correct status, read-only Result, unavailable writes and a usable return to Workbench; verify the unsaved draft is not silently applied.
7. [ ] Move a repository and use Locate… from its missing tab. Verify the correct environment and last-known parent are offered, and the new location restores the intended repository without duplicating the tab or accepting a different repository.
8. [ ] Repeat burst, refresh and lock-contention checks in large repositories. **Unverified assumption: performance at scale.** Record file and ref counts, latency and responsiveness; verify the UI remains usable and final changes are not dropped.

## Commit editor (native dialog and text entry)

Run these on the standalone Workbench in an interactive browser and repeat them in the packaged app when available.

1. [ ] Open the editor using the Commit button and Ctrl+Enter with NVDA, Narrator or VoiceOver. **Pass:** the screen reader announces a named dialog and the focused field; its browse cursor cannot reach the Workbench while the editor is open. Check that the modal's hook announcements are spoken once and that Escape and success return focus to Commit.
2. [ ] With an OS IME active, type in Subject and Body, navigate the candidate popup, and use Tab, Shift+Tab, Escape and Ctrl+Enter during and after composition. **Pass:** the IME can finish or cancel composition without closing the editor or creating a commit. Once composition has finished, Tab and Shift+Tab stay within the editor, and Ctrl+Enter submits the finalized message exactly once when valid.
3. [ ] Paste a multi-line message with blank lines, Unicode and long lines into Body. Extend it beyond a screenful and edit in the middle and at the end. **Pass:** line breaks, characters and internal spacing are preserved; the caret remains reachable and Subject and the primary action stay visible. Escape and reopen to verify the whole draft survives. In a packaged build, compare the submitted message with what Git saved.

## Commit editor (real Git behavior)

Use a packaged build and disposable repositories; the HTML board only simulates hook and signing outcomes.

1. [ ] Run a hook that waits for terminal input. Verify how the app exposes the prompt or explains why input is unavailable, and that the user can stop it without losing the draft.
2. [ ] Run equivalent hook scripts under Windows Git and WSL Git. Vary LF/CRLF line endings, the shebang/interpreter, and the executable bit. Record which scripts run and verify that failures identify the repository's Git environment and show useful output.
3. [ ] Stop a long-running hook that spawned a child process. Check both the Git process and its descendants for orphans, and inspect HEAD and the index before retrying. Do not equate dismissing the progress UI with stopping Git.
4. [ ] Sign a commit in Windows and WSL with the agent locked. Check where GPG pinentry or the agent prompts appear, what cancellation does to the draft and index, and that an unsuccessful signature is not reported as success.
5. [ ] Run a hook that formats files, both with and without changing the index. Compare the resulting commit, working tree and staged set; verify the UI refreshes them and cautions the user to check what the commit contains.
6. [ ] Amend with a hook that rewrites the message. Inspect the final commit message and verify it matches what Git actually stored; if the hook fails, verify the draft can still be recovered.
7. [ ] With marker output from each hook, commit with `--no-verify`. Verify that only `pre-commit` and `commit-msg` are skipped: `prepare-commit-msg` and `post-commit` still run, and `post-rewrite` still runs on amend.

## Stash (real Git behavior)

Use a packaged build and disposable repositories; the HTML boards only simulate stash operations.

1. [ ] Stash and pop changes involving a submodule, a binary file and large untracked files. Compare the resulting state and file contents with Git, check responsiveness, and verify untracked files stay put unless included.
2. [ ] Stash with Windows Git and pop with WSL Git on the same repository, then reverse direction. Vary LF/CRLF and Git's line-ending configuration; verify both environments see the shared stash and that restored contents and any conversion warnings match Git.
3. [ ] Try `-S` / `--staged` with Git 2.35 or newer and with an older Git. Verify staged-only behavior on supported versions and a clear reason without data loss on older ones.
4. [ ] Create a stash in one worktree and pop it in another with sparse checkout. Verify the app names the target worktree and accurately reports restored paths, conflicts and whether Git kept the stash.
5. [ ] Run concurrent `git stash` operations from a terminal while EvolGit is open. Verify the list refreshes once per coalesced update and that a pending operation cannot write against the wrong entry if stash indices change.
6. [ ] Drop and Undo while the dropped commit is still reachable by its ID; compare with `git stash store`. Repeat after Git garbage-collects that commit, and verify the app reports that recovery is no longer possible instead of claiming success.
7. [ ] Pop a stash in a repository with a custom merge driver or hooks configured. Record which run, compare the result with Git, and verify that conflicts and stash retention are accurately reported.
8. [ ] Open stash entries created by other Git tools with unusual messages (for example punctuation, Unicode or multiline text) and very long messages. Verify correct display and selection and that actions still target the intended entry.

## Working tree accordion and discard (real Git and filesystem behavior)

Use disposable repositories. The offline board does not execute Git, modify files, or establish that a real Undo is safe.

1. [ ] Verify the actual `git restore --source=HEAD --staged --worktree` for one file and for the whole working tree with partial staging, renames, deletions, mode changes and conflicts. Compare index and working-tree content before and after; check that a rejected or partial operation reports exactly what changed.
2. [ ] Exercise `git clean` with ignored files, nested repositories and submodules. Verify exactly which untracked paths are deleted, none without explicit opt-in in Discard all, and never use `-x` or `-d` unless shown in the confirmation.
3. [ ] Try very large files, Windows locked files and WSL path translation; compare line-ending conversion and file bytes. Trigger file watchers mid-discard and verify the app rechecks stale changes instead of silently writing against them.
4. [ ] **Real Undo is UNVERIFIED.** Validate the proposed safety snapshot (`git stash create` plus a private ref and a separate copy of untracked files), including exact staged and unstaged contents, untracked data, failure and cleanup, expiry after about 30 seconds, and safe invalidation on later writes. Do not promise recovery until verified.
5. [ ] Inspect binary-file diffs and measure Expand all on hundreds of files and long diffs. Check responsiveness, scroll stability and virtualisation. With real screen readers, traverse a long accordion using the keyboard and verify focus stays visible and returns predictably from Cancel, Escape and Undo.
6. [ ] Try `git rm -f` on a staged-new file with additional local modifications. In a review with both staged-new and unstaged new files, verify that leaving the opt-in unchecked keeps their exact index and working-tree contents. With the opt-in checked, verify that `git rm -f` removes only the reviewed staged-new files and `git clean -f` removes only the reviewed untracked files.
7. [ ] Verify command previews and actual Git arguments for names with spaces, newlines and leading dashes. Quote paths without losing characters and always pass `--` before the path arguments. On case-insensitive Windows filesystems, verify that differently cased path spellings resolve to the right file without targeting any other path.
8. [ ] Change files on the real filesystem between review and confirm, including immediately before the Git operation. Verify that a stale confirmation cannot destroy unreviewed changes. The prototype models drift but does not model this race window.
9. [ ] Review a very long list of paths in a bulk confirmation. Verify that all paths can be inspected, nothing is omitted from the classification, and Cancel and Discard remain reachable by keyboard and mouse.
10. [ ] Reverse one reviewed hunk with real `git apply -R --recount` (unstaged) and `git apply -R --index` (staged). Try context drift, CRLF files, binary diffs, split hunks and overlapping staged/unstaged changes. Compare index and working-tree bytes: only the reviewed change should be removed, or the operation should reject without writing. Refresh after another edit inserts, removes or renumbers a hunk; confirm that a stale review never targets a different hunk and that Undo restores the exact reviewed patch and staged state.

## Pull requests (real provider and Git behavior)

Use a packaged build and disposable repositories. The HTML boards do not push, read templates from a real remote, or make provider API calls.

1. [ ] Put different templates on the remote default branch and in the feature working tree. Verify the API reads the default branch and the offline fallback reads `origin/<default>` after Fetch. Race a stale template read against Fetch and verify the fetched version and age are accurate without replacing a user's edits.
2. [ ] On GitHub with several Markdown templates, verify the chooser and the browser fallback's `template` query parameter. Try YAML/form-style templates and record how unsupported fields are handled. Compare EvolGit's Visual editor with the provider's actual Markdown renderer.
3. [ ] On Gitea, verify template candidates and precedence across the root, `.gitea/` and `.github/`, including Markdown, `.yaml` and `.yml`. Create a draft and verify `WIP:` against the instance's configured draft prefixes.
4. [ ] On a GitHub organization repository with SSO, verify that `Pull requests: Read and write` is sufficient for creation and `Contents: Read` for templates. Test token expiry mid-session and provider rate limits; verify guidance, draft retention and no duplicate creation after recovery.
5. [ ] Test a fork (head repository differs from base). **Not designed:** confirm the app does not silently target the wrong repository and record how the flow is blocked or handed off to the web.
6. [ ] Verify required reviewers and CODEOWNERS auto-requests, branch protection and required checks on the provider. Force the follow-up labels request to fail after creation; the PR must remain linked and retry must not create another one.
7. [ ] Test title and body length limits, including non-ASCII input at the limit. Verify errors preserve the draft and no content is truncated silently.
8. [ ] Create on a Gitea instance served with a self-signed CA. Verify trust applies only to the configured instance and no TLS validation is bypassed.
9. [ ] Create from a linked worktree whose upstream is a different remote from the main worktree's. Verify the reviewed push and PR target the intended remote, branch and base.

## Pull request description editor (interactive browser and packaged app)

Independent verification of T35 pending: seeded 300-input round trip, cross-block selections, hostile paste, 1,000,000-character lines

1. [ ] Compare Visual with GitHub and Gitea rendering of the submitted Markdown. Include nested tasks, comments, tables, raw HTML, linked images, footnotes and reference links. Record renderer differences; template notes are shown in Visual but hidden by the provider, and unsupported blocks are shown as source in Visual.
2. [ ] Select text across paragraph, heading and list boundaries in both directions. Format, replace and delete it. Verify the affected blocks, protected note/raw blocks, surrounding Markdown and caret after each operation.
3. [ ] Use an OS IME in the contenteditable editor; confirm composition, candidate navigation and cancellation don't apply formatting or switch modes mid-composition. Exercise native spell-check and corrections and verify untouched Markdown is preserved.
4. [ ] With NVDA, Narrator and VoiceOver, navigate the mode switch, toolbar, link form and editor. Verify names, pressed states, errors, focus and one announcement per switch; navigate template notes and task checkboxes; Tab must leave the editor.
5. [ ] Edit and undo/redo within each mode, then repeat across mode switches. Record the prototype's history boundary and verify the production behavior does not undo unrelated work or silently drop a draft.
6. [ ] Try very large descriptions with long lines and many blocks. Record typing and switch latency at the minimum window size; compare the sent source to the draft byte for byte.
7. [ ] Paste real rich-text clipboard content from Word and web pages with both text and HTML representations, then try HTML-only and drag/drop from a browser and the OS. Verify plain text is used and untrusted markup stays inert.
8. [ ] Evaluate a proven production engine (for example ProseMirror, Tiptap or CodeMirror 6) against the exact Markdown preservation contract, native editing, accessibility, and provider-rendering differences before choosing it. The fixture editor is not the production engine.
9. [ ] With a screen reader, try formatting, deleting, typing, cutting and pasting across a template note or a Markdown-only block. Verify the refusal is announced once (politely), the editor keeps focus, and Tab reaches **Switch to Markdown** inside the message. The status clears after a successful edit or mode switch. Verify Select All preserves protected blocks in order and announces that they were kept; focusing a note and deleting it announces removal once, and Undo restores the note.

The **Demo events** menus and **Demo:** palette commands are prototype scaffolding and must not ship.
