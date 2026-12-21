#!/usr/bin/env bash
# Create a long-lived self-signed code signing identity for GpuiSVN builds.
#
# The identity exists so that consecutive builds share one stable code identity:
# an ad-hoc signature pins the designated requirement to the cdhash, so every
# rebuild looks like a different app to Gatekeeper and to saved permissions.
#
# Private key material stays OUTSIDE the repository. Never commit $STATE_DIR.
#
# Usage: scripts/macos/create-signing-identity.sh [state-dir]
set -euo pipefail

CN="${GPCODESIGN_CN:-GpuiSVN Code Signing}"
ORG="${GPCODESIGN_ORG:-GpuiSVN}"
BUNDLE_ID="${GPCODESIGN_BUNDLE_ID:-com.gpuisvn.desktop}"
DAYS="${GPCODESIGN_DAYS:-3650}"
STATE_DIR="${1:-$HOME/Library/Application Support/gpuisvn-signing}"

KEY="$STATE_DIR/signing-key.pem"
CERT="$STATE_DIR/signing-cert.pem"
P12="$STATE_DIR/$CN.p12"
PASSFILE="$STATE_DIR/.p12-password"

mkdir -p "$STATE_DIR"
chmod 700 "$STATE_DIR"

if [ -f "$CERT" ]; then
  echo "[identity] $CERT already exists, refusing to overwrite" >&2
  echo "[identity] delete $STATE_DIR by hand to start a new identity" >&2
  exit 1
fi

openssl genrsa -out "$KEY" 2048
chmod 600 "$KEY"

if [ -t 0 ]; then
  read -r -s -p "[identity] p12 password (empty = generate one): " P12_PASS
  printf '\n'
else
  P12_PASS=""
fi
if [ -z "$P12_PASS" ]; then
  P12_PASS="$(openssl rand -base64 24 | tr -d '/+=')"
fi
umask 077
printf '%s' "$P12_PASS" > "$PASSFILE"

cat > "$STATE_DIR/openssl.cnf" <<CONF
[req]
distinguished_name = dn
x509_extensions = cs_ext
prompt = no

[dn]
C  = US
O  = $ORG
OU = $BUNDLE_ID
CN = $CN

[cs_ext]
basicConstraints = critical,CA:TRUE
keyUsage = critical,digitalSignature,nonRepudiation,keyCertSign,cRLSign
extendedKeyUsage = critical,codeSigning
subjectKeyIdentifier = hash
authorityKeyIdentifier = keyid:always
CONF

openssl req -x509 -new -key "$KEY" -out "$CERT" \
  -days "$DAYS" -sha256 -config "$STATE_DIR/openssl.cnf" -extensions cs_ext

# Security.framework still rejects AES-256 wrapped PKCS#12 on some macOS
# releases; the legacy SHA1/3DES recipe imports everywhere.
openssl pkcs12 -export -inkey "$KEY" -in "$CERT" -out "$P12" \
  -name "$CN" -passout "pass:$P12_PASS" \
  -certpbe PBE-SHA1-3DES -keypbe PBE-SHA1-3DES -macalg sha1
chmod 600 "$P12"

LOGIN_KEYCHAIN="$HOME/Library/Keychains/login.keychain-db"
security import "$P12" -k "$LOGIN_KEYCHAIN" -P "$P12_PASS" -A
security add-trusted-cert -k "$LOGIN_KEYCHAIN" -r trustRoot -p codeSign "$CERT"

echo "[identity] signing identifier: $CN"
echo "[identity] cert not before/after:"
openssl x509 -in "$CERT" -noout -dates
echo "[identity] certificate SHA-1 (codesign pins this in the designated requirement):"
security find-certificate -c "$CN" -Z | awk '/SHA-1 hash/{print; exit}'
echo "[identity] SHA-256 (for cross-checking the p12 by eye):"
security find-certificate -c "$CN" -Z | awk '/SHA-256 hash/{print; exit}'
echo
echo "[identity] keychain identities:"
security find-identity -v -p codesigning "$LOGIN_KEYCHAIN"
echo
echo "[identity] p12:      $P12"
echo "[identity] password: $PASSFILE  (store both in your password manager)"
echo "[identity] set APPLE_SIGNING_IDENTITY='$CN' and the matching secret in CI"
