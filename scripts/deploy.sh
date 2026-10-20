#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

if [ ! -f .env ]; then
  echo "missing .env"
  echo "  cp .env.example .env"
  echo "  then set DOMAIN, EXECUTOR_TOKEN, AGENT_UID, AGENT_GID"
  exit 1
fi

mkdir -p data/db data/files data/workspace data/memory data/skills data/logs

# On Linux the bind-mounted directories must be writable by AGENT_UID:AGENT_GID.
# Run this once if you are deploying as root:
#   chown -R "$(id -u):$(id -g)" data

docker compose up -d --build
docker compose ps
echo
echo "health:"
curl -fsS "${PUBLIC_BASE_URL:-http://127.0.0.1}/v1/health" || true
echo
echo "pair a device:"
echo "  docker compose exec api python -m app.cli pair"
