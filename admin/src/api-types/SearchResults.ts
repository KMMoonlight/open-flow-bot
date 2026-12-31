import type { SearchHit } from "./SearchHit";

export type SearchResults = { query: string, mode: string, hits: Array<SearchHit>, };
