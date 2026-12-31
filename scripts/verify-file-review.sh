#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
image="wency-file-review-check:local"
docker build --build-arg INSTALL_FILE_REVIEW=true -f backend-rs/Dockerfile.api -t "$image" backend-rs

"${FILE_REVIEW_PYTHON:-python3}" - <<'PY' | docker run --rm -i --network none \
  --read-only --cap-drop ALL --security-opt no-new-privileges:true \
  --tmpfs /tmp:rw,nosuid,nodev,size=768m --memory 2g --pids-limit 512 \
  -e DATA_DIR=/tmp/data -e FILES_DIR=/tmp/data/files -e HOME=/tmp \
  -e ADDR=127.0.0.1:8080 -e RUST_LOG=warn -e SCHEDULER_ENABLED=0 \
  -e BACKUP_ENABLED=0 -e BROWSER_ENABLED=0 -e FILE_REVIEW_ENABLED=1 \
  -e FILE_REVIEW_OCR=1 -e EXECUTOR_TOKEN=fixture \
  --entrypoint sh "$image" -ec 'cd /tmp; tar -xf -; python3 -IB check.py'
import subprocess, sys, tarfile, tempfile
from pathlib import Path

with tempfile.TemporaryDirectory() as root:
    subprocess.run([sys.executable, "admin/scripts/file-samples.py", root], check=True)
    with tarfile.open(fileobj=sys.stdout.buffer, mode="w|") as bundle:
        bundle.add("scripts/check-file-review.py", arcname="check.py")
        for path in sorted(Path(root).iterdir()):
            if path.is_file():
                bundle.add(path, arcname=path.name)
PY
