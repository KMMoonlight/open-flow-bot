from __future__ import annotations

import re

from ..config import Settings

# Commands that are destructive or hard to undo. The list is intentionally
# conservative: false positives only cost one approval click.
DANGEROUS_PATTERNS: list[tuple[str, str]] = [
    (r"\brm\s+(-[a-zA-Z]*[rf][a-zA-Z]*\s+)+", "recursive or forced delete"),
    (r"\bmkfs(\.[a-z0-9]+)?\b", "format a filesystem"),
    (r"\bdd\s+if=", "raw disk copy"),
    (r"\bshutdown\b|\breboot\b|\bpoweroff\b", "shut down the machine"),
    (r">\s*/etc/", "overwrite a system config"),
    (r"\bcurl\b[^|]*\|\s*(ba)?sh\b", "pipe a remote script into a shell"),
    (r":\(\)\s*\{", "fork bomb"),
    (r"\bchmod\s+-R\s+777\s+/\s*$", "make the root filesystem world-writable"),
    (r"\bkill\s+-9\s+1\b", "kill init"),
    (r"\bgit\s+(reset\s+--hard|clean\s+-[a-z]*f)", "discard working tree changes"),
]

DANGEROUS_RE = [(re.compile(pattern), reason) for pattern, reason in DANGEROUS_PATTERNS]


def requires_approval(
    tool_name: str,
    arguments: dict,
    settings: Settings,
    always_allow: list[str] | None = None,
) -> tuple[bool, str | None]:
    if settings.approval_mode == "off":
        return False, None
    if tool_name != "shell":
        return False, None
    command = str(arguments.get("command", ""))
    if always_allow and command.strip() in always_allow:
        return False, None
    if settings.approve_all_shell:
        return True, "approval required for every shell command (APPROVE_ALL_SHELL=1)"
    for pattern, reason in DANGEROUS_RE:
        if pattern.search(command):
            return True, reason
    return False, None
