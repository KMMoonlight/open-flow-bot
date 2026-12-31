import type { CodeThread } from "./CodeThread";

export type DevSession = { code: CodeThread | null, id: string, kind: string, revision: string, status: string, stdout: string, stderr: string, exit_code: number | null, created_at: string, expires_at: string, };
