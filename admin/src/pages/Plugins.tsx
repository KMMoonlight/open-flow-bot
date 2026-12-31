import { Fragment, useState } from "react";
import {
  ChevronDown,
  ChevronRight,
  Package,
  RefreshCw,
  Search as SearchIcon,
} from "lucide-react";
import { useAuth } from "@/auth";
import { api } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  Badge,
  Button,
  Card,
  EmptyState,
  ErrorBanner,
  Input,
  LoadingRows,
  PageHeader,
} from "@/components/ui";
import type { PluginsResponse } from "@/types";

export function PluginsPage() {
  const { token: authToken } = useAuth();
  const token = authToken!;
  useDocumentTitle("插件");

  const plugins = useAsync(
    () => api.get<PluginsResponse>("/v1/plugins", token),
    [token],
  );
  const [query, setQuery] = useState("");
  const [expanded, setExpanded] = useState<string | null>(null);

  const rows = (plugins.data?.plugins ?? []).filter((plugin) => {
    if (!query.trim()) return true;
    const needle = query.trim().toLowerCase();
    return (
      plugin.name.toLowerCase().includes(needle) ||
      plugin.description.toLowerCase().includes(needle) ||
      plugin.tools.some((tool) => tool.toLowerCase().includes(needle)) ||
      plugin.hooks.some((hook) => hook.toLowerCase().includes(needle))
    );
  });

  return (
    <div className="animate-fade-up">
      <PageHeader
        title="插件"
        actions={
          <Button
            variant="utility"
            icon={RefreshCw}
            onClick={plugins.reload}
            loading={plugins.loading}
          >
            刷新
          </Button>
        }
      />

      <div className="relative mb-3 max-w-sm">
        <SearchIcon
          size={16} strokeWidth={1.5}
          className="pointer-events-none absolute left-3 top-1/2 -translate-y-1/2 text-ink-faint"
        />
        <Input
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          placeholder="按名称、工具或钩子搜索"
          className="pl-8"
        />
      </div>

      {plugins.error ? (
        <ErrorBanner message={plugins.error} onRetry={plugins.reload} />
      ) : (
        <Card className="overflow-hidden">
          {plugins.loading ? (
            <LoadingRows rows={4} columns={3} />
          ) : !rows.length ? (
            <EmptyState
              icon={Package}
              title={query.trim() ? "没有匹配的插件" : "暂无已安装插件"}
              description="插件通过 WENCY_PLUGIN_DIR 指向的目录加载，提供额外的工具与生命周期钩子。"
            />
          ) : (
            <div className="overflow-x-auto">
              <table className="table-shell">
                <thead>
                  <tr>
                    <th className="w-8" />
                    <th>插件</th>
                    <th>能力</th>
                    <th className="hidden lg:table-cell">来源</th>
                  </tr>
                </thead>
                <tbody>
                  {rows.map((plugin) => {
                    const open = expanded === plugin.name;
                    return (
                      <Fragment key={plugin.name}>
                        <tr
                          className="cursor-pointer"
                          onClick={() => setExpanded(open ? null : plugin.name)}
                        >
                          <td className="text-ink-faint">
                            {open ? (
                              <ChevronDown size={16} strokeWidth={1.5} />
                            ) : (
                              <ChevronRight size={16} strokeWidth={1.5} />
                            )}
                          </td>
                          <td>
                            <div className="font-semibold text-ink">
                              {plugin.name}
                            </div>
                            <div className="text-[12px] text-ink-faint">
                              {plugin.description || "—"}
                            </div>
                          </td>
                          <td>
                            <div className="flex flex-wrap gap-1">
                              <Badge tone="blue">{plugin.tools.length} 个工具</Badge>
                              <Badge tone="purple">
                                {plugin.hooks.length} 个钩子
                              </Badge>
                            </div>
                          </td>
                          <td className="hidden font-mono text-[12px] text-ink-faint lg:table-cell">
                            {plugin.source}
                          </td>
                        </tr>
                        {open ? (
                          <tr>
                            <td />
                            <td colSpan={3} className="bg-canvas/60">
                              <div className="grid gap-3 py-1 sm:grid-cols-2">
                                <div>
                                  <div className="label mb-1">工具</div>
                                  <div className="flex flex-wrap gap-1">
                                    {plugin.tools.length ? (
                                      plugin.tools.map((tool) => (
                                        <span
                                          key={tool}
                                          className="rounded border border-hairline bg-surface px-2 py-1 font-mono text-[12px] text-ink-muted"
                                        >
                                          {tool}
                                        </span>
                                      ))
                                    ) : (
                                      <span className="text-[12px] text-ink-faint">
                                        无
                                      </span>
                                    )}
                                  </div>
                                </div>
                                <div>
                                  <div className="label mb-1">钩子</div>
                                  <div className="flex flex-wrap gap-1">
                                    {plugin.hooks.length ? (
                                      plugin.hooks.map((hook) => (
                                        <span
                                          key={hook}
                                          className="rounded border border-hairline bg-surface px-2 py-1 font-mono text-[12px] text-ink-muted"
                                        >
                                          {hook}
                                        </span>
                                      ))
                                    ) : (
                                      <span className="text-[12px] text-ink-faint">
                                        无
                                      </span>
                                    )}
                                  </div>
                                </div>
                              </div>
                            </td>
                          </tr>
                        ) : null}
                      </Fragment>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </Card>
      )}
    </div>
  );
}
