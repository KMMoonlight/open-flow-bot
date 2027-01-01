import { tr, translateLabel } from "@/i18n";
import { uploadFile } from "@/api";
import type { DraftFile, DraftStore } from "./drafts";

export type FileSource = "本机" | "拖入" | "粘贴" | "拍照" | "我的文件" | "云端文档";
export type AddFiles = (files: readonly (File | DraftFile)[], source: FileSource, replace?: string) => void;
const inFlight = new Set<string>();
export const localFile = (id: string) => id.startsWith("local:");
export const preparingFile = (id: string) => inFlight.has(id);

export async function prepareFiles(
  store: DraftStore,
  token: string,
  input: readonly (File | DraftFile)[],
  source: FileSource,
  replace?: string
) {
  const original = store.read().files ?? [];
  if (!store.active() || !input.length || (replace && !original.some((f) => f.id === replace))) return;
  const todo: { file: File; slot: DraftFile }[] = [];
  const files = [...original];
  for (const entry of input) {
    if (!replace && files.length >= 16) break;
    if (!(entry instanceof File) && files.some((f) => f.id === entry.id)) continue;
    const slot: DraftFile =
      entry instanceof File
        ? { id: "local:" + crypto.randomUUID(), name: entry.name || tr("图片"), source }
        : { id: entry.id, name: entry.name, source, copyLabel: entry.copyLabel };
    if (entry instanceof File) {
      if (entry.size > 50 * 1024 * 1024) slot.attention = "选择 50 MB 以内的文件";
      else {
        inFlight.add(slot.id);
        todo.push({ file: entry, slot });
      }
    }
    if (replace) {
      files[files.findIndex((f) => f.id === replace)] = slot;
      break;
    }
    files.push(slot);
  }
  store.patch({ files });
  const upload = async () => {
    for (let job = todo.shift(); job; job = todo.shift()) {
      const { file, slot } = job;
      if (!store.read().files?.some((f) => f.id === slot.id)) {
        inFlight.delete(slot.id);
        continue;
      }
      let saved: DraftFile;
      try {
        const info = await uploadFile<DraftFile>("/v1/files", token, file);
        saved = { id: info.id, name: info.name, source };
      } catch {
        saved = { ...slot, attention: "上传失败" };
      } finally {
        inFlight.delete(slot.id);
      }
      store.attach(saved, slot.id);
    }
  };
  await Promise.all([upload(), upload(), upload()]);
}

export function distinctFileLabel(file: DraftFile, index: number, all: DraftFile[]) {
  return all.some((other) => other.id !== file.id && other.name === file.name)
    ? `${file.copyLabel ?? (file.source ? translateLabel(file.source) : tr("附件"))} · ${index + 1}`
    : file.copyLabel;
}
