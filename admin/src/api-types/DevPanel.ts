import type { DevSession } from "./DevSession";
import type { DevSnapshot } from "./DevSnapshot";
import type { DevTree } from "./DevTree";

export type DevPanel = { tree: DevTree | null, directory: string, workspace: DevSnapshot, can_write: boolean, terminal: boolean, preview: boolean, cli: boolean, check: boolean, seconds: number, recent: Array<DevSession>, code_runs: Array<DevSession>, };
