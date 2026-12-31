ALTER TABLE turns ADD COLUMN workspace_subdir TEXT;

ALTER TABLE subagent_runs ADD COLUMN worktree_path TEXT;
ALTER TABLE subagent_runs ADD COLUMN worktree_branch TEXT;
ALTER TABLE subagent_runs ADD COLUMN worktree_base TEXT;
ALTER TABLE subagent_runs ADD COLUMN worktree_json TEXT;
