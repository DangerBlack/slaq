# Roadmap

Status as of 2027-01-01 (the latest update entry is first). The order is by *how often it forces you to reopen
Slack*, not by difficulty.

Effort legend: **S** a few hours · **M** a day · **L** several days.

The phases below are kept as they were written, because they document the
reasoning. A few claims inside them are older than this header: where they have
been overtaken, an inline note says so.

## Update — 2027-01-01 — 0.17.0

- **Windows (experimental).** Each release now ships
  `slaq-X.Y.Z-windows-x86_64.zip` next to the Linux one: `slaq.exe` with the
  runtime DLLs it needs, built and attested by the release workflow (#84).
  The browser login works on Windows too (Chrome, Edge, Brave or Chromium),
  and the session goes to Windows Credential Manager (#79, #80, thanks to
  masaykh). Not yet tried on many machines: reports are welcome.
- **`slaq` alone starts the app (#90).** No subcommand opens the GUI (the TUI
  in a build without it) instead of printing the help, so a double-click
  works; `slaq gui`, `slaq tui` and `slaq --help` still do. On Windows,
  started from Explorer, no console window stays behind the GUI (#91).
- **egui 0.38 (#86).** The interface moves to the current egui: text is drawn
  by a new font renderer, a little sharper; the layout is unchanged.
- **Dependencies (#83, #85).** wasmtime 51.0.2, keyring 4, secret-service 5:
  the RustSec advisories on zbus 4 no longer apply, with no ignores left.
  Sessions saved by earlier versions are still read.

## Update — 2026-12-15 — 0.16.0

- **Attachments wait in the composer (#77).** Dropping a file, pasting an
  image or picking one with the paperclip no longer uploads it on the spot:
  it waits above the composer (main or thread) with a thumbnail, or its
  name and size. × removes one, Esc clears them, Enter sends them with the
  text as the first file's comment. Files stay with their conversation, and
  one over Slack's 1 GB limit is marked and blocks sending.

## Update — 2026-12-15 — 0.15.0

- **Logs on disk (#75).** Besides the terminal, slaq now writes its log to
  `~/.local/share/slaq/logs/`, one file a day, the last 7 kept. Errors that
  end slaq are in it too. `slaq logs` prints the folder and Settings › Logs
  opens it. Nothing leaves the machine: no telemetry.
- **Joining a huddle as a guest works (#61).** Invited into a huddle in a
  conversation that is not yours (a DM between two other people), slaq now
  gets in through the room the invite names, instead of failing with
  `rooms.join … permission_denied`. The rejoin bar takes the same way.

## Update — 2026-12-15 — 0.14.2

- **Joining a huddle as a guest works (#61).** Invited into a huddle in a
  conversation that is not yours (a DM between two other people), answering
  failed with `rooms.join … permission_denied`: slaq asked for the room through
  that conversation. Now it falls back to the room id the invite carries and,
  if that is refused too, to the invite's own meeting and attendee. The rejoin
  bar takes the same way.

## Update — 2026-12-14 — 0.14.1

- **A new group conversation appears at once** (#71). A group DM someone
  created while slaq was running never reached the sidebar: its messages
  only showed as notifications, and a call from it could not be answered.
  slaq now adds a conversation as soon as Slack announces it, or as soon as
  a message or a call arrives from one it does not list yet.

## Update — 2026-12-11 — 0.14.0

A second design pass, compared against Slack, Discord, Telegram and
WhatsApp, plus the fixes found while using it.

- **Reading**: a "New" line marks where the unread messages start, and a
  "Back to the latest" button (with the count of new messages) appears when
  you scroll up. The composer is one bar with an emoji button.
- **Names and colours**: each person's name takes the colour of their
  avatar, the same everywhere (picked by hashing the user id). The avatar
  colours are part of the palette, any number of them; the light theme mod
  ships its own darker set. Settings → Interface can turn coloured names off.
- **Conversation header**: member count and topic next to the name; call
  and info are icons.
- **Sidebar**: conversations inside a folder are indented, with a coloured
  line per folder, and sorted channels → people → groups, A–Z. A new
  "Frequent" section lists the 10 conversations you write in most. "Unread"
  and "Frequent" are copies: a conversation never leaves its folder. Agents
  and apps moved to the bottom.
- **Threads**: a reply "also sent to the channel" shows which thread it
  answers and opens it. Opening a thread marks it read here and on Slack;
  opening a conversation clears its notifications in the bell.
- **Images** that are still loading keep their space, so the list no
  longer jumps.
- **Fixes**: a received screen share survives retransmitted packets (no
  more broken frames); a long group name or topic no longer widens the
  thread panel or covers the header icons.

## Update — 2026-12-10 — 0.13.2

- **0.13.0: incoming calls ring** (#62). An incoming call showed a bar and
  a desktop notification, and was easy to miss. slaq now plays a soft
  two-note ringtone, synthesised (no sound file), until the call is
  answered, ignored or withdrawn, for at most a minute. Settings → "Ring
  when someone calls me", on by default.
- **0.13.1: a way back into a huddle you were a guest in** (#61). Invited
  into a huddle in a conversation that is not yours (a DM between two other
  people), a dropped call left no way back. A bar now offers to rejoin while
  the huddle runs. Error toasts are also logged, and every hang-up logs
  what asked for it, to pin down the early hang-up in the same report.
- **0.13.2: a huddle's thread is back** (#65). "A huddle started" is the
  huddle's thread; since 0.12.0 its compact row hid the replies and
  reactions. They are shown again, with "Reply in thread" when nobody has
  replied yet.
- **0.12.0 follow-up**: many reactions wrap inside the thread panel instead
  of widening it.

## Update — 2026-12-09 — 0.12.0

- **0.12.0: a design pass over the conversation view.** Nothing new to
  learn; the same screens read better.
  - **Messages.** Names in a real bold face, the time small and muted, the
    text right under the name; a message's lines are as tall as their text,
    so a line break no longer reads as a new message. Grouped messages sit
    together; the space goes above a new author.
  - **System notices** (joins, huddles, topic changes, pins) are one muted
    line with an icon instead of a full Slackbot message.
  - **A header on every conversation**: `#name`, or the person with their
    presence and status, and Call and Info next to them (they left the top
    bar).
  - **The composer says who you are writing to** ("Message #general"); the
    Shift+Enter hint moved to its tooltip. The search field reads just
    "Search messages…".
  - **Sidebar**: rows the panel's width, clickable anywhere; direct
    messages show the person's picture with their presence on it, group
    DMs their head count.
  - **Attachments are cards**, and their `fields` (status, owner, duration)
    are read and laid out in columns.
  - **Threads** show who replied and when, under the parent.
  - **An add-reaction pill** after a message's reactions.
- **0.11.19**: the installer's PATH note says what a missing `~/.local/bin`
  really breaks (only the `slaq` command, not the menu entry).

## Update — 2026-12-09 — 0.11.17

- **0.11.17: screen sharing you can read, and an install script.**
  - **Shared text stays readable on 4K screens** (#47). The frame was
    downscaled to 1080p by keeping one source pixel in four, so one-pixel
    text strokes vanished; it is now averaged. The encoder no longer bursts
    past its 3 Mbps budget: keyframes are capped and sent every 10 s or when a
    viewer asks for one (PLI/FIR, ignored until now) instead of every 2 s,
    which cost packets the viewer saw as a blocky, corrupted picture. Under
    load the share drops to 15, then 10 fps before it lowers the resolution.
    Checked in a live huddle between two slaq clients, 4K sharer.
  - **The release zip installs itself** (#45): `./install.sh` puts slaq, its
    menu entry and its icon in `~/.local` (no sudo; `--uninstall` removes
    them), and `INSTALL.md` explains the rest. The menu entry uses absolute
    paths, which Cinnamon (Linux Mint) needs to show the icon.
  - serde 1.0.230 (1.0.229 was yanked).

## Update — 2026-12-07 — 0.11.15

- **0.11.15: hardening, a quieter UI, and slaq gets a face.**
  - **slaq has its own icon**, in the window, the taskbar and the launcher
    (#43). The release zip now carries `slaq.desktop` and `slaq.svg`; see
    `docs/install.md` to install them.
  - **New releases are announced in the app** (#39): once a day slaq asks
    GitHub for the latest release (no token, no cookie, no identifier) and
    shows a one-line notice with Download and Dismiss. Off in Settings →
    Updates.
  - **Screen capture moved to `xcap`** (#40), replacing the vendored
    `screenshots` 0.6. Build deps add `libpipewire-0.3-dev libspa-0.2-dev
    libclang-dev libgbm-dev`; at runtime only `libgbm1` is new.
  - **Each workspace keeps its own `d` cookie** in the keyring (#35); the old
    single entry is migrated on first start. **A workspace you logged into
    opens without `--workspace`** (#17), and a session Slack refuses offers
    re-login instead of failing quietly.
  - **Security fixes from a review**: links from Slack content open only if
    they are http(s) or mailto (#30); `slaq mods install` takes https URLs
    only, with an optional `--sha256` pin (#31); every hardening step of a
    mod's SQL connection is checked (#32); reassembled huddle video frames are
    capped at 8 MiB and the reassembly is fuzzed (#38).
  - **Smoother UI**: the window rebuilds its view of the state only when the
    state changed (#37), clicks are never dropped when the state is busy
    (#34), and the people search waits for you to stop typing (#33).
  - **Under the hood**: `cargo fmt` and zero warnings in the default build
    (#36), the huddle UI moved into its own module (#42), serde_json 1.0.157
    for two advisories. Releases are built by a GitHub workflow from the tag.

## Update — 2026-12-06 — 0.11.0

- **0.11.0: huddles catch up with the official client.**
  - **Invite people into a running huddle** (#9). An Invite button in the
    huddle window opens the people picker and rings the chosen people with
    `rooms.notifyMember`, as the official client does. The picker now also
    searches the whole workspace (the edge `users/search` cache), so people
    never met in a conversation are found.
  - **Reactions and the raised hand** (#12), sent and shown, on the same
    data-message topics the official client uses.
  - **Mute is visible both ways** (#11, #13): the room is told when we mute,
    and the huddle shows who is muted.
  - **H.264 screen shares** (#14) are decoded, so a share from an iPad or
    Safari shows up. VP9 is still not supported.
  - **The light theme ships with the release** (`light-theme-0.1.1.zip`,
    also on itch.io): `slaq mods install <its url> --grant`. The docs said it
    was on the download page; it never was.
  - **"Open in browser" is gone** from the huddle: screen sharing and viewing
    are native.
  - **The sidebar follows** being added to, removed from or renaming a channel
    (#10), and the browser login follows the Slack window when it moves to
    another workspace URL.
  - **Builds on Rust 1.100**: `screenshots` 0.6 no longer compiled after the
    never-type fallback change; it is vendored with the two affected calls
    annotated, until a fixed release replaces it.

## Update — 2026-12-06 — 0.10.0

- **0.10.0: a mod installs in one command, and Linux can import its Slack
  Desktop session.**
  - **`slaq mods install <.zip | url> [--grant]`.** Download or read the
    archive, check it with the same loader the app uses, move it into place;
    `--grant` shows what the mod asks for (its egress hosts too) and grants it.
    Zip-slip proof, size-capped while streaming, and a failed install never
    touches the working copy.
  - **Importing the Slack Desktop session works on Linux** (first outside
    contribution, #6 by @tsoernes). It had never worked: the key was looked up
    under the wrong keyring attributes, derived with macOS's 1003 PBKDF2
    rounds instead of Linux's 1, and newer cookie stores prefix the value with
    a host digest. The local store is now read from a private RAM snapshot with
    a real LevelDB reader, and a token is only ever sent to a
    `https://*.slack.com/` workspace. Edge can be picked for the browser login
    (`SLAQ_BROWSER`), and the windows carry a Wayland app ID so the dock groups
    them.
  - **Security:** 28 advisories published since 0.9.4 are closed — wasmtime
    51, rusqlite 0.43 (SQLite 3.54), cookie, url. Three are ignored with the
    reasons in `deny.toml` (two "unmaintained" notices, and an AVX-512 bug in a
    backend compiled only on nightly).

## Update — 2026-11-04 — 0.9.4

- **0.9.4: three things that made messages hard to read or to take away.**
  - **Code blocks are no longer altered.** Slack linkifies URLs inside code
    too, so a pasted link arrived as `<https://…>` and those brackets showed on
    screen and came along on copy. They are stripped for real links only — code
    is full of angle brackets that mean something else (`Vec<T>`, `<div>`,
    `a < b`), and those are left exactly as they are. A code block also offers
    a copy button now, on hover so it never covers the first line.
  - **A group mention reads as a name.** Slack often sends `<!subteam^S099…>`
    with no label, and the id went on screen. The workspace's groups are loaded
    at startup (`usergroups.list`) and the id is resolved against them.
  - **The sidebar's scrollbar is back at the panel's edge.** `ScrollArea`
    shrinks to its content by default, so with a search active the bar sat
    beside the longest result, dozens of pixels inside the panel.

## Open — the `webrtc` stack is nine breaking minors behind

`webrtc` is pinned at 0.12 while upstream is at 0.21. Everything about calls
sits on it — SDP, DTLS, SRTP — including the workarounds in
`docs/huddle-protocol.md` (the SRTP_AEAD_AES_256_GCM panic, the TURN-over-TCP
gap). The upgrade is therefore its own branch, and the only honest test for it
is a real huddle.

It also carries a security bill: `RUSTSEC-2026-0387` (timing variability in
`crypto-bigint`, used by `webrtc-dtls` for the key exchange) can only be closed
once `elliptic-curve` takes `crypto-bigint` 0.7 and `webrtc-dtls` follows. Until
then it is ignored in `deny.toml`, with the reasoning written there.

## Update — 2026-11-03 — 0.9.3

- **0.9.3: the caret goes where you are about to write.** Opening a
  conversation — sidebar, Ctrl+K, a jump out of search or mentions — or opening
  a thread puts the caret in that composer, so you can start typing at once.
  Noticed as a change of the open conversation between frames rather than hooked
  onto each of the half-dozen call sites, so no way in is left out; keyed by the
  channel's id, because the sidebar reorders under the selection on its own and
  a reordering must not steal the caret.
  - The caret lands **after** the conversation's restored draft. A `TextEdit`
    that takes the focus while empty stores a caret at 0, and the draft arrives
    on the same frame, just before the composer is drawn: without this you would
    be typing at the start of your own unsent text.
  - The 38 UI snapshots were re-recorded: the composer now draws its focus ring.

- **0.9.3: text in a message can be selected, and a link's address copied.**
  Links, mentions and channel references were drawn `selectable(false)`, which
  made each one a hole in the message: a selection could not cross it, and one
  that started on it selected nothing — so whether selecting worked depended on
  where you began the drag. `Label` unions the click sense with the selection
  one, so they stay clickable. Right-click on a link now offers **Copy address**
  (`gui.copy_address`), on message links and on attachment titles: the address
  is what a link hides, and the only way to get it was to open it in a browser.

## Update — 2026-11-03 — 0.9.2

- **0.9.2: the `@` / `#` completion is usable again.**
  - **A name could not be picked with the mouse at all.** egui drops a widget's
    focus the moment a mouse button goes down outside it, and the popup sits
    above the composer, so the press unfocused the composer, the entry stopped
    being drawn, and the release found nothing to click. The completion now
    survives a click on its own popup, and hands the focus back afterwards.
  - **In a thread the keyboard did nothing.** Both composers are drawn in the
    same frame and shared one completion state; the main one, drawn first, ate
    the Enter and then cleared the list because it had no focus. The completion
    now belongs to one composer (`complete_owner`) and every step is a no-op
    for the other.
  - **A tagged channel read as a raw id.** Slack echoes a sent message with the
    name dropped (`<#C123>`), so `#generale` came back `#C09ABCDEF`. The id is
    resolved against the workspace list, which also keeps a renamed channel
    reading by its current name.

## Update — 2026-11-03 — 0.9.1

- **0.9.1: images no longer abort the client.** Every decoded image — an
  attachment, a preview, a custom emoji, an avatar, each frame of a GIF — is
  scaled to fit within the GPU's maximum texture side, further capped at 8192.
  Before this, a long screenshot shared in a channel (1488x21601 was the real
  one) panicked inside egui's painter the moment it was drawn, which aborts the
  process: the client died on startup for anyone whose history held one, with no
  way to get past it from inside the app.

## Update — 2026-10-18 — 0.7 to 0.9

- **0.7.0:** GUI. Resizable sidebar, day dividers in the timeline, animated GIFs,
  rounded badges. 0.7.1 and 0.7.2 fixed sidebar-width persistence, GIF memory
  and a flickering message toolbar.
- **0.8.0:** the mod runtime rework. Each mod runs on its own thread with no CPU
  budget, background work, cancellable requests, and a **Running mods** window
  with Stop/Reload. Details in `docs/mods/execution-model.md`.
- **0.8.1–0.8.2:** the user picks a mod's channels and hosts in the app, and a
  mod's saved secrets survive its updates.
- **0.9.0:**
  - mods can read channel history and threads (paced per mod);
  - **secrets are stored in the real OS keyring.** Before 0.9.0 the keyring
    library ran without a backend, held secrets in memory, and lost them at
    exit.
- **Mods** have their own roadmap: [`docs/mods/roadmap.md`](mods/roadmap.md).
  The Light theme is attached to every GitHub release since 0.11.0 and is on
  itch.io; Second Brain lives in its own repository.

## Update — 2026-10-13 — GUI design system · ✅ landed in 0.5.0

The interface had grown ad hoc: ~40 hardcoded colours in `gui/mod.rs` (the TUI
has its own), no token layer, and everything on egui's default dark grey.

Landed in **0.5.0** (`feat/ui-design-system`):

- **A design system.** `src/theme/mod.rs` defines every colour by **role**
  (`danger`, `bg_panel`, `mention_self_bg`, …) and one dark identity, "Slate +
  Signal Indigo". `gui::install_style` pushes it into egui's `Visuals`; call
  sites ask for `PAL.<role>` and never write a value. The source of truth is
  `design-system/slaq/MASTER.md`.
- **Enforced, not by convention.** Two tests check WCAG 2.1 AA — every role pair
  *and* egui's derived `weak_text_color()` — and
  `no_raw_colours_outside_the_theme` (best-effort: egui's named colours in
  `gui/mod.rs`) blocks a raw colour. They have caught muted text (4.20:1), the
  mention pill (3.7:1) and the derived weak colour.
- **Surface hierarchy.** Sidebar/top bar/panels sit on `bg_panel`, the
  conversation on `bg_base`; before, every surface was the same grey.
- **Hierarchy and rhythm.** Read conversations are muted, unread primary+bold,
  the open one primary; 36px avatars; a conversation inset; a hover wash.
- **Dialogs are modals** (scrim + input blocked); the app's own dialogs also
  carry a visible Cancel.
- **Message grouping** (same author, same *local* day, within 5 minutes) and a
  composer whose send is the accent primary action, with a Lucide paperclip
  (not a 📎 emoji) in both the conversation and the thread.

Still open: a built-in **light palette** (themes are a mod for now, not a
setting); an individual pass on the remaining screens (search, settings,
notification centre); focus/keyboard/reduced-motion. The `mods`-feature dialogs
still use a plain `Window`.

## Update — 2026-10-13 — Themes via mods · 0.6.0

The palette is a runtime value (`theme::palette()`/`set_palette`); a mod declares
`ui.theme` (role → `#rrggbb`, capability `ui.theme`) and the GUI merges it onto
the default, applying it at load and reverting when the mod is gone. Lenient by
design: an unknown role or bad hex is ignored, no contrast policing — an
unreadable theme is the user's to remove. So a light theme ships as a mod, not a
built-in.

## Update — 2026-10-10

Landed since the last revision:

- **Channel and group-DM management**: create (public/private), rename, topic,
  invite, remove a member, leave, archive — in the GUI and the CLI, on the
  `xoxc` token (validated against the live API).
- **Typing indicator, on receive**: `user_typing` shows "… sta scrivendo" above
  the composer and clears on its own. *Sending* it is still missing.
- **Ctrl+K** quick channel switcher, putting the caret in the sidebar filter.
- **Full names** instead of nicknames, everywhere.
- **Settings window** (gear in the top bar): language (it/en), interface scale,
  desktop notifications on/off, version.
- **Error toasts**: a failure pops in the corner, not only in the status line.
- **Clickable `#channel`** in messages.
- **Pointing hand over everything clickable**, with a guard test.
- **Screen sharing is native**: send and receive, VP8 by default.
- **Re-login on an expired session**: the chat stays on screen and a dialog
  asks *"Rientra / Più tardi"*, instead of jumping straight to the login screen
  on one failed request.
- `--version` says `slaq`, not `slack`.

Still open (roughly most to least annoying):

- **Link/media previews** — attachments already show image thumbnails, but a
  link's `image_url` (the unfurl) is not drawn.
- **Sending the typing indicator.**
- **Archive button in the GUI** (the CLI already has `channel-archive`).
- **Syntax highlighting** in code blocks (`syntect` costs a few MiB).
- **Multi-workspace** — one workspace at a time.
- **Packaging + SBOM.**
- **TUI parity** — see the note at the bottom.

---

## Phase 1 — Stop reopening Slack to work

These are the four gaps that, on their own, send you back to the official
client several times a day.

### 1.1 Backward history · ✅

Only the last 50 messages are shown (`WINDOW` in `app/mod.rs`). Scrolling to
the top does nothing.

The API already exists: `conversations_history_range(channel, limit, None, latest)` with
`latest = oldest_ts` in cache — `slack history --older` uses it. What's missing:

- `App::load_older(channel_id)`, which asks the cache for the `oldest_ts`, downloads
  and calls `upsert_messages`;
- in the GUI, intercept scrolling to the top: `ScrollArea` exposes the offset, and
  when it's zero `load_older` is called only once (a "loading in progress" flag is
  needed, otherwise it fires every frame);
- preserve the position after insertion, otherwise the view jumps.

The cache makes the second pass instant, so it should be done before the rest:
it also makes search more useful.

### 1.2 Multiline composer · ✅

Today it's `TextEdit::singleline`: no Shift+Enter, so no structured messages and
no code blocks.

- `TextEdit::multiline` with height growing up to ~6 lines;
- Enter sends, Shift+Enter adds a newline (in egui you tell them apart by reading
  `modifiers.shift` before consuming the key);
- also applies to the thread box.

### 1.3 Sending files and images · ✅

No upload method. Pasting a screenshot is half of technical conversations.

Done with the three-step flow — `files.getUploadURLExternal`, POST of the
content to the returned URL, `files.completeUploadExternal` with the channel —
verified that it accepts an `xoxc` token.

Paste from the clipboard exists (2026-10-01): egui exposes only text, so
the image is read from the system with `arboard` and a temporary PNG is saved
that enters the same upload flow. The key is intercepted on **release**:
`egui_winit` recognizes `Ctrl+V` as a clipboard command and returns without ever
emitting the key event, so nothing arrives on press.

### 1.4 Editing and deleting your own messages · ✅

`chat.update` and `chat.delete`. A typo today just stays there.

- context menu on your own message (`response.context_menu`);
- editing reuses the composer, with a status indicator;
- incoming `message_changed` / `message_deleted` events are **already
  handled** by `ws::cache_op`, so the update is free.

---

## Phase 2 — Daily friction

### 2.1 `@` autocomplete · ✅

The 438 users are already in `AppState::user_names`. Typing `@` opens a
filtered popup; choose with arrows and Enter/Tab.

In the composer you write `@Nome Cognome`; the `<@U123>` form that Slack
interprets is applied only on send (`app::resolve_mentions`). Injecting it
right away made the text unreadable and moved the cursor into the middle of the
mention. For Tab to select instead of changing focus, `lock_focus` is needed on
the `TextEdit`: egui consumes Tab at the start of the frame, before it can be
intercepted.

Same mechanics for `#` on channels, which are already in memory.

### 2.2 Message search · ✅

`search.messages`, verified with `xoxc`: 3918 results in the workspace. A results view is
needed with channel, author, date and excerpt, and jumping to the message in context — which
requires 1.1, otherwise you can only jump within the last 50.

Meanwhile the sidebar search already covers channels and people.

### 2.3 Copying the permalink · ✅

`chat.getPermalink`, or build it from team + channel + ts. Practical
prerequisite of forwarding: often pasting the link is enough.

### 2.4 Forwarding a message · ✅

Slack has no dedicated method: you send the permalink, which the recipient
sees expanded with author and text — that's what the official client does too.

---

## Phase 3 — Polish

- **Link preview image** · S — we show title and text but not
  `image_url`. The authenticated image path already exists.
- **"typing" indicator** · receive ✅ / send open — `user_typing` is handled on
  receive; sending it is not done yet.
- ~~**Presence**~~ · ✅ — see below.
- **Syntax highlighting in code blocks** · M — `syntect`
  costs a few MiB of binary: weigh whether it's worth it.
- ~~**Quick channel shortcut (Ctrl+K)**~~ · ✅

### Unread out of view · ✅

The sidebar is more than a hundred entries long: an unread channel outside the
visible part gave no signal. Now a strip above and below the list says how many
there are on that side, in red if there's a mention, and clicking takes you there
without opening — opening it would mark it as read, and someone just checking
didn't ask for that.

The rows are all drawn, even off-screen, so the position of each one is known
and the comparison with the window is exact (`split_unread`). Two non-obvious
details: the count is known only **after** drawing the list, but the strips go
above and below it — the previous frame's values are used, requesting a redraw
when they change; and the space for the bottom strip must be **reserved
beforehand**, because the list takes all the remaining height and whatever is
drawn after has no room left.

A channel inside a closed folder isn't drawn at all: the count ends up on the
folder header, which is marked in turn.

---

## Presence, status and quiet hours · ✅

Three pieces of information from three different sources, all verified against
the real API:

- **Presence**: `{"type":"presence_sub","ids":[…]}` over the WebSocket. The
  detail that cost time: it must be sent **after** the `hello` event. Before
  the handshake the gateway drops it silently — no response, no error, no
  event. The response is batched
  (`{"type":"presence_change","presence":"away","users":[…]}`) because the URL
  already carries `batch_presence_aware=1`, and a snapshot of all subscribers
  arrives right away, then the changes. `presence_query` exists but only gives
  the initial snapshot, so it's not needed. A numeric `id` on the message is
  optional.

  The subscription covers only the people in the sidebar — 43 here, not the
  438 of the workspace — and is re-sent when the list changes, because
  `presence_sub` replaces the previous one instead of adding to it.

- **Personal status**: `profile.status_emoji` and `status_text` already arrive
  with `users.list` on first load, so at zero cost; `user_change` events keep
  it updated during the day.

- **Quiet hours**: `dnd.teamInfo`, which accepts a list of users —
  `users.getPresence` ignores the plural and answers only for yourself, so it's
  not usable for the sidebar. Watch out for `dnd_enabled`: it says a schedule is
  *configured*, not that it's active right now. It counts only if the moment
  falls between `next_dnd_start_ts` and `next_dnd_end_ts` (`app::in_quiet_hours`).

In the sidebar presence takes the place of the symbol: a solid green dot if online, an empty ring if away, a moon if in quiet hours — which
wins over the rest, because that's what decides whether to message now. The status
emoji follows the name, with the full text on hover.

### Color emoji · ✅

The standard emoji were gray because `ab_glyph`, the rasterizer under
egui, reads **only monochrome outlines**: neither colored bitmap fonts
(CBDT, like `NotoColorEmoji.ttf`) nor colored vector ones (COLRv1).
No color emoji font can be loaded, whatever it is — color is only possible
through images.

Slack itself serves the images, and they're exactly the Google ones from the
official client:

    https://a.slack-edge.com/production-standard-emoji-assets/14.0/google-medium/{sequenza}@2x.png

PNG 44×44, about 3 KiB. It's the same host from which avatars and workspace
emoji are already downloaded, so no extra third party, and it reuses the on-disk
cache that never expires: each emoji is requested only once in its lifetime.

The file name is the **entire** codepoint sequence, variant selectors
included: `:female-detective:` is `1f575-fe0f-200d-2640-fe0f`, and the same
without `fe0f` doesn't exist. This is why `emoji_sequence` doesn't go through
`unicode_emoji`, which returns the reduced form for the font.

One image covers the entire sequence, so three things a font doesn't compose
solve themselves: ZWJ sequences (`:female-detective:` showed ♀), skin tones and
flags.

Out of 40 random emoji from our list, 39 are there; the missing one was
`:maracas:`, newer than the 14.0 set. The monochrome font remains as
a fallback, also for when you're offline.

All emoji go through it, including those of folders and statuses: they were
the last two places with the font glyph.

Watch out for a detail that hid the problem for a long time: downloading
happens in a separate task, and until the image is there the fallback is drawn.
Without explicitly requesting a redraw when it arrives, the fallback stays
until something else moves the interface — and it seemed that color worked for
some emoji and not others, depending on what was already in cache from a
previous session.

### Note on fonts

Egui doesn't include Noto Emoji but a **subset**: 752 emoji out of about 1900.
Measured against our map of 3670, **59%** of them were drawable — the
others turned into empty squares, and it's the same reason
`male-mechanic` appeared empty in the folder headers.

Now the whole font is bundled (`src/gui/data/`, OFL): **100%** coverage,
865 KiB in the binary and no measurable difference in memory (115 MiB
versus 116 before), because the glyph cache grows only for the ones drawn.
Color emoji fonts are not an option: they're CBDT bitmaps and `ab_glyph`
doesn't read them.

Two precautions remain: the variant selector `U+FE0F` is always removed
(on its own it produced a second small square next to the emoji), and a glyph the
font doesn't have falls back to the short name — still needed for the
workspace's custom emoji, which no font can contain.

Dots and arrows, instead, are **painted, not written**. None of the geometric
shapes is of use: neither `U+25CF` (dot), nor `U+25B2`/`U+25BC` (large
triangles), nor `U+25BE`/`U+25B8` (small ones, the folder ones), nor
`U+2191`/`U+2193` (arrows) exist in the fonts that egui loads, not even with the
whole Noto Emoji. The folder arrows had always been small squares, mistaken
for decorations. For three vertices it's not worth depending on a font.

### Bot messages · ✅

`text` is the fallback Slack sends for notifications and screen readers:
it's **flattened**, and for app messages it loses the links. The message GitHub
uses to report a review is the example — in `text` the PR title is
plain text, in `blocks` it's the link, which is the very reason for the message.
So blocks are preferred when an app composes them (`display_text`).

`rich_text` blocks are the exception: they're the rendering of what a person
wrote, and the corresponding `text` already has all the markup.


Modern integrations leave `text` empty and put everything in `blocks`, both
at the top of the message and inside attachments. We used to read only `text`
and then the attachment `fallback`, which is at the discretion of whoever
writes the bot: the one from `ci_e2e` contained `[no preview available]` for
every message, so the channel was a column of unreadable lines. Now the blocks
are read (`app::blocks_text`).

The author was "?" because those messages have neither `user` nor
`bot_profile`, only `bot_id`. The `bot_id` is kept as identity and resolved
with `bots.info`, once per bot: name and icon end up among the user
names, so the rest of the client doesn't have to know it's a bot.

Resolution must be hooked **where messages enter the state**
(`spawn_resolve_bots`), not where a conversation is opened: loading is
asynchronous, so asking right after starting it still finds the old list.
That was why the id appeared sometimes and not others, and why it stayed on
messages arriving from the WebSocket or from scrolling back.

### Dates, nested links, groups · ✅

Three defects of the same parser, found on Google Calendar messages.

`<!date^1790762400^{time}>` ended up in the `<!here>` branch and came out
raw: Slack leaves it to the client to write the date in the reader's
timezone. Now the placeholders are expanded (`{time}`, `{date}`, the `_pretty`
variants that say "today" only if it really falls there).

In the same branch the label after the bar was discarded, so
`<!subteam^S123|@devs>` showed the id instead of the group name.

There's a corollary that only shows up on a real URL: entities must be skipped
while looking for the closing delimiter. An `_` inside `utm_source`
closed the italic halfway through the address, breaking the link — it
happens on every message n8n sends, because it signs off with a link full of
`utm_` parameters. It also applies to emoji names (`:white_check_mark:`). For
code between backticks, instead, nothing is skipped: there the content is
verbatim.

The third was the deepest: emphasis contained **raw text**, not other
spans. A `*<url|testo>*` — like the title of every calendar event —
left the link markup on screen instead of the link. Now `Bold`,
`Italic` and `Strike` contain `Vec<Span>` and the rendering propagates
emphasis to what's inside. `Code` stays verbatim: there the markup is content.

---

## Notifications · ✅

The worst defect found so far, and invisible to any test that wasn't
end-to-end: **the first real notification made the client abort.**

`notify_rust` opens a synchronous D-Bus connection that internally starts its
own runtime; calling it from a tokio thread panics the process with
«Cannot start a runtime from within a runtime». It had never been
seen because `slack notify-test` runs from the command line, outside the
runtime: the test command worked and the real thing didn't.

Now it goes through a system thread (`notify::show_detached`), which has no
tokio context. `spawn_blocking` is **not** enough: those threads stay inside the
runtime context and the problem reappears identically.

In the body, mentions are written by name: `to_plain` leaves the id, because
it's the wrong level at which to know the names, but in a notification «@U01ABCDEF»
defeats half the message.

The rules remain Slack's: only a direct message, an explicit
mention or an `@here`/`@channel`/`@everyone` is notified. An ordinary message
in a channel just makes a badge.

A second defect, sneakier than the crash because it left no traces:
**without the `urgency` hint GNOME doesn't open the banner.** In the
absence of declared urgency it treats it as low priority, and low-priority
notifications only end up in the clock's drop-down list. The symptom was «you
hear the sound but see nothing». It was found by comparing line by line
what `notify-send` sends — which was visible — with our call, which
sent empty hints.

Diagnosing a notification requires looking at who actually sent it:

    dbus-monitor "interface='org.freedesktop.Notifications',member='Notify'"

The `appname` field distinguishes ours (`slack-rs`) from those of the official
client (`desktop-entry = snap.slack`) — without that check it's easy to
mistake a Slack notification for one of your own.

---

## Debt: the TUI

Everything added after the `app`/`ui`/`gui` split is **GUI
only**: folders, reactions, images, attachments, colored mrkdwn, search,
badges.

The TUI has channels, messages, threads and sending. The core is shared, so
porting a feature costs only the drawing — but there are still quite a few
features.

Three paths, to be chosen deliberately:

1. **Parity** — every feature in both. Doubles interface work
   forever.
2. **Read-only TUI** — read and reply over SSH, the rest in the GUI.
   Honest and near-zero cost; it should be written in the README.
3. **Port only the essentials** — folders, badges and colored mrkdwn, which are
   the ones you really notice missing.

Option 3 is probably the right compromise, but it's a product decision,
not a technical one.

---

## Out of scope for now

**Native calls.** ✅ They **work** as of 2026-09-30: two-party call
verified, and as of 2026-09-30 **in use**: first real work call
sustained by the client, with echo and noise cancellation, without a headset.
`F2` in the GUI joins a call. The blocker was the SRTP
encryption profile (we offered GCM first, the SFU chose it and couldn't
decrypt us). Details in `huddle-protocol.md`.

**Screen sharing is native too** (2026-10): sending in VP8
(`calls/screen_send.rs`), receiving Slack's AV1, or VP8 from other clients
(`calls/screen.rs`). The browser is no longer needed for calls or for sharing.

As of 2026-10-01 **incoming calls** are also visible: `huddle_invite`,
`huddle_invite_cancel` and the three `sh_room_*` (protocol in §11) become a
ring next to the channel in the list, a bar with Answer/Ignore, and a
system notification. Only a direct invite rings: in a channel the call
is just visible.

What follows is the description of the blocker, now **fully overtaken** —
remote audio, echo cancellation and screen sharing all work natively today — and
kept only for the record:

**(historical)** The protocol is mapped and works up to `SUBSCRIBE_ACK`
(see `huddle-protocol.md`), but still missing are: the blocker documented there,
remote audio playback, echo cancellation — and for screen
sharing a second Chime protocol never analyzed. Meanwhile `F2` opens
the huddle in the browser, where everything works, including seeing someone
else's screen. *(The last part was the prognosis at the time; it turned out
wrong: the client does have a video window now, and native sharing landed in
2026-10.)*
