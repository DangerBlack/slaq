# Building and running slaq on Windows

slaq builds and runs on Windows 10/11 (x86_64). There is no MSVC build: it
uses the GNU toolchain and MSYS2's UCRT64 environment for the native
dependencies (Opus, libvpx, OpenH264, rav1d). These notes cover a from-source
build; prebuilt Windows binaries are not published yet.

## 1. Toolchain

- **Rust**, the GNU host:
  ```
  rustup toolchain install stable-x86_64-pc-windows-gnu
  rustup default stable-x86_64-pc-windows-gnu
  rustup component add llvm-tools        # provides llvm-nm, needed by libvpx
  ```
- **MSYS2** (https://www.msys2.org/). Everything below runs in its **UCRT64**
  shell, and the build must run there too (not the plain MSYS shell, and not
  Git Bash — a different runtime). Install the native dependencies:
  ```
  pacman -S --needed \
    mingw-w64-ucrt-x86_64-gcc \
    mingw-w64-ucrt-x86_64-clang \
    mingw-w64-ucrt-x86_64-cmake \
    mingw-w64-ucrt-x86_64-ninja \
    mingw-w64-ucrt-x86_64-nasm \
    make diffutils
  ```
  `nasm` and `make`/`diffutils` are for libvpx and OpenH264; `clang` provides
  the `libclang.dll` that libvpx's bindings need.

## 2. Build

Run `cargo` inside the UCRT64 shell with these environment variables set:

| Variable | Value | Why |
|----------|-------|-----|
| `CMAKE_GENERATOR` | `Ninja` | cmake finds no default generator for the GNU toolchain |
| `CMAKE_POLICY_VERSION_MINIMUM` | `3.5` | the Opus sources bundled by `audiopus_sys` predate CMake 4 |
| `LIBCLANG_PATH` | `C:/msys64/ucrt64/bin` | bindgen (libvpx) does not search the MSYS2 prefix |

```bash
export CMAKE_GENERATOR=Ninja
export CMAKE_POLICY_VERSION_MINIMUM=3.5
export LIBCLANG_PATH="C:/msys64/ucrt64/bin"   # adjust to your MSYS2 path
export PATH="$HOME/.cargo/bin:$PATH"

cargo build --release                 # GUI + TUI + VP8 screen-share
cargo build --release --no-default-features   # TUI only, no graphics stack
```

The first build compiles libvpx and OpenH264 from source and takes a while.

### Known build note

OpenH264's assembler objects are built without CodeView debug info on the dev
profile: NASM 3.02 can segfault writing `-g` debug info for several of its
`.asm` files, which leaves empty objects and undefined references at link time.
This is handled in `Cargo.toml` (`[profile.dev.package.openh264-sys2] debug =
false`) and costs nothing in release builds.

## 3. Run

The binary links against `libstdc++-6.dll` and `libgcc_s_seh-1.dll` from
UCRT64, which are not on the default Windows `PATH`. Either run from the UCRT64
shell, or prepend the UCRT64 `bin` to `PATH`:

```
set "PATH=C:\msys64\ucrt64\bin;%PATH%"
```

slaq also locates its config, cache and logs through `HOME`. The UCRT64 shell
sets it; `cmd`/Explorer do not, so set it when launching from there:

```
set "HOME=%USERPROFILE%"
```

Then `slaq.exe gui`, `slaq.exe --help`, etc.

## 4. Login

`slaq login --browser` drives an installed Chromium-family browser (Chrome,
Chromium, Brave or Edge) over the DevTools protocol to complete the Slack
sign-in, then stores the session in Windows Credential Manager. It finds the
browser in its standard install location (none of them are on `PATH`);
`SLAQ_BROWSER` overrides the choice.

The login browser runs with Device Bound Session Credentials disabled
(`--disable-features=DeviceBoundSessions`). Chrome/Edge otherwise bind the
Slack session to a per-device key, after which the stored cookie is rejected
from any other client with `dbsc_cookie_invalid`; disabled, the sign-in mints
an ordinary session that works from slaq's own HTTP client. The trade-off is
that the session is a bearer credential, not device-bound.

Run it from a shell where `HOME` and the UCRT64 `PATH` are set (see above).
Manual `slaq login --xoxc … --xoxd …` also works on every platform.

### Embedded webview login (optional)

Built with `--features webview-login`, `slaq login --webview` signs in through
an in-app window using the system webview (`wry`: WebView2 on Windows,
WebKitGTK on Linux) instead of an external browser. The GUI's sign-in button
uses it when the feature is built, launching `slaq login --webview` as a
separate process — a second webview event loop inside the GUI's own process
terminates it, so it cannot be embedded in the running GUI.

It disables DBSC the same way, presents a desktop-Chrome user agent (WebView2's
default makes Google serve a locked-down 2FA page), and after sign-in follows
Slack's redirect to the web client in the same window rather than letting it
hand off to the desktop app. `SLAQ_WEBVIEW_DEBUG=1` opens devtools and logs the
frame tree for troubleshooting.

macOS is not covered yet: its webview event loop must run on the main thread,
which this off-main-thread setup does not provide.
