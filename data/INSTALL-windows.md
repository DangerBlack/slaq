# slaq for Windows

Experimental build: new, and not yet tried on many machines (the maintainer
develops on Linux). Reports of what works and what doesn't are welcome at
https://github.com/DangerBlack/slaq/issues.

## Install

1. Unzip this folder anywhere, for example `%LOCALAPPDATA%\Programs\slaq`.
   Keep the `.dll` files next to `slaq.exe`: it needs them.
2. Double-click `slaq.exe` (or run it from a terminal). It is not code-signed
   yet, so the first time Windows SmartScreen says "Windows protected your
   PC": choose **More info**, then **Run anyway**.
3. Sign in with the button in the window.

To update, replace the folder with the new release. Your session, settings
and cache live outside it, under your user folder.

## Sign in

The sign-in button (or `slaq.exe login --browser`) opens Chrome, Edge, Brave
or Chromium, one of which must be installed, to sign in to Slack, then stores
the session in Windows Credential Manager. Details and the manual
`--xoxc`/`--xoxd` alternative are in the README.

## Uninstall

Delete the folder. To also remove your data, delete `%USERPROFILE%\.config\slaq`,
`%USERPROFILE%\.local\share\slaq` and `%USERPROFILE%\.cache\slaq`, and the
`slaq` entries in Credential Manager.
