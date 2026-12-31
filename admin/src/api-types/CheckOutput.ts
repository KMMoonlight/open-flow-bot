import type { CheckPage } from "./CheckPage";
import type { CheckTable } from "./CheckTable";

export type CheckOutput = { tables: Array<CheckTable>, pages: Array<CheckPage>, findings: Array<string>, html: string | null, text: string | null, };
