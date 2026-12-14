#!/usr/bin/env bash
# Run the end-to-end test with nvm-managed Node (22+ provides global WebSocket).
# The Node version can be overridden: NODE_VERSION=24 bash tests/e2e.sh
set -e

export NVM_DIR="${NVM_DIR:-$HOME/.nvm}"
if [ ! -s "$NVM_DIR/nvm.sh" ]; then
  echo "nvm not found at $NVM_DIR/nvm.sh" >&2
  exit 1
fi

# shellcheck disable=SC1090
. "$NVM_DIR/nvm.sh"
WANTED="${NODE_VERSION:-22}"
nvm use "$WANTED" >/dev/null

# Call nvm's binary directly: other version managers (e.g. Volta) can sit ahead of nvm
# on PATH, so plain `node` would silently use the wrong installation. `nvm which node`
# would resolve the `node` dist-alias (latest), not the version selected above.
NODE_BIN="$(nvm which "$WANTED")"
[ -x "$NODE_BIN" ] || { echo "nvm node not found: $NODE_BIN" >&2; exit 1; }
echo "Using nvm Node $("$NODE_BIN" --version)"

cd "$(dirname "$0")/.."
exec "$NODE_BIN" tests/e2e.mjs "$@"
