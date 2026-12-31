import { useRef, useState, type FormEvent, type ReactNode } from "react";
import { Link } from "react-router-dom";
import { FolderOpen, GitBranch, Package, Search, Upload } from "lucide-react";
import { useAuth } from "@/auth";
import { api, errorMessage, formatBytes, formatDate } from "@/api";
import { useAsync, useDebounced } from "@/hooks";
import {
  Badge,
  Button,
  ConfirmDialog,
  ErrorBanner,
  Field,
  Input,
  LoadingRows,
  Modal,
  Select,
  useToast,
} from "@/components/ui";
import type { DirectoryPage } from "@/api-types/DirectoryPage";
import type { DirectorySkill } from "@/api-types/DirectorySkill";
import type { MarketSkill } from "@/api-types/MarketSkill";
import type { SkillMarket } from "@/api-types/SkillMarket";
import type { InstalledSkill } from "@/api-types/InstalledSkill";
import type { SkillPackage } from "@/api-types/SkillPackage";
import type { PackagePreview } from "@/api-types/PackagePreview";
import type { PackageRequest } from "@/api-types/PackageRequest";
import type { PackageChange } from "@/api-types/PackageChange";
import "./skillMarket.css";

const base = "/v1/skill-packages";
const builtin = (source: string) => source.startsWith("market:");
const publisher = (source: string) =>
  builtin(source) ? "Wency" : source === "local" ? "本地文件" : source.split("/").slice(3, 5).join("/");
const matches = (query: string, ...fields: string[]) =>
  fields.join(" ").toLowerCase().includes(query.trim().toLowerCase());

export type ImportTarget = { source: string; item?: InstalledSkill; path?: string; title?: string };
type Run = (task: () => Promise<void>) => void;

function PackageInfo({ m, content }: { m: SkillPackage; content: string }) {
  return (
    <div className="skill-info">
      <h3>{m.name}</h3>
      <p>{m.description}</p>
      <dl>
        <dt>来源</dt>
        <dd>
          {m.source.startsWith("https://") ? (
            <a className="up-link" href={m.source} target="_blank" rel="noreferrer">
              {publisher(m.source)}
            </a>
          ) : (
            publisher(m.source)
          )}
          {m.path && " · " + m.path}
        </dd>
        <dt>版本</dt>
        <dd>{m.version}</dd>
        <dt>声明工具</dt>
        <dd>{m.tools.join("、") || "未声明"}</dd>
        {m.compatibility && (
          <>
            <dt>环境要求</dt>
            <dd>{m.compatibility}</dd>
          </>
        )}
        {!!m.scripts.length && (
          <>
            <dt>脚本</dt>
            <dd>{m.scripts.join("、")}</dd>
          </>
        )}
        {!!m.dependencies.length && (
          <>
            <dt>依赖清单</dt>
            <dd>{m.dependencies.join("、")}</dd>
          </>
        )}
      </dl>
      <details>
        <summary>
          {m.files.length} 个文件 · {formatBytes(m.bytes)}
        </summary>
        <pre>{m.files.join("\n")}</pre>
      </details>
      <details>
        <summary>查看 SKILL.md</summary>
        <pre>{content}</pre>
      </details>
    </div>
  );
}

function send<T>(
  token: string,
  action: "preview" | "install",
  source: string,
  files: File[],
  path?: string,
  digest?: string,
  revision?: string,
  signal?: AbortSignal
) {
  const form = new FormData();
  const input: PackageRequest = {
    source,
    path: path ?? null,
    digest: digest ?? null,
    revision: revision ?? null,
  };
  form.append("request", JSON.stringify(input));
  for (const file of files) form.append("file", file, file.webkitRelativePath || file.name);
  return api.post<T>(base + "/" + action, token, form, signal);
}

export function ImportDialog({
  target,
  close,
  done,
}: {
  target: ImportTarget;
  close: () => void;
  done: (item: InstalledSkill) => void;
}) {
  const token = useAuth().token!;
  const [source, setSource] = useState(target.source);
  const [files, setFiles] = useState<File[]>([]);
  const [path, setPath] = useState(target.path);
  const [manual, setPreview] = useState<PackagePreview>();
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const lock = useRef(false);
  const single = useRef<HTMLInputElement>(null);
  const folder = useRef<HTMLInputElement>(null);
  const local = target.source === "local";
  const current = target.item?.package;
  const automatic = !!target.source && !local;
  const check = useAsync(
    (signal) =>
      automatic
        ? send<PackagePreview>(token, "preview", source, [], target.path, undefined, undefined, signal)
        : Promise.resolve(null),
    [token, automatic, target.path, target.source]
  );
  const preview = manual ?? check.data;
  const selected = preview?.package;
  const addedTools = current && selected ? selected.tools.filter((tool) => !current.tools.includes(tool)) : [];
  const addedFiles = current && selected ? selected.files.filter((file) => !current.files.includes(file)) : [];
  const removedFiles =
    current && selected ? current.files.filter((file) => !selected.files.includes(file)) : [];
  const same = current && selected && selected.digest === current.digest;
  const choices = preview?.choices ?? [];
  const action = selected ? (current ? "确认更新" : "安装技能") : current ? "检查更新" : "预览技能";
  function choose(list: FileList | null) {
    if (!list?.length) return;
    const next = Array.from(list).filter(
      (f) =>
        !f.webkitRelativePath
          .split("/")
          .some((part) => [".git", ".DS_Store", "node_modules", ".venv", "__pycache__"].includes(part))
    );
    setFiles(next);
    setPath(undefined);
    setPreview(undefined);
    setError("");
  }
  async function submit(event: FormEvent) {
    event.preventDefault();
    if (lock.current || check.loading || check.error) return;
    lock.current = true;
    setBusy(true);
    setError("");
    try {
      if (selected) {
        done(
          await send<InstalledSkill>(
            token,
            "install",
            source,
            files,
            selected.path,
            selected.digest,
            target.item?.revision
          )
        );
      } else {
        if (local && (files.length > 256 || files.reduce((n, f) => n + f.size, 0) > 12 * 1024 * 1024))
          throw Error("请选择 256 个文件以内、合计不超过 12 MB 的技能包");
        const result = await send<PackagePreview>(token, "preview", source, files, path ?? choices[0]);
        if (current && result.package && current.name !== result.package.name)
          throw Error("请选择名称为 " + current.name + " 的技能包");
        setPreview(result);
        if (result.choices.length) setPath(result.choices[0]);
      }
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      setBusy(false);
      lock.current = false;
    }
  }
  const title = current
    ? "更新 " + current.name
    : local
    ? "从本地安装"
    : target.title
    ? "安装 " + target.title
    : "从 GitHub 安装";
  return (
    <Modal
      open
      title={title}
      onClose={() => {
        if (!busy) close();
      }}
      footer={
        <>
          {preview && !automatic && !same && (
            <Button
              className="skill-import-back"
              variant="ghost"
              disabled={busy}
              onClick={() => {
                setPreview(undefined);
                setPath(target.path);
                setError("");
              }}
            >
              重选
            </Button>
          )}
          <Button variant="secondary" onClick={close} disabled={busy}>
            {same ? "关闭" : "取消"}
          </Button>
          {!same && !check.error && !check.loading && (
            <Button
              form="skill-import"
              type="submit"
              variant="primary"
              loading={busy}
              disabled={local ? !files.length : !source.trim()}
            >
              {action}
            </Button>
          )}
        </>
      }
    >
      <form id="skill-import" className="skill-info" onSubmit={submit}>
        {check.loading && automatic ? (
          <p role="status">正在读取技能包…</p>
        ) : check.error ? (
          <ErrorBanner message={check.error} onRetry={check.reload} />
        ) : selected && preview ? (
          <>
            {current && (
              <p role="status">
                {same ? "已是当前版本" : "将替换 " + current.version + " 的说明和附属文件，保留启停状态。"}
              </p>
            )}
            {addedTools.length > 0 && <p>新增声明工具 · {addedTools.join("、")}</p>}
            {addedFiles.length > 0 && <p>新增文件 · {addedFiles.join("、")}</p>}
            {removedFiles.length > 0 && <p>移除文件 · {removedFiles.join("、")}</p>}
            <PackageInfo m={selected} content={preview.content} />
          </>
        ) : choices.length ? (
          <Field label="选择技能目录">
            <Select value={path ?? choices[0]} disabled={busy} onChange={(e) => setPath(e.target.value)}>
              {choices.map((v) => (
                <option key={v} value={v}>
                  {v}
                </option>
              ))}
            </Select>
          </Field>
        ) : local ? (
          <>
            <p>选择 SKILL.md、ZIP 或包含 SKILL.md 的文件夹。</p>
            <div className="skill-buttons">
              <input
                hidden
                ref={single}
                type="file"
                accept=".md,.zip"
                aria-label="技能文件"
                onChange={(e) => {
                  choose(e.target.files);
                  e.target.value = "";
                }}
              />
              <input
                hidden
                ref={folder}
                type="file"
                multiple
                {...{ webkitdirectory: "" }}
                aria-label="技能文件夹"
                onChange={(e) => {
                  choose(e.target.files);
                  e.target.value = "";
                }}
              />
              <Button
                type="button"
                data-autofocus
                icon={Upload}
                disabled={busy}
                onClick={() => single.current?.click()}
              >
                选择文件
              </Button>
              <Button type="button" icon={FolderOpen} disabled={busy} onClick={() => folder.current?.click()}>
                选择文件夹
              </Button>
            </div>
            <p className="text-ink-muted" role="status">
              {files.length
                ? (files[0].webkitRelativePath.split("/")[0] || files[0].name) +
                  " · " +
                  files.length +
                  " 个文件 · " +
                  formatBytes(files.reduce((sum, f) => sum + f.size, 0))
                : "最多 256 个文件，合计 12 MB"}
            </p>
          </>
        ) : target.source ? (
          <p>
            {publisher(source)} · {target.path || target.title || current?.name}
          </p>
        ) : (
          <Field label="GitHub 公开仓库或技能目录">
            <Input
              data-autofocus
              required
              type="url"
              placeholder="https://github.com/owner/repo"
              value={source}
              disabled={busy}
              onChange={(e) => {
                setSource(e.target.value);
                setError("");
              }}
            />
          </Field>
        )}
        {error && <ErrorBanner message={error} />}
      </form>
    </Modal>
  );
}

function InstalledRow({
  item,
  open,
  remove,
  run,
  busy,
}: {
  item: InstalledSkill;
  open: (target: ImportTarget) => void;
  remove: () => void;
  run: Run;
  busy: boolean;
}) {
  const token = useAuth().token!;
  const m = item.package;
  const [show, setShow] = useState(false);
  const info = useAsync(
    (signal) =>
      show ? api.get<PackagePreview>(base + "/installed/" + m.name, token, undefined, signal) : Promise.resolve(null),
    [show, token, m.name, item.revision]
  );
  const action = item.enabled ? "停用" : "启用";
  const toggle = () =>
    run(async () => {
      const body: PackageChange = { action: item.enabled ? "disable" : "enable", revision: item.revision };
      await api.post(base + "/installed/" + m.name, token, body);
    });
  const detail = info.data;
  return (
    <li className="skill-row">
      <div className="skill-copy">
        <div className="skill-buttons">
          <h2>{m.name}</h2>
          <Badge tone={item.enabled ? "green" : "neutral"}>{item.enabled ? "已启用" : "已停用"}</Badge>
        </div>
        <p>{m.description}</p>
        <small>
          {publisher(m.source)} · {m.version} · {formatDate(item.updated_at)}
        </small>
      </div>
      <div className="skill-buttons">
        <Button variant="ghost" disabled={busy} onClick={() => setShow(true)}>
          详情
        </Button>
        <Button disabled={busy} onClick={toggle}>
          {action}
        </Button>
        <Button
          disabled={busy}
          onClick={() => open({ item, source: m.source, path: m.source === "local" ? undefined : m.path })}
        >
          更新
        </Button>
        <Button variant="ghost" disabled={busy} onClick={remove}>
          卸载
        </Button>
      </div>
      <Modal
        open={show}
        title="技能详情"
        onClose={() => {
          setShow(false);
        }}
      >
        {info.error ? (
          <ErrorBanner message={info.error} onRetry={info.reload} />
        ) : detail?.package ? (
          <PackageInfo m={detail.package} content={detail.content} />
        ) : (
          <LoadingRows rows={3} />
        )}
      </Modal>
    </li>
  );
}

const batchSize = 20;

function DirectoryResults({
  query,
  hasLocal,
  render,
}: {
  query: string;
  hasLocal: boolean;
  render: (skill: DirectorySkill) => ReactNode;
}) {
  const token = useAuth().token!;
  const [previous, setPrevious] = useState<{ page: number; skills: DirectorySkill[] }>({
    page: 0,
    skills: [],
  });
  const [limit, setLimit] = useState(batchSize);
  const remote = useAsync(
    (signal) => api.get<DirectoryPage>(base + "/search", token, { q: query, page: previous.page }, signal),
    [token, query, previous.page]
  );
  const skills = Array.from(
    new Map([...previous.skills, ...(remote.data?.skills ?? [])].map((m) => [m.source, m])).values()
  );
  if (!skills.length && remote.data && !remote.data.has_more) {
    return hasLocal ? null : <div className="skill-empty" role="status">没有匹配的技能</div>;
  }
  return (
    <section className="skill-directory" aria-label="skills.sh">
      <h2>skills.sh</h2>
      {skills.length > 0 && <ul>{skills.slice(0, limit).map(render)}</ul>}
      {remote.error && <ErrorBanner message={remote.error} onRetry={remote.reload} />}
      {remote.loading && (
        <div role="status" aria-label="正在加载 skills.sh">
          <LoadingRows rows={3} />
        </div>
      )}
      {(skills.length > limit || remote.data?.has_more) && (
        <Button
          variant="ghost"
          onClick={() => {
            if (limit >= skills.length) setPrevious({ page: previous.page + 1, skills });
            setLimit(Math.min(limit, skills.length) + batchSize);
          }}
        >
          加载更多
        </Button>
      )}
    </section>
  );
}

export function SkillMarketPanel({ installed }: { installed: boolean }) {
  const token = useAuth().token!;
  const toast = useToast();
  const data = useAsync((signal) => api.get<SkillMarket>(base, token, undefined, signal), [token, installed]);
  const [query, setQuery] = useState("");
  const [category, setCategory] = useState("");
  const [composing, setComposing] = useState(false);
  const term = query.trim();
  const debounced = useDebounced(term, 300);
  const directory = !installed && (!category || category === "skills.sh");
  const short = Array.from(term).length === 1;
  const [installing, setInstalling] = useState("");
  const [failed, setFailed] = useState("");
  const [target, setTarget] = useState<ImportTarget>();
  const [remove, setRemove] = useState<InstalledSkill>();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const lock = useRef(false);
  const items = data.data?.installed ?? [];
  const catalog = data.data?.catalog ?? [];
  const filtered = catalog.filter(
    (m) =>
      (!category || category === m.category || category === publisher(m.source)) &&
      matches(query, m.name, m.title, m.description, publisher(m.source))
  );
  const found = items.filter(({ package: m }) => matches(query, m.name, m.description, publisher(m.source)));
  const run = async (task: () => Promise<void>, source = "") => {
    if (lock.current) return;
    lock.current = true;
    setBusy(true);
    setError("");
    setInstalling(source);
    setFailed("");
    try {
      await task();
      data.reload();
    } catch (e) {
      setError(errorMessage(e));
      setFailed(source);
      if (source) data.reload();
    } finally {
      setInstalling("");
      setBusy(false);
      lock.current = false;
      setRemove(undefined);
    }
  };
  function done(item: InstalledSkill) {
    toast.push((target?.item ? "已更新 " : "已安装 ") + item.package.name);
    setTarget(undefined);
    setError("");
    data.reload();
  }
  function row(m: MarketSkill | DirectorySkill) {
    const remote = "installs" in m;
    const title = remote ? m.name : m.title;
    const current = items.find((i) => i.package.name === m.name);
    const sameSource = current?.package.source === m.source;
    const internal = builtin(m.source);
    const Icon = internal ? Package : GitBranch;
    const install = () =>
      internal || remote
        ? run(async () => {
            const item = await send<InstalledSkill>(token, "install", m.source, []);
            toast.push("已安装 " + item.package.name);
          }, m.source)
        : setTarget({ source: m.source, title });
    return (
      <li key={m.source} className="skill-row">
        <div className="skill-copy">
          {remote ? (
            <h3>
              <a href={m.source} target="_blank" rel="noreferrer">
                {title}
              </a>
            </h3>
          ) : (
            <>
              <h2>{title}</h2>
              <p>{m.description}</p>
            </>
          )}
          <small>
            <Icon size={16} strokeWidth={1.5} aria-hidden="true" />
            <span>
              {publisher(m.source)}{" "}
              <span className="skill-stat">
                · {remote ? m.installs.toLocaleString("zh-CN") + " 次安装" : m.name}
              </span>
            </span>
          </small>
          {error && failed === m.source && !current && <ErrorBanner message={error} />}
        </div>
        {current ? (
          <Link className="btn btn-ghost" to="/skills?tab=installed">
            {sameSource ? (current.enabled ? "已安装" : "已停用") : "已装同名"}
          </Link>
        ) : (
          <Button
            disabled={busy}
            loading={installing === m.source}
            aria-label={"安装" + title + (remote ? "，来源 " + publisher(m.source) : "")}
            onClick={install}
          >
            安装
          </Button>
        )}
      </li>
    );
  }
  const browsing = directory && !term;
  const first = browsing ? filtered.filter((m) => builtin(m.source)) : filtered;
  const last = browsing ? filtered.filter((m) => !builtin(m.source)) : [];
  return (
    <section className="skill-market">
      <div className="skill-toolbar">
        <div className="skill-search">
          <Search size={16} strokeWidth={1.5} aria-hidden="true" />
          <Input
            type="search"
            aria-label="搜索技能"
            placeholder="搜索技能"
            maxLength={128}
            value={query}
            onCompositionStart={() => setComposing(true)}
            onCompositionEnd={() => setComposing(false)}
            onChange={(e) => setQuery(e.target.value)}
          />
        </div>
        {!installed && (
          <Select aria-label="技能分类" value={category} onChange={(e) => setCategory(e.target.value)}>
            <option value="">全部技能</option>
            <optgroup label="来源">
              <option value="skills.sh">skills.sh</option>
              <option value="Wency">Wency</option>
              <option value="openai/skills">OpenAI</option>
            </optgroup>
            <optgroup label="精选分类">
              {Array.from(new Set(catalog.map((m) => m.category))).map((c) => (
                <option key={c}>{c}</option>
              ))}
            </optgroup>
          </Select>
        )}
      </div>
      {data.error && <ErrorBanner message={data.error} onRetry={data.reload} />}
      {error && !failed && (
        <ErrorBanner
          message={error}
          onRetry={() => {
            data.reload();
            setError("");
          }}
        />
      )}
      {data.loading && !data.data && <LoadingRows rows={4} />}
      {data.data && installed && (
        <ul>
          {found.map((item) => (
            <InstalledRow
              key={item.package.name}
              item={item}
              open={setTarget}
              remove={() => setRemove(item)}
              run={run}
              busy={busy}
            />
          ))}
        </ul>
      )}
      {data.data && !installed && (
        <>
          {!!first.length && <ul>{first.map(row)}</ul>}
          {directory && !short && !composing && (
            term === debounced ? (
              <DirectoryResults key={term} query={term} hasLocal={!!filtered.length} render={row} />
            ) : (
              <LoadingRows rows={2} />
            )
          )}
          {!!last.length && <ul>{last.map(row)}</ul>}
        </>
      )}
      {data.data && (installed ? !found.length : (!directory || short) && !filtered.length) && (
        <div className="skill-empty">
          {installed && !items.length ? (
            <>
              还没有安装技能{" "}
              <Link className="up-link" to="/skills">
                浏览技能市场
              </Link>
            </>
          ) : directory && short ? (
            "输入至少 2 个字符搜索 skills.sh"
          ) : (
            "没有匹配的技能，请调整搜索条件"
          )}
        </div>
      )}
      {target && <ImportDialog target={target} close={() => setTarget(undefined)} done={done} />}
      <ConfirmDialog
        open={!!remove}
        title={"卸载「" + remove?.package.name + "」？"}
        message="将删除技能文件，并从本账号的所有助手中移除该技能。"
        confirmLabel="卸载"
        danger
        loading={busy}
        onClose={() => setRemove(undefined)}
        onConfirm={() =>
          remove &&
          run(async () => {
            await api.post(base + "/installed/" + remove.package.name, token, {
              action: "uninstall",
              revision: remove.revision,
            });
            toast.push("已卸载 " + remove.package.name);
          })
        }
      />
    </section>
  );
}
