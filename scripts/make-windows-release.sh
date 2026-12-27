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

powershell.exe -NoProfile -ExecutionPolicy Bypass -File scripts/make-windows-installer.ps1 -Version "$VERSION"

if command -v zip >/dev/null 2>&1; then
    (cd dist/windows && zip -qr ../../out/Tenca-windows-x86_64.zip Tenca)
else
    powershell -NoProfile -Command \
        "Compress-Archive -Force -Path 'dist/windows/Tenca' -DestinationPath 'out/Tenca-windows-x86_64.zip'"
fi

echo "wrote out/Tenca-windows-x86_64.zip and out/Tenca-windows-x86_64-setup.exe"
