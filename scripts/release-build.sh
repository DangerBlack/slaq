#!/usr/bin/env bash
# Build and package a release of slaq: the one recipe, used both by
# .github/workflows/release.yml and by hand when GitHub is slow.
#
#   scripts/release-build.sh [OUT_DIR]      (default: dist/)
#
# Produces, in OUT_DIR:
#   slaq-X.Y.Z-linux-x86_64.zip         {slaq (stripped), install.sh, INSTALL.md,
#                                        README.md, LICENSE, slaq.desktop, slaq.svg}
#   slaq-X.Y.Z-linux-x86_64.zip.sha256
#   slaq-X.Y.Z-linux-x86_64/            the same files, unzipped (for butler)
#   light-theme-M.N.P.zip (+ .sha256)   the light theme mod, installable with
#                                       `slaq mods install <url> --grant`;
#                                       M.N.P is the mod's own version
#   light-theme/                        the same, unzipped (for butler)
#
# Rules it enforces, so a release can't quietly differ from the last one:
#   - mods are always in (`--features mods`);
#   - opus is linked statically: the binary must not need libopus.so;
#   - the binary reports the version in Cargo.toml.
set -euo pipefail

cd "$(dirname "$0")/.."
out="${1:-dist}"

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
[ -n "$version" ] || { echo "release-build: no version in Cargo.toml" >&2; exit 1; }
name="slaq-${version}-linux-x86_64"

# Opus must end up inside the binary. With libopus-dev installed (the CI
# runners need it: CMake 4 refuses the vendored libopus) audiopus_sys asks
# pkg-config, and pkg-config never links a library from a system directory
# statically, even when asked to. So skip pkg-config and hand audiopus_sys a
# directory holding only libopus.a. Without libopus.a (this machine) it builds
# the vendored copy, static as before.
export LIBOPUS_STATIC=1
opus_a=$(ls /usr/lib/x86_64-linux-gnu/libopus.a /usr/lib/libopus.a 2>/dev/null | head -1 || true)
if [ -n "$opus_a" ]; then
    opus_dir="$PWD/target/opus-static"
    mkdir -p "$opus_dir/lib"
    cp "$opus_a" "$opus_dir/lib/"
    export LIBOPUS_NO_PKG=1 LIBOPUS_LIB_DIR="$opus_dir"
fi
cargo build --release --locked --features mods

stage="$out/$name"
rm -rf "$stage" "$out/$name.zip" "$out/$name.zip.sha256"
mkdir -p "$stage"
cp target/release/slaq "$stage/"
strip "$stage/slaq"
cp README.md LICENSE data/INSTALL.md data/slaq.desktop data/slaq.svg "$stage/"
install -m755 data/install.sh "$stage/install.sh"

reported=$("$stage/slaq" --version)
[ "$reported" = "slaq $version" ] || { echo "release-build: binary says '$reported', expected 'slaq $version'" >&2; exit 1; }
"$stage/slaq" mods --help >/dev/null || { echo "release-build: built without mods" >&2; exit 1; }
if ldd "$stage/slaq" | grep -q libopus; then
    echo "release-build: opus is linked dynamically" >&2
    exit 1
fi

glibc=$(objdump -T "$stage/slaq" | grep -o 'GLIBC_[0-9.]*' | sort -Vu | tail -1)
echo "release-build: $name needs ${glibc:-unknown glibc}"

(cd "$out" && zip -qr "$name.zip" "$name" && sha256sum "$name.zip" > "$name.zip.sha256")
cat "$out/$name.zip.sha256"

# The light theme: manifest.json and mod.wasm at the root of the zip, the
# layout `slaq mods install` takes. Checked by installing it with the binary
# just built, into a throwaway mods dir and config.
theme_src=docs/mods/examples/light-theme
theme_ver=$(sed -n 's/^ *"version": *"\(.*\)".*/\1/p' "$theme_src/manifest.json" | head -1)
[ -n "$theme_ver" ] || { echo "release-build: no version in the light theme manifest" >&2; exit 1; }
theme="light-theme-$theme_ver"
rm -rf "$out/light-theme" "$out/$theme.zip" "$out/$theme.zip.sha256"
mkdir -p "$out/light-theme"
cp "$theme_src/manifest.json" "$theme_src/mod.wasm" "$out/light-theme/"
zip -qjX "$out/$theme.zip" "$out/light-theme/manifest.json" "$out/light-theme/mod.wasm"
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
SLAQ_MODS_DIR="$scratch/mods" XDG_CONFIG_HOME="$scratch/config" XDG_DATA_HOME="$scratch/data" \
    "$stage/slaq" mods install "$out/$theme.zip" >/dev/null \
    || { echo "release-build: $theme.zip does not install" >&2; exit 1; }
[ -f "$scratch/mods/light-theme/manifest.json" ] || ls "$scratch/mods"/*/manifest.json >/dev/null \
    || { echo "release-build: $theme.zip installed nothing" >&2; exit 1; }
(cd "$out" && sha256sum "$theme.zip" > "$theme.zip.sha256")
cat "$out/$theme.zip.sha256"
