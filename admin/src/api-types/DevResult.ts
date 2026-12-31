import type { DevSession } from "./DevSession";
import type { DevTree } from "./DevTree";

export type DevResult = { content: string | null, commit: string | null, tree: DevTree | null, session: DevSession | null, port: number | null, html: string | null, };
