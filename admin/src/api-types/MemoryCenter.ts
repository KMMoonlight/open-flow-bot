import type { ManagedMemory } from "./ManagedMemory";
import type { MemoryDestination } from "./MemoryDestination";

export type MemoryCenter = { entries: Array<ManagedMemory>, destinations: Array<MemoryDestination>, revision: number, inject: boolean, available: boolean, pending_sync: number, external: boolean, };
