import { tr } from "@/i18n";
import { api, ApiError, fileBlob, saveBlob } from "@/api";
import type { SharedFile } from "@/api-types/SharedFile";
import type { TeamFile } from "@/api-types/TeamFile";
import type { TeamPage } from "@/api-types/TeamPage";

export type DraftTeamFile = TeamFile & { base64?: string };
export type FileFilter = "all" | "mine" | "pinned";

export async function prepareTeamFile(file: File): Promise<DraftTeamFile> {
  const message = tr("请选择 128 KB 以内的 UTF-8 文本文件（TXT、MD、CSV 或 JSON）。");
  if (file.size > 128 * 1024 || !/\.(txt|md|csv|json)$/i.test(file.name)) throw new Error(message);
  const bytes = new Uint8Array(await file.arrayBuffer());
  if (bytes.includes(0)) throw new Error(message);
  try {
    new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    throw new Error(message);
  }
  let raw = "";
  for (const byte of bytes) raw += String.fromCharCode(byte);
  return { id: crypto.randomUUID(), name: file.name, size: file.size, base64: btoa(raw) };
}

export function teamAttachments(files: DraftTeamFile[], shared: boolean) {
  if (!shared) return { file_ids: files.map(file => file.id) };
  return { attachments: files.map(({ id, name, base64 }) => base64 === undefined ? { id } : { name, base64 }) };
}

export function teamFiles(base: string, token: string) {
  const path = base + "/files";
  const url = (id: string) => path + "/" + encodeURIComponent(id);
  async function read(id: string, signal?: AbortSignal) {
    try {
      return await fileBlob(url(id), token, signal);
    } catch (e) {
      if (e instanceof ApiError && [403, 404, 410].includes(e.status)) {
        throw new Error(tr("群文件已撤回或访问权限已变更，请查看最新群文件。"), { cause: e });
      }
      throw e;
    }
  }
  return {
    list: (filter: FileFilter, q: string, page: number, signal: AbortSignal) =>
      api.get<SharedFile[]>(path, token, { q, mine: filter === "mine", pinned: filter === "pinned", offset: page * 20 }, signal),
    preview: async (id: string, signal: AbortSignal) => (await read(id, signal)).text(),
    download: async (file: TeamFile) => saveBlob(await read(file.id), file.name),
    pin: (file: SharedFile) => api.patch(url(file.id), token, { pinned: !file.pinned }),
    withdraw: (id: string) => api.delete(url(id), token),
    source: async (file: SharedFile, signal: AbortSignal) => {
      const data = await api.get<TeamPage>(base, token, { before_seq: file.seq + 1 }, signal);
      const message = data.messages.find(m => m.id === file.message_id);
      if (!message) throw new Error(tr("原消息已失效，请返回群文件。"));
      return message;
    },
  };
}
