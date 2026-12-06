#!/usr/bin/env bash
# Build and package a release of slaq: the one recipe, used both by
# .github/workflows/release.yml and by hand when GitHub is slow.
#
#   scripts/release-build.sh [OUT_DIR]      (default: dist/)
#
# Produces, in OUT_DIR:
#   slaq-X.Y.Z-linux-x86_64.zip         {slaq (stripped), README.md, LICENSE}
#   slaq-X.Y.Z-linux-x86_64.zip.sha256
#   slaq-X.Y.Z-linux-x86_64/            the same files, unzipped (for butler)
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

# With libopus-dev installed (the CI runners need it: CMake 4 refuses the
# vendored libopus) audiopus_sys would link libopus.so dynamically; this makes
# it take libopus.a instead. Without libopus-dev it builds the vendored copy,
# static as before.
export LIBOPUS_STATIC=1
cargo build --release --locked --features mods

stage="$out/$name"
rm -rf "$stage" "$out/$name.zip" "$out/$name.zip.sha256"
mkdir -p "$stage"
cp target/release/slaq "$stage/"
strip "$stage/slaq"
cp README.md LICENSE "$stage/"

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
