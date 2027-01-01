#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
executor=wency-executor-check:local
api=wency-api-check:local
docker build -f backend-rs/Dockerfile.executor -t "$executor" backend-rs
docker build -f backend-rs/Dockerfile.api -t "$api" backend-rs
limits=(--rm --cap-drop ALL --security-opt no-new-privileges:true --pids-limit 512)
server=''
sandbox_options=(--security-opt seccomp=unconfined)
if [[ ${WENCY_TEST_APPARMOR:-} == open-flow-ci ]]; then
  sandbox_options+=(--security-opt apparmor=open-flow-ci)
fi
worker=$(docker run -d "${limits[@]}" --network none "${sandbox_options[@]}" \
  -e SANDBOX_MODE=bwrap -e SANDBOX_NETWORK=0 -e EXECUTOR_TOKEN=fixture \
  -e SNAPSHOTS_DIR=/tmp/checkpoints -e EXEC_WALL_SECONDS=60 \
  -e DEV_WORKSPACE_LOCATION=executor -e DEV_WORKSPACE_ACCOUNT=fixture \
  -e DEV_TEST_COMMAND='grep -q good src/sample.txt && printf checked' \
  -e DEV_CLI_COMMAND='git --version && exec cat' "$executor" </dev/null)
cleanup() {
  if [[ -n "$server" ]]; then docker stop -t 3 "$server" >/dev/null || true; fi
  docker stop -t 3 "$worker" >/dev/null || true
}
trap cleanup EXIT
limits+=(--network "container:$worker" --read-only --tmpfs /tmp:rw,nosuid,nodev,size=256m)
server=$(docker run -d "${limits[@]}" -e EXECUTOR_TOKEN=fixture \
  -e DATA_DIR=/tmp/data -e FILES_DIR=/tmp/data/files -e HOME=/tmp \
  -e ADDR=127.0.0.1:8080 -e EXECUTOR_URL=http://127.0.0.1:8090 \
  -e WORKBENCH_ENABLED=1 -e WORKBENCH_WRITE_ENABLED=1 -e DEV_TERMINAL_ENABLED=1 \
  -e DEV_PREVIEW_ENABLED=1 -e DEV_CLI_ENABLED=1 -e DEV_SESSION_SECONDS=60 \
  -e MODEL_PROVIDER=openai -e OPENAI_MODEL=dev -e OPENAI_API_KEY=fixture \
  -e OPENAI_BASE_URL=http://127.0.0.1:8001/v1 -e AUTO_MEMORY=0 \
  -e BACKUP_ENABLED=0 -e SCHEDULER_ENABLED=0 -e RATE_LIMIT_ENABLED=0 "$api" </dev/null)
docker run -i "${limits[@]}" --entrypoint python3 "$executor" -IBu - < scripts/check-workbench.py
