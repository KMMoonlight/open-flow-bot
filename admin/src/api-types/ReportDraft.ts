import type { DocumentFile } from "./DocumentFile";
import type { DocumentSource } from "./DocumentSource";
import type { PullSource } from "./PullSource";

export type ReportDraft = { chat: DocumentSource | null, files: Array<DocumentFile>, digest: string | null, id: string, plan: string, revision: number, state: string, trial: boolean, repo: string, source: string, target: string, start: string, end: string, checked_at: string, pulls: Array<PullSource>, body: string, source_revision: number, target_revision: number, confirmed_by: string | null, confirmed_at: string | null, approved_version: number | null, delivery_key: string | null, receipt: string | null, detail: string, };
