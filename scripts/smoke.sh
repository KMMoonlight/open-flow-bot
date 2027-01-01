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
curl -fsS "$BASE/v1/ready" | python3 -c 'import json,sys
r=json.load(sys.stdin)
if r.get("status") != "ready" or r.get("gateway_only") is not True or r.get("executor") is not None:
    sys.exit("网关未就绪")
print("网关已就绪")'
