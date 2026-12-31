import { Link } from "react-router-dom";
import { useEffect } from "react";
import { useAuth } from "@/auth";
import { api } from "@/api";
import { useAsync } from "@/hooks";
import { ErrorBanner } from "@/components/ui";
import type { ModelEffects } from "@/api-types/ModelEffects";
import { botName } from "./BotAvatar";
import { useWorkspace } from "./WorkspaceContext";

export function ModelImpact({
  bot,
  model,
  provider,
  budget,
}: {
  bot?: string;
  model?: boolean;
  provider?: boolean;
  budget?: boolean;
}) {
  const { token } = useAuth();
  const { botNames } = useWorkspace();
  const { data, error, reload } = useAsync(
    (signal) => api.get<ModelEffects>("/v1/model-choices/effects", token!, undefined, signal),
    [token]
  );
  useEffect(() => {
    const refresh = () => {
      if (!document.hidden) reload();
    };
    const timer = setInterval(refresh, 15000);
    document.addEventListener("visibilitychange", refresh);
    return () => {
      clearInterval(timer);
      document.removeEventListener("visibilitychange", refresh);
    };
  }, [reload]);
  const items = data?.items.filter((i) =>
    bot
      ? i.dynamic && i.bot_id === bot
      : (budget && i.inherits_budget) || (i.dynamic && ((model && i.inherits_model) || (provider && i.inherits_provider)))
  );
  if (error) return <ErrorBanner message={error} onRetry={reload} />;
  if (!items?.length) return null;
  return (
    <section className="mt-2 rounded-lg border border-hairline px-3 py-2 text-xs" aria-label="受影响的待发消息">
      <strong>保存后，{items.length} 条待发消息将沿用新设置</strong>
      <div className="mt-1 max-h-32 overflow-y-auto">
        {items.map((i) => (
          <Link
            key={i.id}
            to={"/conversations/" + i.conversation_id}
            target="_blank"
            rel="noreferrer"
            className="block min-h-11 truncate py-3 text-primary-active"
            title={i.preview}
          >
            {botName({ id: i.bot_id, name: i.bot }, botNames)} · {i.title} · {i.preview || "附件"}
          </Link>
        ))}
      </div>
    </section>
  );
}
