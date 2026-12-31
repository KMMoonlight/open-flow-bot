import type { DevChange } from "./DevChange";
import type { DevFile } from "./DevFile";

export type DevSnapshot = { revision: string, files: Array<DevFile>, changes: Array<DevChange>, compared: Array<string>, head: string, branch: string, main_head: string, main_branch: string, dirty: boolean, main_dirty: boolean, patch: string, truncated: boolean, sandbox: string, network: boolean, location: string, account: string, cli_label: string, cli_cost: string, codex: boolean, code_write: boolean, check_label: string, };
