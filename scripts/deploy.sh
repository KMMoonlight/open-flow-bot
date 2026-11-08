#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

if [ ! -f .env ]; then
  echo "missing .env"
  echo "  cp .env.example .env"
  echo "  then set DOMAIN, EXECUTOR_TOKEN, AGENT_UID, AGENT_GID"
  exit 1
fi

# 卷挂载的是 ./data-rs（见 docker-compose.yml 的 /data、/files、/snapshots），
# 不是 ./data——建错目录的话容器里那些绑定路径会不存在。
mkdir -p data-rs/db data-rs/files data-rs/workspace data-rs/snapshots \
         data-rs/memory data-rs/skills data-rs/plugins data-rs/logs

# On Linux the bind-mounted directories must be writable by AGENT_UID:AGENT_GID.
# Run this once if you are deploying as root:
#   chown -R "$(id -u):$(id -g)" data-rs

docker compose up -d --build
docker compose ps
echo
echo "health:"
curl -fsS "${PUBLIC_BASE_URL:-http://127.0.0.1}/v1/health" || true
echo
echo "pair a device:"
echo "  docker compose exec api admin pair"
