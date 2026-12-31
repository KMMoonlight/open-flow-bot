import type { CheckOutput } from "./CheckOutput";

export type DocumentCheck = { name: string, format: string, sha256: string, size: number, state: string, output: CheckOutput, };
