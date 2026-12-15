#!/bin/sh
# Installs Tenca from an unpacked release tarball.
set -eu

MODE=user
PREFIX=""
LAUNCH=0

die() {
	printf 'install: %s\n' "$*" >&2
	exit 1
}

usage() {
	cat <<'USAGE'
Install Tenca from this unpacked release.

  --user           install under ~/.local (default)
  --system         install under /usr/local (run as root)
  --prefix DIR     install binary to DIR/bin and data to DIR/share
  --launch         start Tenca once installed
  -h, --help       this text
USAGE
}

while [ $# -gt 0 ]; do
	case "$1" in
	--user)
		MODE=user
		PREFIX=""
		shift
		;;
	--system)
		MODE=system
		PREFIX="/usr/local"
		shift
		;;
	--prefix)
		[ $# -ge 2 ] || die "--prefix needs an argument"
		MODE=prefix
		PREFIX="$2"
		shift 2
		;;
	--prefix=*)
		MODE=prefix
		PREFIX="${1#--prefix=}"
		shift
		;;
	--launch)
		LAUNCH=1
		shift
		;;
	-h | --help)
		usage
		exit 0
		;;
	*) die "unknown argument: $1 (try --help)" ;;
	esac
done

here="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
[ -x "$here/tenca" ] || die "tenca binary not found next to this script"

if [ "$MODE" = "user" ]; then
	bindir="$HOME/.local/bin"
	case "${XDG_DATA_HOME:-}" in
	"") datadir="$HOME/.local/share" ;;
	*) datadir="$XDG_DATA_HOME" ;;
	esac
else
	[ -n "$PREFIX" ] || PREFIX="/usr/local"
	mkdir -p "$PREFIX" || die "cannot create install prefix $PREFIX"
	PREFIX="$(CDPATH= cd -- "$PREFIX" && pwd)"
	bindir="$PREFIX/bin"
	datadir="$PREFIX/share"
fi

mkdir -p "$bindir" "$datadir/applications" "$datadir/icons/hicolor" ||
	die "cannot create install directories under $bindir"

# Stage and rename so replacing a running binary does not fail with ETXTBSY.
staged="$bindir/.tenca-install.$$"
trap 'rm -f "$staged"' EXIT INT TERM
cp "$here/tenca" "$staged" || die "could not copy tenca"
chmod 755 "$staged"
mv -f "$staged" "$bindir/tenca"

icon_abs=""
for size in 16 24 32 48 64 128 256 512; do
	src="$here/icons/hicolor/${size}x${size}/apps/tenca.png"
	[ -f "$src" ] || continue
	dest="$datadir/icons/hicolor/${size}x${size}/apps/tenca.png"
	mkdir -p "$(dirname "$dest")"
	cp "$src" "$dest"
	chmod 644 "$dest"
	if [ "$size" = "512" ]; then
		icon_abs="$dest"
	fi
done
[ -n "$icon_abs" ] || die "missing icons in the release archive"

desktop="$datadir/applications/tenca.desktop"
escaped_exec="$(printf '%s' "$bindir/tenca" |
	sed -e 's/\\/\\\\/g' -e 's/"/\\"/g' -e 's/`/\\`/g' -e 's/\$/\\$/g' -e 's/%/%%/g')"
tmp_desktop="$desktop.tmp.$$"
cat >"$tmp_desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Version=1.0
Name=Tenca
GenericName=Meeting Transcription
Comment=Local-first meeting transcription
Exec="$escaped_exec"
Icon=$icon_abs
Terminal=false
Categories=AudioVideo;Audio;
Keywords=transcription;meeting;speech;audio;
StartupNotify=true
StartupWMClass=tenca
DESKTOP
chmod 644 "$tmp_desktop"
mv -f "$tmp_desktop" "$desktop"

command -v update-desktop-database >/dev/null 2>&1 &&
	update-desktop-database "$datadir/applications" >/dev/null 2>&1 || true
if [ -f "$datadir/icons/hicolor/index.theme" ] &&
	command -v gtk-update-icon-cache >/dev/null 2>&1; then
	gtk-update-icon-cache -f -t "$datadir/icons/hicolor" >/dev/null 2>&1 || true
fi
if command -v kbuildsycoca6 >/dev/null 2>&1; then
	kbuildsycoca6 --noincremental >/dev/null 2>&1 || true
fi

echo "Installed Tenca to $bindir/tenca"
echo "Menu entry: $desktop"
if ! command -v parec >/dev/null 2>&1; then
	printf '%s\n' "Note: parec was not found; install PipeWire or PulseAudio tools for system audio capture." >&2
fi
if ! command -v uv >/dev/null 2>&1 && ! command -v python3 >/dev/null 2>&1; then
	printf '%s\n' "Note: install uv or python3 so the local STT engine can set up its virtualenv." >&2
fi
if [ "$LAUNCH" -eq 1 ]; then
	(nohup "$bindir/tenca" >/dev/null 2>&1 </dev/null &)
fi
