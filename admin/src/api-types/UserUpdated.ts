import type { UserChanges } from "./UserChanges";
import type { UserResponse } from "./UserResponse";

export type UserUpdated = { user: UserResponse, changes: UserChanges, };
