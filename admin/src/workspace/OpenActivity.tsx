import { tr } from "@/i18n";
import { Navigate, useParams } from "react-router-dom";
import { useAuth } from "@/auth";
import { api } from "@/api";
import { useAsync } from "@/hooks";
import type { ActivityFeed } from "@/api-types/ActivityFeed";
import { activityPath } from "./activity";
import { noticePath } from "./taskNotices";

export function OpenActivity() {
  const { token, me } = useAuth();
  const received = Number(useParams().at);
  const result = useAsync(
    (signal) =>
      Number.isSafeInteger(received) && received > 0
        ? api.post<ActivityFeed>(activityPath, token!, { received }, signal)
        : Promise.resolve(null),
    [received, token]
  );
  if (result.loading) return <p role="status">{tr("正在核对最新进展…")}</p>;
  return <Navigate replace to={noticePath(result.data?.target ?? null, !!me?.execution_records_enabled)} />;
}
