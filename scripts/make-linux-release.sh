#!/bin/sh
# Builds the Linux release artifacts: a tarball with install.sh and an AppImage.
# Outputs out/Tenca-linux-$ARCH.tar.gz and out/Tenca-linux-$ARCH.AppImage.
set -eu
cd "$(dirname "$0")/.."

ARCH="${ARCH:-x86_64}"
case "$ARCH" in
x86_64) ;;
*) echo "unsupported Linux architecture: $ARCH" >&2; exit 1 ;;
esac

VERSION="${VERSION:-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)}"
OUT="${OUT:-out}"
CACHE="${XDG_CACHE_HOME:-$HOME/.cache}/tenca-linux-tools"
UV_VERSION="${UV_VERSION:-0.13.5}"
APPIMAGETOOL="${APPIMAGETOOL:-}"

mkdir -p "$OUT" "$CACHE"

echo "Building tenca $VERSION for Linux $ARCH"
cargo build --release --locked

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT INT TERM

icon_sizes="16 24 32 48 64 128 256 512"

# Release tarball with the binary, installer, and hicolor icons.
name="Tenca-linux-$ARCH"
tarball_dir="$stage/$name"
mkdir -p "$tarball_dir/icons/hicolor"
cp target/release/tenca "$tarball_dir/tenca"
cp scripts/linux/install.sh "$tarball_dir/install.sh"
chmod 755 "$tarball_dir/tenca" "$tarball_dir/install.sh"
for size in $icon_sizes; do
	dir="$tarball_dir/icons/hicolor/${size}x${size}/apps"
	mkdir -p "$dir"
	cp "assets/icons/tenca-$size.png" "$dir/tenca.png"
done
tar -czf "$OUT/$name.tar.gz" -C "$stage" "$name"

# AppDir layout for AppImage.
appdir="$stage/Tenca.AppDir"
mkdir -p "$appdir/usr/bin" "$appdir/usr/share/applications" "$appdir/usr/share/icons/hicolor"
cp target/release/tenca "$appdir/tenca"
cp packaging/linux/tenca.desktop "$appdir/tenca.desktop"
cp packaging/linux/tenca.desktop "$appdir/usr/share/applications/tenca.desktop"
cp assets/icons/tenca-512.png "$appdir/tenca.png"
cp assets/icons/tenca-512.png "$appdir/.DirIcon"
for size in $icon_sizes; do
	dir="$appdir/usr/share/icons/hicolor/${size}x${size}/apps"
	mkdir -p "$dir"
	cp "assets/icons/tenca-$size.png" "$dir/tenca.png"
done

# Bundle uv so the local engine can set up Python 3.11 without host uv.
uv_dir="$CACHE/uv-$UV_VERSION-$ARCH"
if [ ! -x "$uv_dir/uv" ]; then
	rm -rf "$uv_dir"
	mkdir -p "$uv_dir"
	uv_url="https://github.com/astral-sh/uv/releases/download/$UV_VERSION/uv-$ARCH-unknown-linux-gnu.tar.gz"
	curl -fsSL "$uv_url" | tar -xz -C "$uv_dir" --strip-components=1
fi
cp "$uv_dir/uv" "$appdir/usr/bin/uv"
chmod 755 "$appdir/usr/bin/uv"

cat >"$appdir/AppRun" <<'APPRUN'
#!/bin/sh
HERE="$(CDPATH= cd -- "$(dirname -- "$0")" && pwd)"
export PATH="$HERE/usr/bin:$PATH"
exec "$HERE/tenca" "$@"
APPRUN
chmod 755 "$appdir/AppRun"

if [ -z "$APPIMAGETOOL" ]; then
	tool="$CACHE/appimagetool-$ARCH.AppImage"
	if [ ! -x "$tool" ]; then
		tmp_tool="$tool.download.$$"
		curl -fsSL \
			"https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-$ARCH.AppImage" \
			-o "$tmp_tool"
		chmod 755 "$tmp_tool"
		mv -f "$tmp_tool" "$tool"
	fi
	APPIMAGETOOL="$tool"
fi

appimage="$OUT/Tenca-linux-$ARCH.AppImage"
rm -f "$appimage"
APPIMAGE_EXTRACT_AND_RUN=1 ARCH="$ARCH" "$APPIMAGETOOL" --no-appstream "$appdir" "$appimage"

echo "Built $OUT/$name.tar.gz"
echo "Built $appimage"
