#!/usr/bin/env bash
# Matches a Linux CI runner to what backend_rust/.cargo/config.toml expects
# on the maintainer's own machine, instead of relaxing that file (which
# intentionally force-links mold and two exact OpenSSL library paths to
# work around aws-lc shadowing system OpenSSL locally -- see the comment
# in that file). Idempotent: safe to run more than once.
set -euo pipefail

echo "Installing mold..."
sudo apt-get update -qq
if ! sudo apt-get install -y mold; then
  echo "apt-get install mold failed; falling back to the upstream prebuilt binary." >&2
  MOLD_VERSION="2.34.0"
  curl -fsSL "https://github.com/rui314/mold/releases/download/v${MOLD_VERSION}/mold-${MOLD_VERSION}-x86_64-linux.tar.gz" \
    | sudo tar -xz -C /usr/local --strip-components=1
fi
mold --version

echo "Linking the runner's OpenSSL libraries to the paths .cargo/config.toml hardcodes..."
# .cargo/config.toml hardcodes /usr/lib/libssl.so.4 and /usr/lib/libcrypto.so.4
# (the maintainer's machine ships OpenSSL 4). Ubuntu 22.04 ships OpenSSL 3
# instead -- find wherever it actually lives and symlink it to the expected
# name rather than relying on a fixed path that varies by runner image.
SSL_LIB="$(ldconfig -p | awk '/libssl\.so\.3/ {print $NF; exit}')"
CRYPTO_LIB="$(ldconfig -p | awk '/libcrypto\.so\.3/ {print $NF; exit}')"

if [ -z "$SSL_LIB" ] || [ -z "$CRYPTO_LIB" ]; then
  echo "Could not locate libssl.so.3 / libcrypto.so.3 via ldconfig -- is libssl-dev installed before this script runs?" >&2
  exit 1
fi

sudo ln -sf "$SSL_LIB" /usr/lib/libssl.so.4
sudo ln -sf "$CRYPTO_LIB" /usr/lib/libcrypto.so.4
echo "Linked: /usr/lib/libssl.so.4 -> $SSL_LIB"
echo "Linked: /usr/lib/libcrypto.so.4 -> $CRYPTO_LIB"
