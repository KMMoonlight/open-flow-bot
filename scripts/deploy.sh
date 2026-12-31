#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."

if [[ ${1:-} == --remote ]]; then
  host=${2:-}
  if [[ ! $host =~ ^([a-zA-Z0-9_][a-zA-Z0-9_.-]*@)?[a-zA-Z0-9][a-zA-Z0-9_.-]*$ ]]; then
    echo '请指定 SSH 目标，例如 --remote user@server' >&2
    exit 2
  fi
  shift 2
  command='cd "$HOME/wency-bot" && bash scripts/deploy.sh'
  for arg in "$@"; do
    [[ $arg =~ ^[a-zA-Z0-9.=_:-]+$ && $arg != --remote ]] || { echo '请检查远程部署参数' >&2; exit 2; }
    command+=" $arg"
  done
  echo "正在上传部署文件到 $host 的 ~/wency-bot"
  COPYFILE_DISABLE=1 tar -czf - --exclude='.env' --exclude='*/.env*' --exclude='.DS_Store' \
    .env.example .env.gateway.example docker-compose.yml docker-compose.gateway.yml Caddyfile searxng/settings.yml \
    scripts/{deploy.sh,deploy.py,verify-sandbox.sh} \
    backend-rs/{.dockerignore,Dockerfile.api,Dockerfile.executor,Cargo.toml,Cargo.lock,openapi.json,src,migrations} \
    admin/{.dockerignore,Dockerfile,nginx.conf,package.json,package-lock.json,index.html,admin/index.html,tsconfig.json,vite.config.ts,src,public} \
    browser/{Dockerfile,package.json,package-lock.json,server.js,effects.js,handoff.js} |
    ssh "$host" 'mkdir -p "$HOME/wency-bot" && cd "$HOME/wency-bot" && tar -xzf -'
  if [[ -t 0 ]]; then
    exec ssh -t "$host" "$command"
  fi
  exec ssh "$host" "$command"
fi

if ! command -v python3 >/dev/null; then
  echo '部署需要 Python 3.8 或更高版本，请先安装 python3。' >&2
  exit 1
fi
exec python3 -Iu scripts/deploy.py "$@"
