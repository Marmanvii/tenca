#!/bin/sh
# Install Tenca from the latest (or a given) GitHub release.
#
#   curl -fsSL https://raw.githubusercontent.com/Marmanvii/tenca/main/install.sh | sh
#   ./install.sh --version v0.1.0 --launch
#
# macOS installs Tenca.app into /Applications. Linux installs the release
# tarball under ~/.local (or --dest/--system). Downloads go through curl, so
# nothing carries a quarantine flag and Gatekeeper does not block the first
# launch.
set -eu

REPO="Marmanvii/tenca"
VERSION=""
LAUNCH=0
DEST=""
SYSTEM=0

die() {
	printf 'install: %s\n' "$*" >&2
	exit 1
}

usage() {
	cat <<'USAGE'
Install Tenca from a GitHub release.

  --version vX.Y.Z   release to install (default: latest)
  --launch           start the app once installed
  --dest DIR         macOS: app directory (default /Applications)
                     Linux: install prefix (default ~/.local)
  --system           Linux only: install under /usr/local (run as root)
  -h, --help         this text

Environment: DEST_DIR works like --dest.
USAGE
}

while [ $# -gt 0 ]; do
	case "$1" in
	--version)
		[ $# -ge 2 ] || die "--version needs an argument"
		VERSION="$2"
		shift 2
		;;
	--version=*)
		VERSION="${1#--version=}"
		shift
		;;
	--launch)
		LAUNCH=1
		shift
		;;
	--dest)
		[ $# -ge 2 ] || die "--dest needs an argument"
		DEST="$2"
		shift 2
		;;
	--dest=*)
		DEST="${1#--dest=}"
		shift
		;;
	--system)
		SYSTEM=1
		shift
		;;
	-h | --help)
		usage
		exit 0
		;;
	*) die "unknown argument: $1 (try --help)" ;;
	esac
done

[ -n "$DEST" ] || DEST="${DEST_DIR:-}"

command -v curl >/dev/null 2>&1 || die "curl is required"
command -v shasum >/dev/null 2>&1 || command -v sha256sum >/dev/null 2>&1 ||
	die "shasum or sha256sum is required"

OS="$(uname -s)"
case "$OS" in
Darwin)
	[ "$SYSTEM" -eq 0 ] || die "--system is only supported on Linux"
	[ "$(uname -m)" = "arm64" ] || die "the macOS build is arm64 only; $(uname -m) is not supported"
	;;
Linux)
	[ "$SYSTEM" -eq 0 ] || DEST="${DEST:-/usr/local}"
	;;
*) die "unsupported operating system: $OS" ;;
esac

if [ -z "$VERSION" ]; then
	VERSION="$(curl -fsSL "https://api.github.com/repos/$REPO/releases/latest" |
		sed -n 's/.*"tag_name" *: *"\([^"]*\)".*/\1/p' | head -n 1)"
	[ -n "$VERSION" ] || die "could not determine the latest release of $REPO"
fi

case "$VERSION" in
v*) ;;
*) VERSION="v$VERSION" ;;
esac

tmp="$(mktemp -d "${TMPDIR:-/tmp}/tenca-install.XXXXXX")"
trap 'rm -rf "$tmp"' EXIT INT TERM

base_url="${TENCA_RELEASE_BASE_URL:-https://github.com/$REPO/releases/download/$VERSION}"

fetch() {
	curl -fsSL -o "$tmp/$1" "$base_url/$1" ||
		die "no $1 in release $VERSION"
}

verify() {
	expected="$(sed -n "s/^\([0-9a-f]\{64\}\)  $1\$/\1/p" "$tmp/sha256sums.txt")"
	[ -n "$expected" ] || die "sha256sums.txt has no entry for $1"
	if command -v shasum >/dev/null 2>&1; then
		actual="$(shasum -a 256 "$tmp/$1" | cut -d' ' -f1)"
	else
		actual="$(sha256sum "$tmp/$1" | cut -d' ' -f1)"
	fi
	[ "$actual" = "$expected" ] || die "checksum mismatch for $1"
}

case "$OS" in
Darwin)
	[ -n "$DEST" ] || DEST="/Applications"
	asset="Tenca-macos-arm64.zip"
	echo "Downloading $asset ($VERSION)"
	fetch sha256sums.txt
	fetch "$asset"
	verify "$asset"

	if pgrep -f "$DEST/Tenca.app/Contents/MacOS" >/dev/null 2>&1; then
		echo "Quitting the copy running from $DEST"
		pkill -f "$DEST/Tenca.app/Contents/MacOS" || true
		sleep 1
	fi

	mkdir -p "$DEST" || die "cannot create $DEST"
	rm -rf "$DEST/Tenca.app"
	ditto -x -k "$tmp/$asset" "$DEST" || die "could not unpack the bundle"
	xattr -dr com.apple.quarantine "$DEST/Tenca.app" 2>/dev/null || true

	codesign --verify "$DEST/Tenca.app" 2>/dev/null ||
		die "the installed bundle fails its signature check"

	echo "Installed $VERSION to $DEST/Tenca.app"
	if [ "$LAUNCH" -eq 1 ]; then
		open "$DEST/Tenca.app"
	fi
	;;
Linux)
	asset="Tenca-linux-x86_64.tar.gz"
	echo "Downloading $asset ($VERSION)"
	fetch sha256sums.txt
	fetch "$asset"
	verify "$asset"

	mkdir -p "$tmp/unpack"
	tar -xzf "$tmp/$asset" -C "$tmp/unpack" ||
		die "could not unpack $asset"
	dir="$tmp/unpack/Tenca-linux-x86_64"
	[ -x "$dir/install.sh" ] || die "missing install.sh in $asset"

	if [ -n "$DEST" ]; then
		if [ "$LAUNCH" -eq 1 ]; then
			"$dir/install.sh" --prefix "$DEST" --launch
		else
			"$dir/install.sh" --prefix "$DEST"
		fi
	else
		if [ "$LAUNCH" -eq 1 ]; then
			"$dir/install.sh" --launch
		else
			"$dir/install.sh"
		fi
	fi
	;;
esac
