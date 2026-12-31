import { useMemo, useState, type ReactNode } from "react";
import {
  BookOpen,
  Check,
  Copy,
  ExternalLink,
  Link2,
  Lock,
  Search as SearchIcon,
  Unlock,
} from "lucide-react";
import { useAuth } from "@/auth";
import { api } from "@/api";
import { useAsync, useDocumentTitle } from "@/hooks";
import {
  Badge,
  Card,
  EmptyState,
  ErrorBanner,
  Input,
  PageHeader,
  Spinner,
  useToast,
} from "@/components/ui";

type JsonSchema = {
  $ref?: string;
  type?: string | string[];
  format?: string;
  description?: string;
  enum?: unknown[];
  default?: unknown;
  example?: unknown;
  properties?: Record<string, JsonSchema>;
  required?: string[];
  items?: JsonSchema;
  oneOf?: JsonSchema[];
  anyOf?: JsonSchema[];
  allOf?: JsonSchema[];
  additionalProperties?: boolean | JsonSchema;
  minimum?: number;
  nullable?: boolean;
};

type OpenApiParameter = {
  name: string;
  in?: string;
  required?: boolean;
  description?: string;
  schema?: JsonSchema;
};

type OpenApiMedia = { schema?: JsonSchema };

type OpenApiOperation = {
  operationId?: string;
  summary?: string;
  description?: string;
  tags?: string[];
  parameters?: OpenApiParameter[];
  requestBody?: {
    required?: boolean;
    description?: string;
    content?: Record<string, OpenApiMedia>;
  };
  responses?: Record<
    string,
    { description?: string; content?: Record<string, OpenApiMedia> }
  >;
  security?: unknown[];
};

type OpenApiSpec = {
  info?: { title?: string; version?: string; description?: string };
  tags?: { name?: string; "x-displayName"?: string; description?: string }[];
  paths?: Record<string, Record<string, OpenApiOperation>>;
  components?: { schemas?: Record<string, JsonSchema> };
};

const METHODS = ["get", "post", "put", "patch", "delete"] as const;

const METHOD_TONE: Record<string, string> = {
  get: "text-positive bg-positive-wash",
  post: "text-primary-active bg-primary-wash",
  put: "text-warning bg-warning-wash",
  patch: "text-info-purple bg-info-purple-wash",
  delete: "text-danger bg-danger-wash",
};

const STATUS_TONE = (code: string) => {
  if (code.startsWith("2")) return "green" as const;
  if (code.startsWith("3")) return "blue" as const;
  if (code.startsWith("4")) return "orange" as const;
  return "red" as const;
};

function refName(ref: string) {
  return ref.split("/").pop() ?? ref;
}

function formatSample(format?: string, name?: string): string {
  switch (format) {
    case "date-time":
      return "2026-01-01T00:00:00Z";
    case "date":
      return "2026-01-01";
    case "uuid":
      return "00000000-0000-0000-0000-000000000000";
    case "uri":
    case "url":
      return "https://example.com";
    case "email":
      return "user@example.com";
    case "byte":
      return "<base64>";
    default:
      return name ? `<${name}>` : "<string>";
  }
}

function schemaExample(
  schema: JsonSchema | undefined,
  schemas: Record<string, JsonSchema>,
  depth = 0,
  seen: string[] = [],
  name?: string,
): unknown {
  if (!schema || depth > 6) return null;
  if (schema.$ref) {
    const target = refName(schema.$ref);
    if (seen.includes(target) || !schemas[target]) return `<${target}>`;
    return schemaExample(
      schemas[target],
      schemas,
      depth + 1,
      [...seen, target],
      target,
    );
  }
  const given = schema.example ?? schema.default;
  if (given !== undefined) return given;
  if (schema.enum?.length) return schema.enum[0];
  if (schema.oneOf?.length) {
    return schemaExample(schema.oneOf[0], schemas, depth + 1, seen, name);
  }
  if (schema.anyOf?.length) {
    return schemaExample(schema.anyOf[0], schemas, depth + 1, seen, name);
  }
  if (schema.allOf?.length) {
    const merged: Record<string, unknown> = {};
    for (const part of schema.allOf) {
      const value = schemaExample(part, schemas, depth + 1, seen, name);
      if (value && typeof value === "object" && !Array.isArray(value)) {
        Object.assign(merged, value as Record<string, unknown>);
      }
    }
    return merged;
  }

  const type = Array.isArray(schema.type)
    ? (schema.type.find((entry) => entry !== "null") ?? "string")
    : schema.type;

  if (type === "object" || schema.properties) {
    const out: Record<string, unknown> = {};
    for (const [key, value] of Object.entries(schema.properties ?? {})) {
      out[key] = schemaExample(value, schemas, depth + 1, seen, key);
    }
    return out;
  }
  if (type === "array") {
    return [schemaExample(schema.items, schemas, depth + 1, seen, name)];
  }
  if (type === "integer" || type === "number") {
    return schema.minimum ?? 0;
  }
  if (type === "boolean") return true;
  return formatSample(schema.format, name);
}

function schemaLabel(schema?: JsonSchema): string {
  if (!schema) return "—";
  if (schema.$ref) return refName(schema.$ref);
  const type = Array.isArray(schema.type) ? schema.type.join(" | ") : schema.type;
  if (type === "array") return `${schemaLabel(schema.items)}[]`;
  return type ?? (schema.properties ? "object" : "any");
}

function paramType(parameter: OpenApiParameter): string {
  const schema = parameter.schema;
  if (!schema) return "any";
  const type = Array.isArray(schema.type)
    ? schema.type.join(" | ")
    : schema.type;
  if (schema.enum?.length) return schema.enum.map((v) => String(v)).join(" | ");
  if (type === "array") return `${schemaLabel(schema.items)}[]`;
  return type ?? "any";
}

function firstJsonBody(operation: OpenApiOperation) {
  const content = operation.requestBody?.content ?? {};
  const media =
    content["application/json"] ??
    Object.entries(content).find(([key]) => key.includes("json"))?.[1];
  return media?.schema;
}

function queryString(operation: OpenApiOperation) {
  const query = (operation.parameters ?? []).filter(
    (p) => p.in === "query" && p.required,
  );
  if (!query.length) return "";
  return (
    "?" +
    query.map((p) => `${p.name}=<${p.name}>`).join("&")
  );
}

function curlFor(
  method: string,
  path: string,
  operation: OpenApiOperation,
  schemas: Record<string, JsonSchema>,
  origin: string,
) {
  const resolved = path.replace(/\{([^}]+)\}/g, "<$1>");
  const lines = [`curl -X ${method.toUpperCase()} '${origin}${resolved}${queryString(operation)}'`];
  if ((operation.security ?? []).length) {
    lines.push("  -H 'authorization: Bearer $TOKEN'");
  }
  const body = firstJsonBody(operation);
  if (body) {
    lines.push("  -H 'content-type: application/json'");
    lines.push(`  -d '${JSON.stringify(schemaExample(body, schemas), null, 0)}'`);
  }
  return lines.join(" \\\n");
}

type Endpoint = {
  id: string;
  method: string;
  path: string;
  tag: string;
  operation: OpenApiOperation;
};

export function ApiDocsPage() {
  const { token: authToken } = useAuth();
  const token = authToken!;
  const toast = useToast();
  useDocumentTitle("API 文档");

  const spec = useAsync(() => api.get<OpenApiSpec>("/v1/openapi.json", token), [
    token,
  ]);

  const [filter, setFilter] = useState("");
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [copied, setCopied] = useState<string | null>(null);

  const schemas = spec.data?.components?.schemas ?? {};

  const endpoints = useMemo<Endpoint[]>(() => {
    const paths = spec.data?.paths ?? {};
    const list: Endpoint[] = [];
    for (const [path, operations] of Object.entries(paths)) {
      for (const [method, operation] of Object.entries(operations)) {
        if (!METHODS.includes(method as (typeof METHODS)[number])) continue;
        list.push({
          id: `${method.toUpperCase()} ${path}`,
          method,
          path,
          tag: operation.tags?.[0] ?? "other",
          operation,
        });
      }
    }
    return list.sort(
      (a, b) => a.path.localeCompare(b.path) || a.method.localeCompare(b.method),
    );
  }, [spec.data]);

  const tagMeta = useMemo(() => {
    const map = new Map<string, { label: string; description?: string }>();
    for (const tag of spec.data?.tags ?? []) {
      if (!tag.name) continue;
      map.set(tag.name, {
        label: tag["x-displayName"] ?? tag.name,
        description: tag.description,
      });
    }
    return map;
  }, [spec.data]);

  const grouped = useMemo(() => {
    const needle = filter.trim().toLowerCase();
    const matched = needle
      ? endpoints.filter(
          (endpoint) =>
            endpoint.path.toLowerCase().includes(needle) ||
            endpoint.id.toLowerCase().includes(needle) ||
            (endpoint.operation.summary ?? "").toLowerCase().includes(needle) ||
            endpoint.tag.toLowerCase().includes(needle) ||
            (tagMeta.get(endpoint.tag)?.label ?? "").includes(needle),
        )
      : endpoints;

    const order: string[] = [];
    const buckets = new Map<string, Endpoint[]>();
    for (const endpoint of matched) {
      if (!buckets.has(endpoint.tag)) {
        buckets.set(endpoint.tag, []);
        order.push(endpoint.tag);
      }
      buckets.get(endpoint.tag)!.push(endpoint);
    }
    return order.map((tag) => ({ tag, items: buckets.get(tag)! }));
  }, [endpoints, filter, tagMeta]);

  const visible = grouped.flatMap((group) => group.items);
  const selected = visible.find((endpoint) => endpoint.id === selectedId) ?? visible[0] ?? null;

  async function copy(text: string, key: string) {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(key);
      window.setTimeout(() => setCopied(null), 1600);
    } catch {
      toast.push("可选中文本手动复制", "error");
    }
  }

  const origin = typeof window === "undefined" ? "" : window.location.origin;

  return (
    <div className="animate-fade-up">
      <PageHeader
        title="API 文档"
        actions={
          <>
            <span className="text-[12px] text-ink-faint">
              {spec.data?.info?.version ? `v${spec.data.info.version}` : ""}
            </span>
            <a
              href="/v1/openapi.json"
              target="_blank"
              rel="noreferrer"
              className="btn btn-utility btn-sm gap-2"
            >
              <ExternalLink size={16} strokeWidth={1.5} />
              原始 OpenAPI JSON
            </a>
          </>
        }
      />

      {spec.error ? (
        <ErrorBanner message={spec.error} onRetry={spec.reload} />
      ) : spec.loading || !spec.data ? (
        <div className="flex items-center gap-2 px-1 py-10 text-[12px] text-ink-faint">
          <Spinner className="h-4 w-4" />
          正在读取 openapi.json…
        </div>
      ) : !endpoints.length ? (
        <EmptyState
          icon={BookOpen}
          title="接口定义待加载"
          description="载入接口定义后可查看路径和参数。"
        />
      ) : (
        <div className="grid gap-3 lg:grid-cols-[290px_minmax(0,1fr)]">
          <div className="min-w-0 lg:sticky lg:top-3 lg:max-h-[calc(100vh-6rem)] lg:self-start">
            <Card className="flex max-h-[inherit] min-h-0 flex-col overflow-hidden">
              <div className="border-b border-hairline p-2">
                <div className="relative">
                  <SearchIcon
                    size={16} strokeWidth={1.5}
                    className="pointer-events-none absolute top-1/2 left-3 -translate-y-1/2 text-ink-faint"
                  />
                  <Input
                    value={filter}
                    onChange={(event) => setFilter(event.target.value)}
                    placeholder="搜索路径、摘要或分组"
                    className="h-9 pl-9 text-[13px]"
                  />
                </div>
                <div className="mt-2 px-1 text-[12px] text-ink-faint">
                  {endpoints.length} 个接口 · {tagMeta.size} 个分组
                  {filter.trim() ? ` · 命中 ${visible.length}` : ""}
                </div>
              </div>
              <div className="min-h-0 flex-1 overflow-y-auto p-2">
                {!grouped.length ? (
                  <div className="px-2 py-6 text-center text-[12px] text-ink-faint">
                    换个关键词查找接口
                  </div>
                ) : (
                  grouped.map((group) => (
                    <div key={group.tag} className="mb-2 last:mb-0">
                      <div className="px-2 py-1 text-[12px] font-medium text-ink-faint">
                        {tagMeta.get(group.tag)?.label ?? group.tag}
                      </div>
                      <div className="space-y-px">
                        {group.items.map((endpoint) => {
                          const active = selected?.id === endpoint.id;
                          return (
                            <button
                              key={endpoint.id}
                              type="button"
                              onClick={() => setSelectedId(endpoint.id)}
                              aria-pressed={active}
                              className={
                                "flex min-h-11 w-full items-start gap-2 rounded px-2 py-1 text-left transition-colors " +
                                (active
                                  ? "bg-primary-wash"
                                  : "hover:bg-canvas")
                              }
                            >
                              <span
                                className={
                                  "mt-px shrink-0 rounded px-1 py-px font-mono text-[12px] font-semibold uppercase " +
                                  (METHOD_TONE[endpoint.method] ?? "bg-canvas text-ink-muted")
                                }
                              >
                                {endpoint.method}
                              </span>
                              <span className="min-w-0">
                                <span
                                  className={
                                    "block truncate font-mono text-[12px] " +
                                    (active ? "text-primary-active" : "text-ink-secondary")
                                  }
                                >
                                  {endpoint.path}
                                </span>
                                <span className="block truncate text-[12px] leading-4 text-ink-faint">
                                  {endpoint.operation.summary ?? "—"}
                                </span>
                              </span>
                            </button>
                          );
                        })}
                      </div>
                    </div>
                  ))
                )}
              </div>
            </Card>
          </div>

          <div className="min-w-0">
            {selected ? (
              <OperationDetail
                endpoint={selected}
                schemas={schemas}
                origin={origin}
                tagLabel={tagMeta.get(selected.tag)?.label ?? selected.tag}
                tagDescription={tagMeta.get(selected.tag)?.description}
                copied={copied}
                onCopy={copy}
              />
            ) : (
              <Card className="p-6">
                <EmptyState
                  icon={Link2}
                  title="选一个接口"
                  description="左侧按分组列出全部接口，点开后可以看参数、请求体示例和 curl。"
                />
              </Card>
            )}
          </div>
        </div>
      )}
    </div>
  );
}

function OperationDetail({
  endpoint,
  schemas,
  origin,
  tagLabel,
  tagDescription,
  copied,
  onCopy,
}: {
  endpoint: Endpoint;
  schemas: Record<string, JsonSchema>;
  origin: string;
  tagLabel: string;
  tagDescription?: string;
  copied: string | null;
  onCopy: (text: string, key: string) => void;
}) {
  const { operation } = endpoint;
  const secured = (operation.security ?? []).length > 0;
  const parameters = operation.parameters ?? [];
  const pathParams = parameters.filter((p) => p.in === "path");
  const queryParams = parameters.filter((p) => p.in === "query");
  const bodySchema = firstJsonBody(operation);
  const responses = Object.entries(operation.responses ?? {});

  return (
    <div className="space-y-3">
      <Card>
        <div className="border-b border-hairline px-4 py-3">
          <div className="flex flex-wrap items-center gap-2">
            <span
              className={
                "rounded px-2 py-0.5 font-mono text-[12px] font-semibold uppercase " +
                (METHOD_TONE[endpoint.method] ?? "bg-canvas text-ink-muted")
              }
            >
              {endpoint.method}
            </span>
            <code className="font-mono text-[13px] break-all text-ink">
              {endpoint.path}
            </code>
            <div className="ml-auto flex items-center gap-1">
              <button
                type="button"
                onClick={() =>
                  onCopy(
                    curlFor(endpoint.method, endpoint.path, operation, schemas, origin),
                    `curl:${endpoint.id}`,
                  )
                }
                className="btn btn-ghost h-8 gap-2 px-2 text-[13px]"
                title="复制 curl"
              >
                {copied === `curl:${endpoint.id}` ? (
                  <Check size={16} strokeWidth={1.5} />
                ) : (
                  <Copy size={16} strokeWidth={1.5} />
                )}
                curl
              </button>
            </div>
          </div>
          <div className="mt-2 text-[13px] font-medium text-ink">
            {operation.summary ?? endpoint.path}
          </div>
          <div className="mt-1 flex flex-wrap items-center gap-2">
            <Badge tone={secured ? "blue" : "green"} className="gap-1">
              {secured ? <Lock size={13} strokeWidth={1.5} /> : <Unlock size={13} strokeWidth={1.5} />}
              {secured ? "需要 Bearer token" : "公开"}
            </Badge>
            <Badge tone="neutral">{tagLabel}</Badge>
            {operation.operationId ? (
              <span className="font-mono text-[12px] text-ink-faint">
                {operation.operationId}
              </span>
            ) : null}
          </div>
        </div>

        {operation.description ? (
          <p className="border-b border-hairline px-4 py-3 text-[12px] leading-relaxed whitespace-pre-line text-ink-muted">
            {operation.description}
          </p>
        ) : null}

        {parameters.length ? (
          <Section title="参数">
            <div className="overflow-x-auto">
              <table className="table-shell">
                <thead>
                  <tr>
                    <th className="w-[180px]">名称</th>
                    <th className="w-[70px]">位置</th>
                    <th className="w-[120px]">类型</th>
                    <th className="hidden md:table-cell">说明</th>
                  </tr>
                </thead>
                <tbody>
                  {[...pathParams, ...queryParams, ...parameters.filter(
                    (p) => p.in !== "path" && p.in !== "query",
                  )].map((parameter) => (
                    <tr key={`${parameter.in}:${parameter.name}`}>
                      <td>
                        <span className="font-mono text-[12px] text-ink">
                          {parameter.name}
                        </span>
                        {parameter.required ? (
                          <span className="ml-1 text-[12px] text-danger">*</span>
                        ) : null}
                      </td>
                      <td className="text-[12px] text-ink-muted">
                        {parameter.in ?? "—"}
                      </td>
                      <td className="font-mono text-[12px] text-ink-muted">
                        {paramType(parameter)}
                      </td>
                      <td className="hidden text-[12px] text-ink-muted md:table-cell">
                        {parameter.description ??
                          (parameter.schema?.default !== undefined
                            ? `默认 ${String(parameter.schema.default)}`
                            : "—")}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </Section>
        ) : null}

        {bodySchema ? (
          <Section
            title="请求体"
            hint={`application/json · ${schemaLabel(bodySchema)}`}
            copy={
              <CopyButton
                active={copied === `body:${endpoint.id}`}
                onClick={() =>
                  onCopy(
                    JSON.stringify(schemaExample(bodySchema, schemas), null, 2),
                    `body:${endpoint.id}`,
                  )
                }
              />
            }
          >
            <CodeBlock
              value={JSON.stringify(schemaExample(bodySchema, schemas), null, 2)}
            />
          </Section>
        ) : null}

        <Section title="响应">
          <div className="space-y-2">
            {responses.map(([code, response]) => {
              const schema =
                response.content?.["application/json"]?.schema ??
                Object.values(response.content ?? {})[0]?.schema;
              return (
                <div key={code}>
                  <div className="flex flex-wrap items-center gap-2">
                    <Badge tone={STATUS_TONE(code)} className="font-mono">
                      {code}
                    </Badge>
                    <span className="text-[12px] text-ink-muted">
                      {response.description ?? "—"}
                    </span>
                    {schema && schemaLabel(schema) !== "Error" ? (
                      <span className="font-mono text-[12px] text-ink-faint">
                        {schemaLabel(schema)}
                      </span>
                    ) : null}
                  </div>
                  {schema && code.startsWith("2") ? (
                    <div className="mt-2">
                      <CodeBlock
                        value={JSON.stringify(
                          schemaExample(schema, schemas),
                          null,
                          2,
                        )}
                      />
                    </div>
                  ) : null}
                </div>
              );
            })}
            {!responses.length ? (
              <div className="text-[12px] text-ink-faint">响应格式由服务端定义</div>
            ) : null}
          </div>
        </Section>

        <Section title="curl">
          <CodeBlock
            value={curlFor(endpoint.method, endpoint.path, operation, schemas, origin)}
          />
        </Section>
      </Card>

      <div className="flex items-start gap-2 rounded-lg border border-hairline bg-canvas px-3 py-3 text-[12px] text-ink-muted">
        <BookOpen size={16} strokeWidth={1.5} className="mt-1 shrink-0 text-ink-faint" />
        <div>
          <span className="font-medium text-ink">{tagLabel}</span>
          {tagDescription ? ` — ${tagDescription}` : null}
          <span className="mt-1 block text-[12px] text-ink-faint">
            本页由 <code className="font-mono">openapi.json</code>{" "}
            实时生成，刷新即可查看更新。示例值根据接口定义生成。
          </span>
        </div>
      </div>
    </div>
  );
}

function Section({
  title,
  hint,
  copy,
  children,
}: {
  title: string;
  hint?: string;
  copy?: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className="border-b border-hairline px-4 py-3 last:border-b-0">
      <div className="mb-2 flex items-center gap-2">
        <span className="text-[12px] font-medium text-ink-faint">
          {title}
        </span>
        {hint ? (
          <span className="font-mono text-[12px] text-ink-faint">{hint}</span>
        ) : null}
        {copy ? <span className="ml-auto">{copy}</span> : null}
      </div>
      {children}
    </div>
  );
}

function CopyButton({
  active,
  onClick,
}: {
  active: boolean;
  onClick: () => void;
}) {
  return (
    <button
      type="button"
      onClick={onClick}
      className="btn btn-ghost h-7 gap-1.5 px-2 text-[12px]"
      title="复制"
    >
      {active ? <Check size={14} strokeWidth={1.5} /> : <Copy size={14} strokeWidth={1.5} />}
      {active ? "已复制" : "复制"}
    </button>
  );
}

function CodeBlock({ value }: { value: string }) {
  return (
    <pre className="max-h-[320px] overflow-auto rounded-lg border border-hairline bg-canvas p-3 font-mono text-[12px] leading-relaxed whitespace-pre-wrap text-ink-secondary">
      {value}
    </pre>
  );
}
