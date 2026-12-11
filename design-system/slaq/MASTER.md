# slaq — design system

The single source of truth for how the **GUI** looks. Colour lives in
`src/theme/mod.rs` (roles → values) and is applied in `gui::install_style`. Call
sites ask for a **role** (`pal().danger`); a raw `Color32::from_rgb(…)` outside
`src/theme/` is a bug.

Status: **dark only as the built-in**, but the palette is now a *runtime value*
(`theme::palette()` / `set_palette`), so it can be replaced: a **mod** overrides
roles declaratively through the manifest `ui.theme` key (capability `ui.theme`),
merged onto `Palette::DARK`. There is no built-in light theme and no in-app theme
picker — theming is a mod (`docs/mods/manifest-v0.md`). The host does not police
contrast in a mod theme; an unreadable one is the user's to remove.

## Identity: "Slate + Signal Indigo"

A cool slate neutral ramp with an indigo accent: calm and corporate, and
deliberately unlike Slack's aubergine-green. The identity comes mostly from the
**neutral ramp + surface hierarchy + spacing**, not from the accent alone.

Direction per the ui-ux-pro-max data: *Minimalism & Swiss* for a business
messaging tool — restrained, grid-based, high contrast, motion as feedback only.

## Colour roles

Surfaces are ordered from the page back to the front. The separation between
them is what gives the interface its hierarchy.

| Role | Dark | Used for |
|---|---|---|
| `bg_panel` | `#090C12` | sidebar, top bar, thread / channel-info panels |
| `bg_base` | `#0B0E14` | conversation surface (the page) |
| `bg_input` | `#11161F` | text fields (composer, search) |
| `bg_elevated` | `#161B24` | popovers, dialogs, menus, cards |
| `bg_hover` | `#1C2230` | hovered rows and widgets |
| `bg_active` | `#213156` | the selected conversation |
| `border_subtle` / `border_strong` | `#202836` / `#2E3A4D` | separators / widget outlines |
| `text_primary` | `#E6EAF2` | message text, names |
| `text_secondary` | `#9AA6B8` | secondary labels |
| `text_muted` | `#7E8A9B` | timestamps, hints, weak text |
| `text_on_accent` / `ink` | `#08122B` / `#14161A` | text on accent / on light chips |
| `accent` | `#6E8BFF` | brand, focus, selected, primary actions |
| `link` | `#79B8FF` | URLs, hyperlinks |
| `success` / `warning` / `danger` / `info` | `#3FB950` / `#D9A441` / `#E5534B` / `#58A6FF` | states |
| `mention_self_bg` / `_fg` | `#E5B84B` / `#1A1508` | a mention of yourself |
| `mention_other_fg` | `#E5B84B` | a mention of someone else |
| `unread_badge_bg` / `_fg` | `#E6EAF2` / `#14161A` | unread count pill |
| `danger_fill` / `on_danger` | `#C43C34` / `#FFFFFF` | mention pill, filled danger buttons |
| `reaction_bg`, `code_bg`, `quote_border` | `#1C2230`, `#161B24`, `#6B7686` | message decorations |
| `favorite` | `#E8B84B` | the favourite star (decoration, not a warning) |
| `presence_active` / `_away` / `_quiet` | `#3FB950` / `#6B7686` / `#8C8CE0` | presence marks |
| `scrim`, `danger_bg` | `#000` (+alpha), `#3A1E1E` | modal dim, error toast fill |

Avatars: the 8 pastel fills in `theme::AVATAR`, chosen by hashing the user id.

## Type & spacing

From `gui::install_style`: body 15px, small 12.5px, heading 22px, monospace 14px;
item spacing `(6,3)`, interact size `≥26px`, one corner radius (8px, windows 10px),
no size change between widget states — colour marks state. Type is Noto Sans
(regular/bold/italic), with Noto Emoji and a Symbols subset as fallback.

Messages, three levels: the author in **Noto Sans Bold** (the real face, not
`strong()`, which only brightens), the time in *small* and `text_muted`,
bottom-aligned with the name, the body at 15px. Rows of text (the header, each
line of a body, a button's label) take their text's height, not the 26px
`interact_size` meant for controls: the body sits right under the name, and a
line break reads as a line break, not as a new paragraph.

Space goes **above** a new author (8px), never under every message: messages
grouped under one header sit together. System notices (joins, huddles, topic
changes, pins) are one muted body-size line with a 14px Lucide icon where the
avatar goes, and they never group.

A conversation opens with a header: `#` muted and the name in 17px bold (for a
DM, presence, name and status), with its actions, Call and Info, on the right.
The top bar keeps only what is global: search, saved, settings, notifications,
profile.

Sidebar rows are 28px and clickable across the panel; the open conversation is
an `accent_tint` band the row's width, hover a `bg_hover` band. A DM shows the
person's 18px picture with the presence dot on its corner (ringed in
`bg_panel`); a group DM a tile with its head count; a channel `#`.

An attachment is a card: `bg_elevated`, a 1px `border_subtle` hairline, 6px
radius, 10px padding, at most 560px wide, its colour bar on the left edge.
Title in bold (a link if it has one), then the text, then the `fields`: label
small and muted above, value below; two `short` fields share a row.

Under a thread's parent: up to four 20px faces of who replied, the count in
bold accent, "Last reply …" small and muted (the time today, the date
otherwise). The whole line opens the thread and takes a hairline on hover.

After a message's reactions comes one more pill of the same shape, the
`smile-plus` icon in `text_muted`: it opens the emoji picker for that message.

## Component decisions

- **Modals.** The app's own dialogs — forward, new channel, people pick, remove
  member, session-expired and the screen-share picker — are `egui::Modal`
  (`gui::modal`): the palette scrim behind, an opaque `bg_elevated` sheet, and
  input blocked to the UI underneath. Backdrop/Esc close them; the pickers and
  forms also carry a visible Cancel (the session-expired prompt offers
  Retry/Later instead). A floating `Window` did not dim what was behind it. The
  `mods`-feature dialogs are not converted yet: consent and settings use a plain
  `Window`, and `mod_dialog` is a hand-rolled `Area` with its own scrim.
- **Primary action** is `accent` + `text_on_accent`. `success`/`warning`/`danger`
  are *states*, never a button fill (the exception: `danger_fill` carries white
  text for a destructive action).
- **Count badges** are the neutral `unread_badge_*` pill; only a mention uses
  `danger_fill`. The selected conversation is `bg_active` (the sidebar scopes
  egui's selection colour to it, so text selected inside the sidebar filter
  follows that too); elsewhere the accent tint is the text-selection colour.
- **Sidebar order**: read = `text_secondary`, unread = `text_primary` bold, open
  = `text_primary`.
- **Message grouping**: same author, same *local* day, within 5 minutes share one
  header; a grouped message keeps its time on hover.
- **"New" line**: a 1px `danger` rule with "Nuovi"/"New" at its right end,
  above the first message (not ours) newer than the read marker the
  conversation had when it was opened. It also starts a fresh author group.
- **Back to the latest**: scrolled back, a 40px round `bg_elevated` button with
  a chevron over the list's bottom-right corner; an `accent` pill beside it
  counts what arrived meanwhile. Painted in place, never allocated.
- **Composer**: one bar, `bg_input`, 1px `border_strong`, radius 10. Attach on
  the left; emoji, schedule and send (accent square) inside on the right; the
  field itself is frameless. The thread composer is the same bar.
- **Conversation header**: name in bold, then muted "· N members · topic",
  truncated to one line. Call and Info are 32px frameless Lucide icons;
  "Join" (accent) and "Hang up" (danger) stay words, since they say state.
- **Sidebar service sections** ("Unread", "Frequent") are foldable like the
  folders (arrow, name, count) and hold **copies**: a conversation listed
  there is still in its folder. Folders are always whole; where a chat lives
  never changes. "Frequent" (the 10 conversations you write in most) is in
  folder order. Agents and apps go last, after the folders.
- **Folders**: their conversations are indented 16px under the header, with a
  2px line down the indent in the folder's own colour (an avatar colour picked
  by a hash of the folder id, so it survives a rename). Inside, channels come
  first, then people, then groups, each A to Z. The unnamed list of the rest is
  not indented. Names are cut by measured width to the room left before the
  star, status, huddle and badge.
- **Avatar colours** are part of the palette: a list of any length
  (`Palette::avatars`, up to 24; the dark identity has 12 pastels). A person
  gets one by a hash of their user id; their initials take `ink` or
  `text_on_accent`, whichever reads better on it. A theme brings its own list
  (`ui.theme.avatars`); the light theme's is darker.
- **Author names** take their avatar's colour, so a person has one colour
  everywhere; on a theme whose list does not read on its page the name is
  darkened (or lightened) to 4.5:1. Settings can turn it off.
- **Image loading**: a `bg_elevated` box with the image's own proportions
  (`original_w`/`original_h`) and its name and size inside, so nothing jumps.
- **Icons** are painted PNGs (Lucide, ISC). Emoji are used only where the emoji
  *is* the content (body, status, reaction, picker categories).
- **Snapshots**: the test harness zeroes `animation_time` so a capture is the
  settled frame (a mid-fade window is translucent). Colour emoji are network
  images, so snapshots show the font fallback — a known, accepted limitation.

## Rules (checked)

- Two tests in `src/theme/mod.rs` enforce WCAG 2.1 AA and fail the build on a
  regression: `dark_palette_meets_wcag_aa` checks every role pair (body ≥ 4.5:1
  on the surfaces it is drawn on, UI/link/badge ≥ 3:1), and
  `weak_text_is_readable` checks egui's *derived* `weak_text_color()` (the ~60
  `ui.weak(...)` sites) on base/panel/elevated/input. They have already caught
  muted text, the mention pill, and the derived weak colour.
- No raw colour outside `src/theme/`: `no_raw_colours_outside_the_theme` in
  `gui/mod.rs` fails on egui's named colours and `Color32::from_*` constructors.
  Best-effort, not absolute: it scans only `gui/mod.rs`, and allows
  `Color32::TRANSPARENT` (a placeholder image) and `Color32::PLACEHOLDER`
  (layout); a colour in a new `gui/*.rs`, or via an alias, is out of scope.
  Slack's hex strings go through `theme::parse_hex`.
- Icons are painted or from the font, never emoji-as-icon. Exception, by
  intent: where an emoji **is** the content — a message body, a status, a
  reaction, and the emoji-picker categories — it stays a colour emoji (that is
  the data, not an affordance).
- Motion and focus: see the ui-ux-pro-max priority list (accessibility →
  interaction → layout → type/colour → motion).

## Regenerating the identity tiles

`design-system/slaq/preview/palette_preview.py` emits the HTML style tile (three
candidate identities with measured contrast); render it with
`chromium --headless --screenshot`. Pure stdlib.
