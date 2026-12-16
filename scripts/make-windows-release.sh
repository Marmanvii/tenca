#!/usr/bin/env bash
# Packages Tenca for Windows x86_64 into out/Tenca-windows-x86_64.zip
set -euo pipefail
cd "$(dirname "$0")/.."

VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)
echo "Building tenca $VERSION for Windows x86_64"

# Static CRT so the executable runs without the Visual C++ redistributable.
export RUSTFLAGS="${RUSTFLAGS:-} -C target-feature=+crt-static"

cargo build --release --locked

rm -rf out dist/windows
mkdir -p out dist/windows/Tenca
cp target/release/tenca.exe dist/windows/Tenca/tenca.exe

# Bundle uv so the local engine can set up Python 3.11 without host uv.
UV_VERSION="${UV_VERSION:-0.13.5}"
CACHE="${XDG_CACHE_HOME:-$HOME/.cache}/tenca"
uv_dir="$CACHE/uv-$UV_VERSION-windows-x86_64"
if [ ! -f "$uv_dir/uv.exe" ]; then
    rm -rf "$uv_dir"
    mkdir -p "$uv_dir"
    curl -fsSL "https://github.com/astral-sh/uv/releases/download/$UV_VERSION/uv-x86_64-pc-windows-msvc.zip" -o "$uv_dir/uv.zip"
    if command -v unzip >/dev/null 2>&1; then
        unzip -oq "$uv_dir/uv.zip" -d "$uv_dir"
    else
        # PowerShell needs native Windows paths, not the bash /c/... form.
        powershell -NoProfile -Command \
            "Expand-Archive -Force -Path '$(cygpath -w "$uv_dir/uv.zip")' -DestinationPath '$(cygpath -w "$uv_dir")'"
    fi
    rm -f "$uv_dir/uv.zip"
fi
cp "$uv_dir/uv.exe" dist/windows/Tenca/uv.exe

powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/make-windows-installer.ps1 -Version "$VERSION"

if command -v zip >/dev/null 2>&1; then
    (cd dist/windows && zip -qr ../../out/Tenca-windows-x86_64.zip Tenca)
else
    powershell -NoProfile -Command \
        "Compress-Archive -Force -Path 'dist/windows/Tenca' -DestinationPath 'out/Tenca-windows-x86_64.zip'"
fi

echo "wrote out/Tenca-windows-x86_64.zip and out/Tenca-windows-x86_64-setup.exe"
