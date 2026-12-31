#!/usr/bin/env bash
# Build and package the Windows release of slaq. Runs in MSYS2's UCRT64 shell
# (see docs/windows.md), on the release workflow's Windows runner or by hand.
#
#   scripts/release-build-windows.sh [OUT_DIR]      (default: dist/)
#
# Produces, in OUT_DIR:
#   slaq-X.Y.Z-windows-x86_64.zip         {slaq.exe (stripped), the UCRT64
#                                          runtime DLLs it links, INSTALL.md,
#                                          README.md, LICENSE}
#   slaq-X.Y.Z-windows-x86_64.zip.sha256
#
# Rules it enforces, like the Linux recipe:
#   - mods are always in (`--features mods`);
#   - every non-Windows DLL the binary needs ships in the zip;
#   - the binary reports the version in Cargo.toml.
set -euo pipefail

cd "$(dirname "$0")/.."
out="${1:-dist}"

version=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
[ -n "$version" ] || { echo "release-build-windows: no version in Cargo.toml" >&2; exit 1; }
name="slaq-${version}-windows-x86_64"

# See docs/windows.md for why each of these is needed.
export CMAKE_GENERATOR=Ninja
export CMAKE_POLICY_VERSION_MINIMUM=3.5
LIBCLANG_PATH=$(cygpath -m /ucrt64/bin)
export LIBCLANG_PATH
export LIBOPUS_STATIC=1

cargo build --release --locked --features mods

stage="$out/$name"
rm -rf "$stage" "$out/$name.zip" "$out/$name.zip.sha256"
mkdir -p "$stage"
cp target/release/slaq.exe "$stage/"
strip "$stage/slaq.exe"

# The UCRT64 runtime DLLs (libstdc++, libgcc, winpthread, ...): everything
# ldd resolves under the MSYS2 prefix. System DLLs stay out.
ldd "$stage/slaq.exe" | awk '$3 ~ /\/ucrt64\// {print $3}' | sort -u | while read -r dll; do
    cp "$dll" "$stage/"
done
missing=$(ldd "$stage/slaq.exe" | grep -i "not found" || true)
[ -z "$missing" ] || { echo "release-build-windows: unresolved DLLs: $missing" >&2; exit 1; }

cp README.md LICENSE "$stage/"
cp data/INSTALL-windows.md "$stage/INSTALL.md"

# Checked with the UCRT64 bin off PATH, the way a user's Explorer runs it.
clean_path="$(cygpath -u "$SYSTEMROOT")/System32:$(cygpath -u "$SYSTEMROOT")"
reported=$(PATH="$clean_path" "$stage/slaq.exe" --version | tr -d '\r')
[ "$reported" = "slaq $version" ] || { echo "release-build-windows: binary says '$reported', expected 'slaq $version'" >&2; exit 1; }
PATH="$clean_path" "$stage/slaq.exe" mods --help >/dev/null || { echo "release-build-windows: built without mods" >&2; exit 1; }

(cd "$out" && zip -qr "$name.zip" "$name" && sha256sum "$name.zip" > "$name.zip.sha256")
cat "$out/$name.zip.sha256"
ls "$stage"
