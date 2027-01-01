import type { UserListEntry } from "./UserListEntry";
import type { UserQuota } from "./UserQuota";

export type UserList = { default_quota: UserQuota, users: Array<UserListEntry>, };
