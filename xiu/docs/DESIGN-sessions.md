# Xiu sessions and connections

**D60 · design for review · Xiu 0.23.4 at `d1f4f73`.** The red italic λ brings the user's root shell forward. An HTML app can fill the window, an SSH command can keep running behind it, and closing the window leaves both sessions with their host. The bottom bar tells the user what is still there. Only root creates, stops or switches sessions (D34, D42).

## What owns a session

A **session** is a user's work on a host. It has a stable ID, owner, kind, title, lifecycle state and a provider that knows how to end it. A **connection** is one route to that work. An **attachment** is one client's permission to see it or send input. For example, an SSH tab has a local PTY, an SSH connection and a remote shell. Closing Xiu's window releases the attachment. Losing SSH can end the remote shell. The tab must tell those events apart.

Root routes each command to the provider that owns the work.

```text
 Window, root command or signed-in viewer
                  |
        root of this user's workspace
        list / create / switch / detach / end
                  |
        session host (outlives the window)
          |-- PTY owner ---- shell or SSH client
          |-- page session - document and app provider
          |-- desktop ------ scene or RDP connection
          +-- log view ----- subscription to Xiu's log facility
```

Root starts first, once per owner's workspace. *Root* describes its role in Xiu. It runs as the user and acquires no OS administrator rights. The host checks the caller, owner, target ID and requested action even when a menu item was visible. A foreground program can request an action through its declared interface. Terminal output, page markup, plugin labels and an `xiu` invocation in a child shell cannot confer root authority. In 2.0 each signed-in user gets a private session list, including titles and previews (T3, T27).

Keep the PTY handles, parser/grid, bounded scrollback and connection in the host. The host owns the helper's pipes for the lifetime of the session. On attach it sends a snapshot, then ordered changes after that snapshot. A slow or returning viewer can request a fresh snapshot. Store attachment focus separately so selecting a tab in one view does not change another view's display. Tie writes and resizes to one active input owner. Check both session ID and incarnation on input or End so a stale viewer cannot type into a restarted shell.

### Release boundaries

| Release | What the user can do |
| --- | --- |
| **1.0 · terminal** | Use the native root CUI, local shell/WSL profiles and SSH. D34's bottom bar and background ownership serve those terminal sessions. The existing shell bridges to zeta when ready. The full zeta/command/plugin API belongs to 2.0. The Python login runs beside Xiu. |
| **2.0 · this machine** | Use zeta, local process/IPC trust, the HTML engine, login pages without JavaScript, detached/headless streaming (T6), and a local browser viewer (T50). Users, vaults and keys move into Xiu behind the common login interface. The login process still serves the pages, including the local `/xiu/` route (D29–D32). |
| **3.0 · many hosts** | Authorize peers over Liminal Net, reach a remote Xiu from a browser, use remote desktop/KVM, and run Charts, Integrator and Platform inside Xiu. Saved graphical layouts follow with windowing. Login retires after its users, vaults and keys have moved (D29–D32, T7, T16, T18, T38, T58). |

The assignments below distinguish the planned release from the source available for this study. “New” identifies a D60 proposal. See `planning/liminal-project-plan.md:401-433` for release boundaries, `planning/liminal-project-plan.md:470-496` for root and window close, and `planning/liminal-project-plan.md:705`, `planning/liminal-project-plan.md:898` and `planning/liminal-project-plan.md:918` for HTML, glyphs and D60.

## What exists at the baseline

Xiu source references below start at `xiu/crates/` unless prefixed by another repository or by `xiu/Cargo.toml`. The workspace lists its crates at `xiu/Cargo.toml:3-16` and version at `xiu/Cargo.toml:19`. These are implementation boundaries for the catalogue.

- **Shell and window.** `xiu-core/src/shell.rs:37-55` distinguishes native and browser platforms in `ShellInfo`. `xiu-core/src/shell.rs:142-171` stores a line editor, history, grid size, overlay and background scheme. The native loop starts at `xiu-app/src/window.rs:720`, holds one shell at `xiu-app/src/window.rs:74-75` and constructs it with the OS account at `xiu-app/src/window.rs:257-269`. Closing saves window placement and exits the loop (`xiu-app/src/window.rs:537-546`). The session catalogue, root dispatcher and persistent host are proposed integrations.
- **Controls and menus.** `xiu-core/src/controls.rs:76-86` names Circle, Triangle, Square and Cross (the X). Their actions at `xiu-core/src/controls.rs:119-125` are overlay, minimise, maximise/restore and close. `Chrome` holds control state at `xiu-core/src/controls.rs:371-381`. `Circle` defines its hit geometry at `xiu-core/src/overlay.rs:85-99`. Rendering chooses colours, builds pieces and draws the symbols at `xiu-render/src/toggle.rs:94-112`, `xiu-render/src/toggle.rs:218-226` and `xiu-render/src/toggle.rs:417-428`. Native click dispatch toggles the overlay at `xiu-app/src/window.rs:372`. **There is no menu system in Xiu today.** A case-insensitive search for `menu` at `d1f4f73` found no matches under `xiu/crates`. All four controls sit at the upper left (`xiu-core/src/controls.rs:29-32`, `xiu-core/src/controls.rs:50-62`). The action mapping and `xiu-app/src/window.rs:358-394` are the insertion points.
- **Input and browser.** The physical Ctrl+Shift+Backquote shortcut yields to the input method's Process key (`xiu-app/src/input.rs:69-87`). The browser uses a canvas and a textarea for text, paste and composition, with WebGPU/WebGL rendering (`xiu-app/src/web.rs:1-17`, `xiu-core/src/browser.rs:32`, `xiu-core/src/browser.rs:79-94`). It constructs its own browser `Shell` (`xiu-app/src/web.rs:235-246`). T50/T7 require attaching that frontend to an authorized host.
- **Processes and wires.** Linux chooses the account login shell and spawns its PTY (`xiu-pty-host/src/start.rs:46-72`). Windows resolves PowerShell, cmd, pwsh, WSL or SSH profiles, then spawns through ConPTY with empty arguments (`xiu-pty-host/src/start.rs:89-103`, `xiu-pty-host/src/start.rs:106-128`). The PTY session accepts keys and bracketed paste (`xiu-pty/src/session.rs:232-244`). The helper requires pipes on stdin/stdout (`xiu-pty-host/src/main.rs:81-99`). `xiu-stream/src/msg.rs:149-183` and `xiu-stream/src/msg.rs:188-216` define host/client hello, output/input, resize, flow credit, command, busy and end messages. Protocol 1 has an empty capability table. `Agreed` intersects known offers (`xiu-stream/src/hello.rs:19-22`, `xiu-stream/src/hello.rs:45-76`).
- **How the helper ends.** Losing the client starts hang-up (`xiu-pty-host/src/stream.rs:676-685`). Interrupt, close now and cancel are distinct choices (`xiu-stream/src/msg.rs:110-116`, `xiu-pty-host/src/stream.rs:695-709`). A still-busy job can be reported for a new decision (`xiu-pty-host/src/stream.rs:728-754`). OS stop signals feed an interrupt and timed shutdown (`xiu-pty-host/src/signals.rs:16-35`, `xiu-pty-host/src/signals.rs:46-55`, `xiu-pty-host/src/stream.rs:517-530`, `xiu-pty-host/src/stream.rs:733-742`). The Windows window list checks for stray console windows by class/PID (`xiu-pty-host/src/winlist.rs:1-12`).
- **Glyphs.** Grid and page raster versions, face hash/index, size and scale identify a strike (`xiu-glyphs/src/lib.rs:15-35`). Native warm-set loading, upload and checkpointing exist (`xiu-glyphs/src/disk.rs:232-246`, `xiu-glyphs/src/disk.rs:395-405`, `xiu-glyphs/src/disk.rs:485-498`). The disk module is native-only (`xiu-glyphs/src/lib.rs:4-7`). The browser canvas tries symbol faces, tests for missing coverage and can draw a Powerline separator or missing box (`xiu-render/src/canvas.rs:211-233`, `xiu-render/src/canvas.rs:301-322`).
- **Two neighbouring projects.** plugin-xiu-html 0.3.1 loads a document with a viewport and resolver and can begin with local-only resource policy (`plugin-xiu-html/Cargo.toml:18`, `plugin-xiu-html/crates/lhtml-engine/src/lib.rs:377-397`). Its display-list contract is in `plugin-xiu-html/DESIGN.md:9-21`. zeta at `e08e492` has an interactive editor over a terminal interface (`zeta/zeta-exec/src/zle/terminal.rs:12-22`, `zeta/zeta-exec/src/zle/mod.rs:1030-1046`). Its Xiu integration is described as proposed at `zeta/docs/MAP.md:29-36`. Neither checkout establishes that the Xiu window hosts these sessions at the baseline.

## The session catalogue

Read each row with the shared lifecycle below. **Grid** includes keys, committed IME text, resize, selection, copy and deliberate paste. The frontend owns preedit. Clipboard reads by a terminal program are denied. Focused writes follow the terminal's OSC 52 policy. **Page** adds pointer/touch, focus, scroll, accessible controls and form IME. **Panel** adds pointer coordinates in the target's space and a visible release-input control. Files, clipboard exchange, microphone, playback and devices each need their own advertised capability and permission. An ordinary shell accesses files under its OS account. A grid alone grants no file-transfer channel.

### Shells and documents

| Session and placement | Surface, identity and lifetime | Starting point → work to deliver |
| --- | --- | --- |
| **Root shell** · D34/T107, O15/D26 · 1.0, zeta when ready | Grid with trusted root controls. First session for the owner, recovered first on attach. Root-shell exit offers to leave the view or shut down the workspace cleanly. If the shell crashes, keep the host and children available and offer a fresh root shell. | The single built-in shell is the bridge (`xiu-app/src/window.rs:257-269`). Add root-only verbs, λ, tabs and supervised zeta startup. D34 calls for no interim zsh setup. |
| **Local zeta, zsh or bash** · D26/D34, T10/T11 · shell profiles 1.0, full zeta 2.0 | Grid in the owner's OS context. Start the Linux account's login shell or an explicitly selected installed shell. Offer a native zeta profile when ready. Keep each PTY alive across window close. On shell exit show status and offer a fresh session. Ordinary child zeta has no root controls. | Linux login PTY (`xiu-pty-host/src/start.rs:46-72`), zeta editor (`zeta/zeta-exec/src/zle/mod.rs:1033`). Need profile selection in the window, including a native Windows zeta launch. |
| **PowerShell or Command Prompt** · T11, D26/D29 · 1.0 | Grid via ConPTY. Windows PowerShell bridges the native Windows shell profile until zeta is ready. Offer PowerShell 7 if installed and cmd explicitly. Attach under the OS user's session. Query jobs and deliver an interrupt/console close on End. | Named profiles and ConPTY spawn (`xiu-pty-host/src/start.rs:89-103`, `xiu-pty-host/src/start.rs:120-128`). Need root-selected tabs and busy/exit UI. |
| **WSL distro** · T10/T11, terminal design §4.4 · 1.0 | One grid per selected registered distro and guest account. Host pipes run through the distro launcher to a Linux PTY. The helper can report guest jobs. If unavailable, offer an explicitly labelled opaque ConPTY fallback. End the shell connection only. | The Windows WSL profile has empty args (`xiu-pty-host/src/start.rs:95`, `xiu-pty-host/src/start.rs:120-128`). The Linux helper starts a login PTY (`xiu-pty-host/src/start.rs:50-72`). Need distro discovery, selection and routing. |
| **SSH shell** · T11/D29 · 1.0 | Grid through the user's installed SSH client to a remote PTY. Verify the SSH host key, use an OS agent or a user-selected key reference, and show the remote account. A changed key needs review before input. View detach can retain SSH locally. After transport loss, offer a new login unless a known remote session can be rejoined. An opaque close always asks. | SSH executable profile (`xiu-pty-host/src/start.rs:95-96`, `xiu-pty-host/src/start.rs:106-128`). Opaque classification (`xiu-pty/src/running.rs:31-45`). Need a host profile with arguments, trust UI and attachment handling. |
| **Liminal Net shell** · O15/T18/T38, D29 · 3.0 | Grid owned by the peer Xiu. To launch a shell, present the user's assertion and an authority-signed launch permit/ticket. Attaching to an existing shell checks its view or control grant. Authenticate both ends on reconnect and resume only if that host confirms the same live session. End needs authority at the target. Optional file access uses O16. | The local stream negotiates terminal frames (`xiu-stream/src/msg.rs:149-183`, `xiu-stream/src/hello.rs:19-22`). Add the peer session service, permissions, snapshot and reattach protocol. |
| **HTML page or app** · O14/D19/D42 · 2.0 local, 3.0 peer | Page at device pixels on the primary window surface. λ reveals the supporting terminal above it. Xiu owns input and viewport, while the caller's resource policy governs file/asset access. On detach retain document identity, viewport and permitted state. Reopen/reload through the same policy. Protect unsaved edits before release. | Engine and local policy (`plugin-xiu-html/crates/lhtml-engine/src/lib.rs:377-397`). Wire the display list, page focus and document lifecycle into Xiu. D42 supersedes the earlier app-texture suggestion at `plugin-xiu-html/DESIGN.md:171-184`. Separate 3D document panels may still use textures. |
| **Hosted Charts, Integrator, Platform** · D29/D30, T4 · 3.0 | Page for each app under the user's sign-in and app grants. Charts presents chart/data views, Integrator its sources/jobs, Platform its hosts/plugins. Release the view and its GPU resources on detach. Reopen by app/view ID. End a view independently of a feed, job, VM or database. Stopping an owned service requires its own permitted drain. | Xiu's native window currently constructs the line shell (`xiu-app/src/window.rs:257-269`). App input/document retrieval is described at `plugin-xiu-html/DESIGN.md:181-184`. Add the app bindings, owner-scoped views and service shutdown acknowledgements. |

### Desktops, operations and hardware

| Session and placement | Surface, identity and lifetime | Starting point → work to deliver |
| --- | --- | --- |
| **Xiu ↔ Xiu desktop** · T58/D29/D32 · 3.0 | Movable 3D panel per monitor, with full screen on demand. Send scene state, grids and display lists first, video only for content the peer cannot describe. Authenticate both Xiu peers. Share the far screen under the consent rule below. Disconnect releases input/capture/audio. Reattach negotiates fresh consent as applicable. | The current browser/native shells render their own state (`xiu-app/src/web.rs:235-246`, `xiu-app/src/window.rs:257-269`). Add scene exchange, remote control and video fallback. |
| **RDP desktop, Windows or Linux** · T58/D32 · 3.0 | Video/desktop panel, keys and pointer. Use negotiated text input or remote IME, with only one side composing. Authenticate Xiu access with T18 and the RDP endpoint with its own server identity and account. Scope clipboard, audio and files per session, off by default. Disconnect on detach. Rejoin only a session confirmed by the RDP server. Logoff is a separate authorized act. | The window watcher is a console-test diagnostic (`xiu-pty-host/src/winlist.rs:1-12`). Integrate T58's selected IronRDP client (Apache-2.0, D21), consent and panel. Initial T58 excludes unattended secure-desktop control. |
| **KVM device-sharing session** · T58 §1a/D32 · 3.0, Windows USB export later | Panel plus expressly lent input, sound, video, USB or O16 mounts between Xiu peers. Name each device. Keyboard/USB requires consent and a visible banner on both sides, with an immediate local release key. Mounts default read-only and permit a single writer. Return USB, release keys and stop capture on drop, detach or crash. Reattach requires new device grants. | Current stream payloads are terminal messages (`xiu-stream/src/msg.rs:149-183`, `xiu-stream/src/msg.rs:188-216`). Add the device lease, peer-side release on timeout and channel providers. |
| **Log view** · D23/O17/T44, D31 · 2.0 local, 3.0 cross-host shipping | Native read-only record view with filter, follow, pause and copy selection. Admin-only reading at a verified Xiu. Reattach by permitted source and cursor. Show an explicit gap if unavailable. End releases the subscription. Xiu alone hosts the Rust facility. Drain ingestion separately. Retain unanalyzed logs, compress analyzed segments. Only the admin changes log KeyVars locally. | `xiu-stream/src/msg.rs:126-131` and `xiu-stream/src/msg.rs:170-176` carry levels and helper records. Add the authorized facility subscription, backlog cursor and native view. |
| **Container or Kubernetes exec** · new profile, D29/T58 · proposed 3.0 | Grid using docker/podman exec or kubectl exec. Select the context, namespace, container and principal before attach. Enforce daemon or cluster RBAC as well as Xiu grants. End the exec channel. The container/pod and its volumes have a separate lifecycle. Treat remote jobs as opaque. A replacement pod requires an explicit new attach. | Docker, kubectl and Podman are recognized as opaque carriers (`xiu-pty/src/running.rs:31-45`). Add the Platform selector, identity check and exec adapter. A container running headless Xiu can instead present a T58 scene. |
| **VM console** · T58 C8/D29, new console profile · proposed 3.0 | Platform's Hyper-V/libvirt providers select an existing guest by stable ID. Use a grid for a serial/text console, a panel for a graphical console, or the Xiu/RDP routes above. Require hypervisor console permission and any guest login. Release console handles on detach. Stop/start guest is a separate provider action with its own authorization. | Baseline workspace `xiu/Cargo.toml:3-16` and single shell `xiu-app/src/window.rs:74-75`. Add provider discovery, endpoint binding, console attach and reconnect. |
| **Serial or USB console** · new · later, local first | Byte stream on a grid. Choose the port/device identity, baud, parity and flow control. Require OS device access and exclusive ownership for writes. Use explicit encoding for typed or pasted text. Break and line toggles are separate deliberate actions. Release the port on detach or unplug. Reopen only a confirmed matching device, with no queued input. | Existing input goes to a PTY (`xiu-pty/src/session.rs:232-244`). Add serial enumeration, device ownership and settings. Raw USB forwarding belongs to KVM. |

For every T58 desktop, require far-side consent for each session unless the same Liminal user is verified, and show a persistent banner at the far end. Disable shared-screen control if an endpoint cannot enforce the rule. Clipboard, files, audio and devices default off. Audit actor, target, timing and grants without recording frames, keystrokes or clipboard contents. Release unused plugin resources after disconnect. See `planning/logs/2026-12-06/t58-remote-desktop/considerations.md:72-96`.

A custom external-command profile (new, later as a named profile) can also host a user-installed Mosh or LXC client. Give it the local-shell grid, the target tool's authentication and the SSH row's opaque close rules. Resume only when that tool confirms the same remote work. Xiu already classifies both names as opaque (`xiu-pty/src/running.rs:31-45`). A dedicated reconnect adapter would be new work.

### Ways to attach and additional content

| Kind and placement | Surface, identity and lifetime | Starting point → work to deliver |
| --- | --- | --- |
| **Detached or headless work** · D34, T6/D29 · window detach for 1.0 shells, local headless API 2.0 | Any session can lose its view. Headless mode creates or attaches through the owner's root with local IPC trust and no window, GPU or audio requirement for a grid stream. Keep bounded output and a snapshot for reattachment. End only by authorized root or orderly host shutdown. If the host disappears, the viewer marks the session unknown pending reconciliation. | The helper hangs up on client loss (`xiu-pty-host/src/stream.rs:676-685`). Add the background owner, authenticated attachment API and snapshot delivery. |
| **Browser viewer** · T50/T7/D31 · 2.0 local, 3.0 remote | Attachment to allowed sessions on Xiu. Draw grids/pages/scenes in WASM, play permitted audio, use a DOM bridge for IME/accessibility. Local viewer uses the login's loopback route. Remote viewer signs in to the serving gateway. WebSocket carries Liminal Net protocol 2. Reload detaches the viewer. On return, verify its identity again and send a fresh snapshot. Closing the page releases its input/audio lease. | Browser canvas, textarea and local shell (`xiu-app/src/web.rs:1-17`, `xiu-app/src/web.rs:235-246`). Add host selection, authenticated transport, attachment grant and redraw. |
| **Terminal objects in a shell tab** · T56/D31 · 2.0 local, 3.0 across hosts | Additional content within an existing session. A grid can show a table, image or scene. Start audio/video only on request. Validate state and sizes against the negotiated type. A returned viewer receives a permitted snapshot. Stop playback and release devices on detach. End follows the parent session. | The agreed-types mechanism has an empty table (`xiu-stream/src/hello.rs:19-22`, `xiu-stream/src/hello.rs:45-76`). Add typed transfers and display controls. T56 limits in-band transfers to PNG, QOI and tables. |

## Connections underneath the tabs

**PTY helper after D61 (T125a).** The helper now requires Xiu stream protocol 2.
For each helper, the trusted parent generates 32 fresh random bytes and builds
`xiu_stream::spawn::Grant` with the session root (absolute UTF-8 for Hosted,
empty for Desktop). It installs a private pipe's read end as fd 2 on Unix or
`STD_ERROR_HANDLE` on Windows. Immediately after starting the helper it writes
`Grant::parent_bytes()` to this pipe and closes it. The helper waits up to five
seconds for this record. The key never enters argv, the environment, logs, or
the client stream.

The parent verifies the helper's protocol, then uses `Grant::hello` for one
authorized request. The required HMAC-SHA256 covers the root and all hello
fields. Reusing the key across helpers would allow replay. Hosted requires a
confined directory and still refuses local starts until a sandbox is available.
The ignored C2 check in `xiu-pty-host/tests/c2_stream.rs` illustrates Desktop.

| Connection or layer | Used by | What it carries and where it ends |
| --- | --- | --- |
| OS PTY / Windows ConPTY | Root, local shells, SSH and externally installed exec clients | Bidirectional terminal bytes, size and process lifecycle. The local PTY belongs to the session host. The SSH client or exec tool opens a separate connection beyond it. |
| Stdin/stdout pipe to `xiu-pty-host` (binary `liminal-xiu-pty`) | WSL distro and local host-backed grids | Session host → pipes → helper → guest PTY. Windows selects the distro before launching the helper. The fallback ConPTY path is shown explicitly in the tab's connection details. |
| `xiu-stream` | The preceding pipe, terminal view/host adapter | Framing and flow control, including resize, busy and close. Keep viewer attachment and media negotiation separate from the signed spawn hello. A pipe ending is meaningful to the helper. |
| SSH | T11 | OS SSH client → verified SSH endpoint → remote shell. Conventional SSH trust is specific to that endpoint. Internal Liminal objects and logs use Liminal Net. |
| Liminal Net | Peer shells, hosted apps/pages, log subscription/shipping, T58, objects, remote viewer | Local secure IPC in 2.0. Gateways between hosts in 3.0. PQC only per D23/T18 (ML-KEM-1024, ML-DSA-87, ChaCha20-Poly1305, SHA3). Verify chain, validity, revocation, user assertion and grant/permit for the act. A valid process certificate alone grants no session rights. |
| In-process display list / page resource resolver | Local HTML and hosted app pages | Page engine returns layout/paint state. Xiu owns GPU drawing, input and policy-approved retrieval. Remote resources use a permitted app/renderer node and fingerprinted assets. |
| RDP | Windows/Linux desktops, graphical guest where enabled | Authorized Xiu desktop provider → target RDP service. RDP endpoint security governs that leg. T58's Xiu-side control uses T18/Liminal Net. A saved password is a vault reference. |
| Platform provider channel | Docker/Podman/Kubernetes exec, Hyper-V/libvirt guest console | Provider resolves an authorized target and exposes a PTY, serial, scene or video handle. Starting or powering off a target requires its separate provider permission. |
| Serial / USB serial / KVM channels | Device console, VM text console, KVM | Serial carries device bytes and line controls. KVM lends individually authorized device/media channels over Liminal Net. Keep an input-release path local. |
| WebSocket + WASM WebGPU/WebGL viewer | T50 local, T7 remote | Attachment transport conveys authorized input and updates. WASM draws on the viewer's GPU, WebGL as fallback. In T7 the gateway authenticates protocol 2 inside WebSocket (T18 design §7.10). |

## Create, attach, detach and end

1. **Create.** Root checks kind, profile, identity, target and grants before allocating a host ID. A retry with the same request ID returns the original result. Show *starting* until the provider acknowledges the resource. On partial failure release acquired handles and show the reason under the attempted profile.
2. **Attach or switch.** Root lists only visible IDs. The provider checks view/control rights again, returns state, then accepts input from the controller. Moving keyboard focus transfers or cancels IME preedit, releases pressed keys and suspends the old input path before enabling the new one.
3. **Detach.** Closing the Xiu window drops its views. Reopening finds the same user's sessions in the background host (D34). Keep live PTYs and bounded grid output. Pause subscriptions and release capture, microphones, lent devices and unused GPU surfaces as each row specifies. A page provider must checkpoint editable state or keep its document alive. A remote renderer can be attachment-scoped (`plugin-xiu-html/DESIGN.md:158-165`, `plugin-xiu-html/DESIGN.md:181-184`).
4. **Lose the link or crash.** Disable input immediately. Show *reconnecting* only while a specific peer is being contacted, then *detached*, *ended*, or *unknown* based on evidence. On return, revalidate identity, grants, session incarnation and snapshot cursor. Never replay keystrokes, mutations, device loans or form submissions. A viewer crash is a detach. After a host crash, reconcile surviving backends by identity. A Windows restart ends the local Xiu sessions (D34). A remote job may survive independently. Recover safe document state and saved profiles, and label any new run explicitly.
5. **End.** Root asks what the provider owns and what is busy. An opaque SSH/exec/fallback WSL tab always asks, even at a prompt. Offer cancel, interrupt and wait. If still busy show the named jobs or “remote jobs unknown” and ask again. Stop input, secure outstanding data, flush and wait for the owner's acknowledgement, drain final output, release resources and retain an exit record. A disconnect with unknown remote outcome stays labelled unknown. Repeating End for a finished incarnation returns its recorded result.
6. **Shut down the host.** Distinguish *Close window* from *Shut down workspace*. List affected sessions and services. Persist user state, quiesce providers, flush/checkpoint data holders, drain streams/logs and end root last. Surface any failed acknowledgement. Keep data holders running for a retry where the OS allows. Never force-kill a database holder. On OS sign-out use the available graceful deadline and record incomplete shutdown on recovery. T18 expiry drains the connection and stops new privileged acts. It never authorizes a forced stop.

T18's offline root signs per-system intermediates, including WSL's own. An approved process receives a certificate after its code is checked against the approved manifest, valid for at most 24 hours and renewed only while it lives. An unapproved process can receive a named certificate with zero rights. The proposed cross-host gateway checks the remote chain and forwards a permit naming the user. Both hops are encrypted. Apply the role, grant or short-lived permit required by the act. Require a pair-specific permit for a secret read. Reject expired, revoked, untrusted and valid-but-unauthorized peers before exposing titles, pixels or input. SSH and RDP present their own endpoint trust in addition to any Xiu permissions. The log view requires the admin's permit at verified Xiu. See `planning/liminal-project-plan.md:530-549` and `planning/logs/2026-12-04/t18-design/design.md` §§5–7, especially §§6.2, 6.8 and 7.10.

## The circle and the user's settings

A click or tap on λ always brings root forward (D34). Over a primary HTML app, root appears as the supporting terminal, with the app still drawn at device pixels (D42). Ctrl+Shift+Backquote or **View → Show/hide supporting terminal** toggles that layer. Hiding it returns focus to the previous surface. A secondary click or long press on λ opens the circle menu. Give **Menu** its own target just after the four window controls. These are proposals for host chrome, independent of a document's own menus.

The root CUI works before a graphical picker ships. Example commands are `xiu session list`, `xiu session new <profile>`, `xiu session switch <id>`, `xiu session detach <id>`, `xiu session end <id>` and `xiu settings <group>`. From any content surface, Ctrl+Shift+Backquote reveals root when hidden, and `xiu menu` opens the same circle menu from its prompt. The menu and shell call the same root dispatcher and show the same result. zeta owns prompt behaviour, including zsh plugins and D54's `setopt POWERLINE`. The root/session glyphs and authority belong to Xiu regardless of prompt theme.

| Root destination | What is stored and by whom |
| --- | --- |
| **Terminal** | Per-user KeyVars for default and per-profile font, point size/scale, terminal foreground/background palette, cursor, scrollback row/byte limits. Apply preview to the attached grid. A terminal palette colours text cells. |
| **Connections** | Per-user KeyVars for profile name/kind, saved host and port, account hint, distro/context/peer ID, verified public fingerprint and an opaque credential reference. Resolve SSH agent/key handles, RDP pairs or Liminal Net peer credentials through the user's authorized provider/vault at connect time. Keep private keys, passphrases, tickets and secret vectors out of profiles, menus, history, logs and the glyph cache. |
| **Background** | Per-user backdrop choice, motion, and Mystify on/off. Preview on the workspace behind the content. D20's pre-sign-in backdrop is session-only. The built-in `scheme` and `mystify` commands currently change session display state (`xiu-core/src/shell.rs:155-171`, `xiu-core/src/shell.rs:523-535`). |
| **Preferences** | Per-user KeyVars for default profile, shortcuts, menu text/scale, access needs, tab order and reconnect prompts. Layout saving follows T16. The host keeps ephemeral view focus, input grants and active connections in memory. |

Use the signed-in Login/Xiu user's settings and key-vector interface. The login has a per-user pair store (`src/liminal_login/vault.py:78-89`, `src/liminal_login/vault.py:136-144`, paths from the repo root). D31 moves users/vault into Xiu in 2.0. D30 retires the login pages/process in 3.0. Before sign-in, keep the Q6 presentation preferences (font family/size, default profile and bounds such as scrollback size) with the OS account. Move them into the user's KeyVars at sign-in. Other new settings use session defaults until then. Saving a connection or a credential reference requires a signed-in user. Never write secrets to a settings file or a shell startup file. Log facility settings remain admin-only KeyVars changed locally in Xiu (D23).

## The bottom bar and menus

Draw a tmux-like bar over every session, including a full-window app. Keep λ pinned at the left and the selected tab in view. The bracket/focus outline, kind glyph, short title, state mark and trust label each have a distinct job. Use a scrollable row and an **All sessions** entry for overflow. The list exposes full names, status, owner-visible endpoint and transport. Truncate untrusted titles by grapheme, remove control characters, and reserve mark/trust cells for host-drawn state.

In an 80-column window, the app keeps its viewport when root appears over it.

```text
(λ) △ □ ×   [Menu]   HTML / Inventory
Inventory
Part                            Location                         On hand
Terminal adapter                Rack 2                                 4

[λ root + OS] | [>_ bash + OS] | [* <> Inventory + LOCAL] | [>> 3 more]
```

```text
(λ) △ □ ×   [Menu]   Root / Sessions
┌─ Supporting terminal ─────────────────────────────────────────────────┐
│ λ xiu session list                                                    │
│ 2  bash       connected   local PTY         OS account                │
│ 3  Inventory  connected   HTML page         local verified            │
│ 4  lab        blocked     SSH               host key changed          │
└───────────────────────────────────────────────────────────────────────┘
[* λ root + OS] | [>_ bash + OS] | [<> Inventory + LOCAL] | [>> 3 more]
```

**Glyph choices.** Use the selected font where it covers the shape, then an installed Powerline/Nerd symbol face. For the accessible name, always speak the full kind. A separator can be drawn procedurally. A missing kind glyph becomes its text mnemonic immediately.

| Kind | Shape to look up | Text fallback |
| --- | --- | --- |
| Root / local shell / WSL | Italic λ in red circle / prompt / Linux prompt | `root` / `>_` / `WSL` |
| SSH / Liminal Net shell | Key and prompt / linked nodes | `SSH` / `NET` |
| HTML / Charts / Integrator / Platform | Page / plot / joining arrows / server | `<>` / `CH` / `IN` / `PL` |
| Xiu desktop / RDP / KVM | Screen pair / monitor / keyboard | `XX` / `RDP` / `KVM` |
| Log / container / VM / serial | Ruled list / box / stacked boxes / plug | `LOG` / `CTR` / `VM` / `TTY` |
| Headless / viewer / terminal object | Hollow prompt / eye / framed object | `HD` / `WEB` / `OBJ` |

Use the same D48 cache for menu labels, tab text, λ and glyph icons as for terminal and page text. Resolve the actual face, size, scale and raster version, request the glyph, upload on a miss and tint the mask at draw time. Xiu draws the chrome last on its own GPU path. The bounded GPU atlas evicts by frequency and recency. The owner-only disk tier learns frequent glyphs, checkpoints periodically and on clean exit, then prewarms validated entries. Rerasterize a stale or damaged entry. Browser persistence needs a browser-owned implementation. Drawing must also work with a cold, memory-only cache. Use ordinary hinted glyphs for flat chrome. Keep distance fields for zoom and 3D (D48/D53).

**State and trust.** `+` connected, `~` reconnecting, `=` detached, `x` ended, `?` unknown, `!` blocked. Show trust separately as `OS` (OS account/device), `LOCAL` (verified local IPC), `SSH` (matched host key), `NET` (verified Liminal Net peer), `RDP` (verified RDP endpoint) or `CHECK` (unverified/changed). The details view names both legs where appropriate and spells out permissions such as “view only”. A trust mark conveys identity. Input still requires a live grant. Provide words and shape, plus optional colour. A screen reader announces the full kind, title, selected state, connection state and trust.

**Menu model.** Xiu owns a tree of commands. Each item has a stable namespaced ID, label, optional glyph, scope, required capability, enabled reason and action target. A root-owned registry supplies the same ordered entries to the CUI, keyboard and pointer. The renderer measures text with the shared cache, draws a clipped backdrop/focus row, and places the popup inside the viewport above the tab or below the circle. Hit-test the exact rectangles used to draw, with larger touch targets at small scales. Root, End and trust/consent prompts have reserved identities.

The command model lives in `xiu-core/src/menu.rs`. See [Questions in Xiu’s window](DESIGN-question.md).

```text
Circle / Menu                       Tab / lab (SSH)
  Root terminal                       Switch here
  Sessions                          > Connection details
    New > Shell / WSL / SSH / Net     Copy selection
        > HTML / Hosted app / Logs    Detach view
        > Desktop / KVM / Console     End SSH session...
    All sessions...
    Reattach...                     Tab / Inventory (HTML)
  View                                Switch here
    Show/hide supporting terminal     Reload page...
  Settings                            Page permissions
    Terminal / Connections            Show supporting terminal
    Background / Preferences          End page...
  Close window (keep sessions)
  Shut down workspace...
```

Context actions come from the relevant provider. A shell offers copy/paste and job status, WSL shows distro/helper details, Net shows peer/grant details, HTML offers reload and resource permissions, a hosted app can reopen a view. Desktops offer full screen and release input, KVM lists named device loans, logs offer filter/follow, exec/VM consoles offer disconnect, and serial offers line settings and release port. A headless attachment can request control. A browser viewer can release it. For an ended session offer **Start new** with the old profile and a new ID.

**Reach and input.** A tap on a tab asks root to switch. Arrow keys move highlight within the open menu, Enter activates, Escape backs out and restores focus. Secondary click, long press, a visible actions button or the context-menu key on a focused tab opens its menu. Root's `xiu settings` and `xiu session list` give keyboard access from the supporting terminal. Expose the menu button and bar to accessibility focus on native and WASM, with Tab/Shift+Tab within chrome. Reserve F10, bare Alt and composing keystrokes for programs when they own focus (terminal design §6.8). Browser-reserved tab shortcuts always have a visible equivalent. On touch, a release after a long press cannot also switch the tab.

**Plugins.** A provider declares a kind, action IDs, supported surfaces, target types, localized labels and required grants through the 2.0 plugin API. On registration Xiu validates the declaration and assigns a slot under **Sessions → New** or that kind's tab menu. On unload invalidate its entries and recheck pending actions by ID. Invoke through root with the current target and principal. A child or HTML document cannot register global commands by painting a lookalike. Render disabled reasons for unsupported capabilities and hide resources outside the user's visibility.

**D21.** This design adds no dependency or font. Implement host chrome and fallbacks in Liminal's 0BSD code. Use installed tools through their interfaces. Do not ship a Nerd Fonts bundle or copy shell, hypervisor or device-tool code. Terminal design Q13 permits a checked Powerline symbol font. Verify the actual file, glyph provenance and notices before bundling. Any future connector, codec, icon subset or font needs its own D21 review. GPL, LGPL, AGPL, MPL, CC-BY-SA and OFL material stays outside the tree.

## Questions for the user

1. **How should root divide input between two authorized views?** One input owner with explicit transfer, or allow simultaneous typing? Recommend one owner, with other views read-only. The prompt receives one IME composition and one agreed terminal size.
2. **How should the circle expose its menu?** Keep a labelled Menu target beside the four window controls, or use secondary click/long press with an entry inside root? Recommend the visible target. A first-time touch or keyboard user can find it while a tap on λ still always summons root.
3. **What should root do after connection loss?** Check again automatically, or wait for a manual reconnect? Recommend bounded automatic checks for the same identity and session ID, followed by a manual retry. Ask before opening a fresh SSH shell, lending a device or accepting a changed endpoint.
4. **What should an ended tab leave behind?** Keep the exit status until dismissed, or remove clean exits automatically? Recommend retaining the status and last permitted output by default, with the terminal profile's clean-exit option for users who want it. This preserves the distinction between disconnect and successful completion.
5. **Which new console integrations should come first?** Platform container/VM profiles in 3.0 followed by serial, or local serial first? Recommend container/VM profiles first because T58 already depends on selecting those targets. Keep serial later until a device and line-control requirements are chosen.
6. **Where should an editable page restore from after renderer loss?** An app-provided checkpoint, or an automatic reload of the last location? Recommend an owner-scoped checkpoint when the provider supports it. Otherwise show the prior location and ask before reload if edits may have been lost.

**Reading trail.** For profiles, input, lifecycle and font licensing, see `planning/logs/2026-12-04/terminal-xiu/design.md` §§4.4, 6, 12–14 and Q13. D34 supersedes its top strip and window-close behaviour. Provider boundaries come from `planning/logs/2026-12-04/t18-design/design.md` §§5–7, `planning/logs/2026-12-06/t58-remote-desktop/considerations.md` §§1–3 and `plugin-xiu-html/DESIGN.md:158-184`. For zeta's shell, line editor, plugin compatibility and Xiu integration, see `zeta/README.md:3-9`, `zeta/docs/T65.md:3-5`, `zeta/docs/T76.md:3-11` and `zeta/docs/MAP.md:29-36`.
