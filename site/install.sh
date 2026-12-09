#!/bin/sh
# slaq one-line installer:
#
#   curl -fsSL https://slaq.512b.it/install.sh | sh
#
# Downloads the latest release (or SLAQ_VERSION=X.Y.Z) of slaq from GitHub,
# checks it against the release's SHA-256, unzips it in a temporary folder and
# runs the install.sh it carries: the program in ~/.local/bin, a menu entry and
# an icon. No sudo. Run it again to update.
#
# The checksum catches a broken download; it comes from the same place as the
# zip. If the GitHub CLI (gh) is installed and logged in, the build provenance
# attestation is checked too, which ties the zip to the public release workflow.
#
# Everything runs from main(), called on the last line: a download cut short
# runs nothing.

set -eu

REPO="DangerBlack/slaq"

say() { printf '%s\n' "$*"; }
die() { printf 'slaq installer: %s\n' "$*" >&2; exit 1; }

need() {
    command -v "$1" >/dev/null 2>&1 || die "$1 is needed ($2)"
}

sha256_of() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | cut -d' ' -f1
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | cut -d' ' -f1
    else
        die "sha256sum is needed to check the download (package coreutils)"
    fi
}

latest_version() {
    curl -fsSL "https://api.github.com/repos/$REPO/releases/latest" \
        | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"v\{0,1\}\([^"]*\)".*/\1/p' \
        | head -n 1
}

main() {
    [ "$(uname -s)" = "Linux" ] || die "slaq releases are built for Linux only"
    case "$(uname -m)" in
        x86_64 | amd64) ;;
        *) die "slaq releases are built for x86_64 only; see docs/install.md to build from source" ;;
    esac
    need curl "package curl"
    need unzip "package unzip"

    version="${SLAQ_VERSION:-}"
    if [ -z "$version" ]; then
        version=$(latest_version) || true
        [ -n "$version" ] || die "could not read the latest release from GitHub"
    fi
    version="${version#v}"

    name="slaq-$version-linux-x86_64"
    url="https://github.com/$REPO/releases/download/v$version/$name.zip"

    tmp=$(mktemp -d)
    trap 'rm -rf "$tmp"' EXIT INT TERM

    say "Downloading slaq $version..."
    curl -fsSL -o "$tmp/$name.zip" "$url" || die "download failed: $url"
    curl -fsSL -o "$tmp/$name.zip.sha256" "$url.sha256" || die "download failed: $url.sha256"

    want=$(cut -d' ' -f1 < "$tmp/$name.zip.sha256")
    got=$(sha256_of "$tmp/$name.zip")
    [ -n "$want" ] && [ "$want" = "$got" ] || die "checksum mismatch for $name.zip: nothing was installed"
    say "Checksum OK."

    if command -v gh >/dev/null 2>&1 && gh auth status >/dev/null 2>&1; then
        gh attestation verify "$tmp/$name.zip" --repo "$REPO" >/dev/null 2>&1 \
            || die "the build attestation does not match: nothing was installed"
        say "Build attestation OK."
    fi

    unzip -q "$tmp/$name.zip" -d "$tmp"
    [ -f "$tmp/$name/install.sh" ] \
        || die "slaq $version has no install.sh (0.11.17 and later do); install it from the zip by hand"
    sh "$tmp/$name/install.sh"
}

main "$@"
