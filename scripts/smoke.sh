#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

BASE="${1:-http://127.0.0.1}"
echo "health:"
curl -fsS "$BASE/v1/health"
echo
echo "setup status:"
curl -fsS "$BASE/v1/setup/status"
echo
echo "pairing code:"
docker compose exec api python -m app.cli pair
