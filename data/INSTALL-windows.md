# slaq for Windows

Community-tested build: the maintainer develops on Linux. Reports of what
works and what doesn't are welcome at https://github.com/DangerBlack/slaq/issues.

## Install

1. Unzip this folder anywhere, for example `%LOCALAPPDATA%\Programs\slaq`.
   Keep the `.dll` files next to `slaq.exe`: it needs them.
2. Double-click `slaq.exe` and use the sign-in button (or run `slaq.exe` from a terminal).

To update, replace the folder with the new release. Your session, settings
and cache live outside it, under your user folder.

## Sign in

`slaq.exe login --browser` opens Chrome, Edge, Brave or Chromium to sign in
to Slack, then stores the session in Windows Credential Manager. Details and
the manual `--xoxc`/`--xoxd` alternative are in the README.

## Uninstall

Delete the folder. To also remove your data, delete `%USERPROFILE%\.config\slaq`,
`%USERPROFILE%\.local\share\slaq` and `%USERPROFILE%\.cache\slaq`, and the
`slaq` entries in Credential Manager.
