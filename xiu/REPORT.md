BASE=df56153f475fcd7d556bdc46cf154ee78299f94e

# T125a · D61 guards in Xiu

## Reading

I read planning/AGENTS.md first, D61 and the user's answers, the hosted isolation
design (§2 T8 and T11–T20, §3.3, §3.5, §4 and §5 tasks 4–8) and the critique
(A8, A10 and A14). Claude's dispatch claims T125a. This work stays in xiu/.

Hosted clients are anonymous and bring their own authentication. They have no
identity on the host. The future boundary is one container per client, nobody
and nogroup, with no host mounts. Until that exists a valid request still
cannot authorize launching as the service account. A uid, a process tree, a
profile name, a URL and terminal output confer no such authority.

I will guard child environments and native starts (I1/I8), the hello and cwd
(partial I2), session grants (I9), viewer effects and trusted keyboard consent
(I10), and command principals (I11). A8 limits hosted links to HTTP(S). A10
and A14 rule out treating a reachable socket or shared uid as a session
capability. The browser, broker, network isolation and step 7 command wiring
remain future work. Tests use in-process stand-ins.

## Changes by file

Paths below start at `xiu/crates/` unless marked otherwise.

| Files | Change |
| --- | --- |
| `xiu-core/src/lib.rs`, `deployment.rs`, `xiu-app/src/main.rs` | Snapshot the OS string once at startup. An unset variable preserves Desktop on a non-root machine. Only exact `desktop` can explicitly select Desktop. Unknown, malformed or empty values and Linux euid 0 force Hosted. |
| `xiu-core/src/session_url.rs`, `session_url/confined.rs`, `session_url/tests.rs` | Parse a closed grammar into distinct local, sandbox and viewer plans. Check the SSH host, port, pin and argv structure. Keep opened file handles. Linux uses `openat2` with `BENEATH` and `NO_SYMLINKS` below an opened root. Windows rejects remote drives, device paths and reparse points, holds the component handles during the check and compares canonical path components. |
| `xiu-pty/src/env.rs`, `linux.rs`, `windows.rs` | Read named Unix values. Accept the common settings and named locale categories on both platforms. Supply terminal marks directly. Only Desktop adds the documented Windows profile, shell, program and system directories. Refuse local process creation in Hosted. |
| `xiu-app/src/tab/start.rs`, `xiu-pty-host/src/start.rs`, `pipecheck.rs` | Check deployment before account/profile probes. Use the allowlist for tabs, the helper and the WSL diagnostic. The existing C1 recorder uses the shared Windows builder. |
| `xiu-command/src/lib.rs`, `registry.rs`, `xiu-command/tests/contract.rs` | Add the host-supplied principal to Caller. Keep the existing OS checks and admin gate. |
| `xiu-app/src/command_server/{mod,linux_policy,windows/security,tests}.rs` | Both native peer adapters produce desktop identities only. Check Act before dispatch. Hosted requires a verified Liminal session matching the tab. The binding lookup returns none until a trusted source exists. |
| `xiu-term/src/{lib,term,dispatch,links,tests,tests_review}.rs`, `xiu-term/tests/no_markers_in_logs.rs` | Queue ViewerAction on the existing capped event channel. Only an explicit link gesture requests Open. Preserve clipboard cleaning, read refusal, coalescing and marker privacy. |
| `xiu-app/src/tab/{mod,viewer,tests}.rs` | Route requests outside the terminal lock. Hosted delivers HTTP(S) only, discards writes without viewer opt-in and keeps only a confined directory for cwd. The current window has no hosted root or clipboard opt-in. Restart resets the sink. |
| `xiu-term/src/keyboard.rs`, `xiu-term/tests/keyboard.rs` | OSC 20463 scan, test, set and confirm create one-use, expiring requests. The local editor has a separate typed command path. |
| `xiu-core/src/{menu,question}.rs`, `xiu-app/src/window.rs`, `xiu-app/src/tab/{closing,io,io_tests,widget_input}.rs` | Reserve a host question with Cancel selected. Require focus, visibility and the current fully presented question to allow. Invalidate stale answers and protect other R5 prompts. |
| `xiu-stream/src/{lib,hello,msg,spawn}.rs` | Protocol 2 requires a fixed-size HMAC-SHA256 tag over the parent root and entire framed hello excluding the tag. Reject truncation, redact the tag and verify with the MAC library. |
| `xiu-pty-host/src/{args,main,parent,stream,stream_tests}.rs`, `xiu-pty-host/tests/c2_stream.rs` | Read one bounded parent record on a separate inherited pipe. Check the signed hello before profile lookup. Reject a missing or unconfined Hosted cwd. Even a valid Hosted hello stops before the local starter. Gate C1 and update the ignored C2 parent example. |
| `xiu-app/tests/hosted_boundaries.rs` | Inventory process creation, environment setup and host openers across Rust sources. Pin the private pipe contract. |
| `xiu-core/Cargo.toml`, `xiu-pty/Cargo.toml`, `xiu-stream/Cargo.toml`, `xiu/Cargo.lock`, `xiu/docs/D21-T125a.md` | Reuse locked URL, filesystem and SHA-256 crates. Add hmac 0.12.1 and subtle 2.6.1 with D21 rows. |
| `xiu/docs/DESIGN-{keyboard,question,sessions}.md`, `xiu/shell/xiu-keyboard.zeta` | Describe consent and the parent contract. Give a human 30 seconds to answer, with a 31-second wait in Xiu's shell helper. |

## Undo table

Each row names the regression a test detects if the corresponding guard is removed. This table describes the expected failures. I did not run a separate mutation suite.

| Test | Failure after undo |
| --- | --- |
| `only_absent_or_exact_desktop_for_nonroot`, `malformed_os_string_fails_closed`, `current_uses_the_process_setting` | Bad or non-Unicode settings gain Desktop, or the actual process setting is ignored. |
| `linux_euid_zero_overrides_desktop` | A real root process honors an explicit Desktop override. |
| `hosted_never_authorizes_a_local_start`, `local_process_creation_is_confined_to_reviewed_desktop_sites` | The stand-in starts, a platform gate or environment clear disappears, or a new command, opener or full environment read appears. |
| `both_profile_builders_gate_account_probes_and_use_allowlists`, `only_allowlisted_child_settings_cross_either_boundary` | A launcher bypasses the builder or a child receives service settings, unrelated keys, forged Xiu marks or Desktop-only values in Hosted. |
| `only_exact_profiles_never_get_or_query_dispatch` | Hosted can select a local shell, WSL, an authority, unknown scheme, GET or query. |
| `ssh_requires_the_pinned_endpoint_and_ends_options`, `ssh_rejects_invalid_names_and_ports_before_grant_lookup` | A wrong host or port is accepted, the pin or `--` is lost, or a name can become an option. |
| `https_is_viewer_data_and_metadata_literals_are_refused` | HTTPS becomes a launch target, or a metadata literal, including normalized variants, passes I9. |
| `file_requires_a_session_root_in_hosted_mode`, `files_are_opened_only_beneath_the_root` | An absent root, escape, invalid Windows path or unresolved object succeeds. |
| `windows_refuses_every_reparse_tag`, `openat2_rejects_links_and_keeps_the_open_object` | The reparse bit passes, Linux follows a link or a path swap changes the selected object. |
| `hosted_act_requires_a_verified_tab_binding_before_wake`, `only_os_facts_can_admit_a_command` | A shared uid, guessed tab or unbound principal wakes the UI, or R6 desktop and admin decisions change. |
| `links_clipboard_folder_and_marks`, `hosted_output_cannot_bypass_the_tab_viewer` | Printing a link opens it, or an OSC effect bypasses the common channel or the tab policy. |
| `hosted_links_need_a_gesture_and_http_or_https` | An unselected, file, script, data or malformed link reaches a hosted viewer. |
| `clipboard_consent_belongs_to_one_viewer_and_reads_are_silent` | A read gets a reply or one viewer's consent enables another viewer's writes. |
| `hosted_cwd_requires_an_existing_local_session_directory` | A remote authority, file, traversal, missing root or outside folder becomes cwd. |
| `osc_never_captures_or_saves_a_layout_without_host_approval`, `output_cannot_confirm_even_an_approved_layout_test` | Output starts capture, tests or saves a layout, or confirms a trial. |
| `approval_is_single_use_and_bound_to_the_live_request`, `keyboard_approval_cannot_replace_a_paste_or_outlive_its_tab_request` | Expired, replayed, replaced or cross-terminal answers work, or a keyboard request displaces paste consent. |
| `a_keyboard_grant_needs_the_current_question_drawn_in_full` | An unseen, clipped or stale question grants access, Enter defaults to Allow, or its release leaks. |
| `spawn_token_binds_the_entire_hello_and_parent_grant`, `grants_and_signed_requests_never_truncate` | A changed byte, wrong key/root, missing tag or truncated request verifies, or the tag appears in debug output. |
| `only_a_complete_bounded_parent_grant_is_read`, `the_private_grant_has_no_environment_or_command_line_fallback` | A malformed private record is accepted or an alternate key source replaces the inherited pipe. |
| `a_bad_signature_never_reaches_profile_lookup`, `replaying_a_signed_hello_never_starts_a_second_shell` | An invalid hello reaches lookup or a duplicate starts another shell. |
| `a_hosted_hello_needs_a_confined_directory_and_still_cannot_start_locally`, `hosted_refuses_both_local_checks` | A bad cwd or mode passes, a valid Hosted request starts a service-account shell, or a diagnostic opens a local process path. |

## Windows checks

All commands ran from `xiu/`. The final results include the private-pipe regression test.

| Command | Result |
| --- | --- |
| `cargo fmt --all --check` | Passed |
| `cargo clippy --locked --offline --workspace --all-targets -- -D warnings -W clippy::needless_range_loop` | Passed |
| `cargo clippy --locked --offline --target wasm32-unknown-unknown -p xiu-core -p xiu-render -p xiu-app -p xiu-stream -p xiu-term -- -D warnings -W clippy::needless_range_loop` | Passed |
| `cargo +1.89 check --locked --offline -p xiu-core -p xiu-app -p xiu-pty -p xiu-pty-host` | Passed |
| `cargo test --locked --offline --workspace` | 1,035 passed, 0 failed, 1 ignored. The existing C1 replay needs recordings absent from this checkout. |
| `cargo test --locked --offline -p xiu-app -p xiu-core -p xiu-pty -p xiu-pty-host` with `LIMINAL_DEPLOYMENT=hosted` | 593 passed, 0 failed. An earlier run exposed a Desktop assumption in the R6 disconnect test. Its fixture now selects Desktop explicitly. |

No app, real PTY session, browser or interactive shell was launched. Linux-only code and the zeta helper were not executed on Windows. The Windows reparse test exercises the attribute rule. The ordinary file and directory cases use real handles.

## WSL checks for Claude

Run in a Linux checkout under WSL from `xiu/`, with the locked sources cached. Build as the ordinary user. The last command runs only the targeted euid test under sudo. Do not enable the ignored C2 process checks for this suite.

```sh
set -eu
cargo test --locked --offline -p xiu-core session_url::tests::openat2_rejects_links_and_keeps_the_open_object
cargo test --locked --offline -p xiu-core -p xiu-pty -p xiu-pty-host -p xiu-app
cargo clippy --locked --offline --workspace --all-targets -- -D warnings -W clippy::needless_range_loop
core=$(cargo test --locked --offline --no-run --lib -p xiu-core --message-format=json |
  python3 -c 'import json, sys
print(next(m["executable"] for m in map(json.loads, sys.stdin) if m.get("executable") and m["target"]["name"] == "xiu_core"))')
sudo env LIMINAL_DEPLOYMENT=desktop "$core" --exact deployment::tests::linux_euid_zero_overrides_desktop
```

## What step 7 must call

1. Register `open` and `tab new` as Act. Keep the existing registry checks and limits. Accept only a deliberate typed action or a verified attach POST. Never obtain a launch from GET, a query, OSC output or a client-supplied root. Resolve the target tab's actual owner and session before permitting Hosted Act, including the implicit-tab case. Today's `tab_principal` stub refuses all.
2. Call `xiu_core::session_url::resolve(url, Deployment::current(), &Grants { root, ssh })` using trusted per-session grants. Treat a refusal as final. The file grammar takes literal UTF-8 paths with forward slashes and rejects escapes, queries and fragments. Use the returned `Confined::handle()` for file or directory operations. Its path is for display only.
3. Handle `Launch` exhaustively. Only Desktop can use local profiles. Keep `SandboxShell`, `SandboxSsh` and `SandboxFile` disabled until the broker can consume them inside the anonymous client's container. Preserve the fixed SSH argv, check the granted SHA-256 host key pin before authentication and use only client credentials. Send `Viewer` addresses to the viewer as data. Xiu performs no HTTP fetch.
4. Use `Term::request_open_link` only on a viewer gesture. Drain approved actions from the tab update. The future browser must show a confirmation, isolate the viewing origin and use `noopener` and `noreferrer`. Supply a trusted root and explicit clipboard consent per viewer. Use the confined cwd handle, never the raw OSC 7 report. Keep OSC 20463 approval in trusted host chrome.
5. A PTY helper parent needs protocol 2. Mint a fresh random 32-byte key for each helper, build `xiu_stream::spawn::Grant::new` with an empty Desktop root or trusted absolute Hosted root and pass `Grant::parent_bytes()` through the private inherited read pipe in the stderr slot. Close the writer before waiting for the helper's hello. Send only `Grant::hello` for the authorized request on framed stdin. See `docs/DESIGN-sessions.md`. There is no protocol 1 fallback.

## Handoff

The shared worktree refused `index.lock` and the elevated staging request failed. The commits are on `codex/T125a-xiu-guards` in the private copy under `xiu/target/T125a-private/`. The original worktree retains the edits and its branch ref remains at BASE. The patch series is in `xiu/target/T125a-handoff/`. Apply it to a clean base, without duplicating the existing worktree edits. Nothing was pushed.
