#!/bin/sh
# Creates the local "Tenca Dev" identity used by make-app.sh. Run once.
# A self-signed certificate has no standing with Gatekeeper, but macOS keys
# permissions to the certificate, so rebuilds keep their grants.
set -e

WORK=$(mktemp -d)
trap 'rm -rf "$WORK"' EXIT
cd "$WORK"

openssl req -x509 -newkey rsa:2048 -sha256 -days 3650 -nodes \
    -keyout key.pem -out cert.pem \
    -subj "/CN=Tenca Dev/O=Tenca" \
    -addext "keyUsage=critical,digitalSignature" \
    -addext "extendedKeyUsage=codeSigning"

# -legacy keeps the PKCS12 readable by the macOS importer.
openssl pkcs12 -export -legacy -inkey key.pem -in cert.pem \
    -out identity.p12 -passout pass:tenca -name "Tenca Dev"

security import identity.p12 \
    -k "$HOME/Library/Keychains/login.keychain-db" \
    -P tenca -T /usr/bin/codesign -A

# Trust it for code signing, otherwise macOS shows permission toggles and ignores them.
security add-trusted-cert -r trustRoot -k "$HOME/Library/Keychains/login.keychain-db" cert.pem

echo "imported and trusted Tenca Dev in the login keychain"
