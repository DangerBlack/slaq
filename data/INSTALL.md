# Installing slaq

You downloaded the Linux release. Three steps.

## 1. System libraries

Debian, Ubuntu, Linux Mint:

```sh
sudo apt install -y libxcb1 libgl1 libegl1 libgbm1 libssl3t64 libasound2t64
```

On older releases the last two are `libssl3` and `libasound2`. Fedora and
Arch: see https://github.com/DangerBlack/slaq/blob/main/docs/install.md

The login opens Slack in a Chrome or Chromium browser, so one must be
installed (`sudo apt install -y chromium` or Google Chrome).

## 2. Install

From this folder:

```sh
./install.sh
```

It copies, for your user only (no sudo):

| File | To |
|---|---|
| `slaq` | `~/.local/bin/slaq` |
| `slaq.desktop` | `~/.local/share/applications/slaq.desktop` (the menu entry, pointing at the two files above by full path) |
| `slaq.svg` | `~/.local/share/icons/hicolor/scalable/apps/slaq.svg` (the icon) |

Run it again from a newer release to update. `./install.sh --uninstall`
removes the three files.

## 3. Log in and start

```sh
slaq login
```

Sign in to your workspace in the browser window that opens; slaq keeps the
session in the system keyring. Then start **slaq** from the applications menu,
or `slaq gui` from a terminal.

If `slaq` is "command not found", `~/.local/bin` is not on your `PATH` yet:
log out and back in, or run `~/.local/bin/slaq login`. The menu entry works
either way.

If the menu entry does not show up at once, reload the desktop: on Cinnamon
(Linux Mint) press Alt+F2, type `r` and Enter; elsewhere log out and back in.

## Mods

The release page also has the Light theme, `light-theme-<version>.zip`.
Install it with its download URL (or the downloaded file):

```sh
slaq mods install <url-or-file.zip> --grant
```

More: https://slaq.512b.it and the full README in this folder.
