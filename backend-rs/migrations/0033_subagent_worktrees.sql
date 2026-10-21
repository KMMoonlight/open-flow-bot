-- Subagents can run in an isolated git worktree of the user's workspace.
-- The child turn carries the workspace-relative subdirectory; executor calls
-- from the child resolve against it, while uploads (/files) stay user-wide.
ALTER TABLE turns ADD COLUMN workspace_subdir TEXT;

ALTER TABLE subagent_runs ADD COLUMN worktree_path TEXT;
ALTER TABLE subagent_runs ADD COLUMN worktree_branch TEXT;
ALTER TABLE subagent_runs ADD COLUMN worktree_base TEXT;
ALTER TABLE subagent_runs ADD COLUMN worktree_json TEXT;
