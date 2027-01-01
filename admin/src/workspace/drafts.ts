import { desktop } from "@/desktop/bridge";
import { effortLabels } from "@/reasoning";
import type { SendChoice } from "./followUp";

export type DraftFile = {
  id: string; name: string; copyLabel?: string;
  source?: string; attention?: string;
};
export type Caret = { start: number; end: number; direction: "forward" | "backward" | "none" };
export type EditTarget = {
  turn: string; conversation: string; key: string; path: string; version: string; signoff: string | null; location?: string;
  edition?: number;
};
type Selection={choice:import("@/api-types/ModelChoice").ModelChoice|null};
export type Submission = {
  selection?:Selection;
  planRevision?: string;
  text: string; files: DraftFile[]; review?: boolean; requestId: string; deferred: boolean;
  instructionFor?: string; edit?: EditTarget; caret?: Caret;
};
export type Draft = {
  selection?:Selection;
  planRevision?: string;
  text?: string; files?: DraftFile[]; choice?: SendChoice | null; caret?: Caret;
  pending?: Submission; edit?: EditTarget; fromBranch?: boolean;
};

const prefix = "wency.draft.v2:";
const memory = new Map<string, string>();
const signedOut: Draft = Object.freeze({});
const updates = new EventTarget();
let generation = 0;

export function clearPrivateDrafts(purge = true) {
  generation++;
  memory.clear();
  if (!purge) return;
  try {
    const keys=Array.from({length:localStorage.length},(_,i)=>localStorage.key(i));
    for (const key of keys) if (key?.startsWith(prefix)) localStorage.removeItem(key);
  } catch { return; }
}

function validFiles(files: DraftFile[]) {
  return Array.isArray(files) && files.length<=16 && files.every(f => typeof f?.id === "string" && typeof f?.name === "string" &&
    (f.copyLabel === undefined || typeof f.copyLabel === "string") &&
    (f.source === undefined || typeof f.source === "string") &&
    (f.attention === undefined || typeof f.attention === "string"));
}

function validCaret(caret?: Caret) {
  return !caret || (Number.isSafeInteger(caret.start) && caret.start >= 0 &&
    Number.isSafeInteger(caret.end) && caret.end >= caret.start && ["forward","backward","none"].includes(caret.direction));
}
function validEdit(edit?: EditTarget) {
  return !edit || (typeof edit === "object" && [edit.turn, edit.conversation, edit.key, edit.path, edit.version]
    .every(value => typeof value === "string") && !!edit.turn && !!edit.conversation && !!edit.version &&
    (edit.signoff === null || typeof edit.signoff === "string") &&
    (edit.edition === undefined || (Number.isSafeInteger(edit.edition) && edit.edition > 0)) &&
    (edit.location == null || typeof edit.location === "string"));
}

function validSelection(sel?:Selection){
  return !sel||sel.choice===null||!!(sel.choice&&typeof sel.choice.model==="string"&&typeof sel.choice.provider==="string"&&
    (sel.choice.effort===null||typeof sel.choice.effort === "string" && Object.hasOwn(effortLabels, sel.choice.effort)));
}
function decode(raw: string | null): Draft {
  if (!raw) return {};
  try {
    const d: Draft = JSON.parse(raw);
    if (!d || (d.planRevision != null && typeof d.planRevision !== "string") ||
      (d.pending?.planRevision != null && typeof d.pending.planRevision !== "string") || !validSelection(d.selection)||!validSelection(d.pending?.selection) || typeof d !== "object" || Array.isArray(d) || (d.text != null && typeof d.text !== "string") ||
      (d.files != null && !validFiles(d.files)) || !validCaret(d.caret) || !validEdit(d.edit) ||
      (d.choice != null && (!["queue","direct"].includes(d.choice.mode) ||
        (d.choice.turnId !== null && typeof d.choice.turnId !== "string") ||
        (d.choice.mode === "direct" && !d.choice.turnId))) ||
      (d.pending && (!validFiles(d.pending.files) || typeof d.pending.text !== "string" ||
        !validEdit(d.pending.edit) || !validCaret(d.pending.caret) || typeof d.pending.deferred !== "boolean" ||
        (d.pending.instructionFor != null && typeof d.pending.instructionFor !== "string") ||
        typeof d.pending.requestId !== "string" || !d.pending.requestId))) return {};
    return d;
  } catch { return {}; }
}

export function draftStore(me: { device_id: string; user: { id: string } }, scope: string) {
  const key = prefix + (desktop ? desktop.server + ":" : "") + JSON.stringify([me.user.id, me.device_id, scope]);
  const session = generation;
  let last: string | null | undefined;
  let cached: Draft = {};
  const read = (): Draft => {
    if (session !== generation) return signedOut;
    let raw = memory.get(key) ?? null;
    if (raw === null) {
      try { raw = localStorage.getItem(key); } catch { raw = null; }
    }
    if (last !== raw) {
      last = raw;
      cached = decode(raw);
    }
    return cached;
  };
  function write(next: Draft) {
    if (session !== generation) return;
    const file = ({ id, name, copyLabel, source, attention }: DraftFile) => ({ id, name, copyLabel, source, attention });
    const raw = next.selection || next.text || next.choice || next.files?.length || next.edit || next.pending || next.fromBranch
      ? JSON.stringify({ ...next, files: next.files?.map(file),
          pending: next.pending && { ...next.pending, files: next.pending.files.map(file) } }) : null;
    if (last === raw && last !== undefined) return;
    try {
      if (raw === null) localStorage.removeItem(key);
      else localStorage.setItem(key, raw);
      memory.delete(key);
    } catch {
      memory.set(key, raw ?? "");
    }
    last = raw;
    cached = decode(raw);
    updates.dispatchEvent(new Event(key));
  }
  function subscribe(onChange: () => void) {
    const sync = (e: StorageEvent) => { if (e.key === key || e.key === null) onChange(); };
    updates.addEventListener(key, onChange);
    window.addEventListener("storage", sync);
    return () => {
      updates.removeEventListener(key, onChange);
      window.removeEventListener("storage", sync);
    };
  }
  function patch(fields: Partial<Draft>) { write({ ...read(), ...fields }); }
  function finish(id: string) {
    if (read().pending?.requestId === id) patch({ pending: undefined });
  }
  function attach(saved: DraftFile, replaceId?: string) {
    const files = read().files ?? [];
    if (replaceId) {
      if (!files.some(file => file.id === replaceId)) return;
      const duplicate = files.some(file => file.id === saved.id && file.id !== replaceId);
      patch({ files: duplicate ? files.filter(file => file.id !== replaceId)
        : files.map(file => file.id === replaceId ? saved : file) });
    } else if (files.length < 16 && !files.some(file => file.id === saved.id)) patch({ files: [...files, saved] });
  }
  return { read, write, subscribe, patch, finish, attach, active: () => session === generation };
}
export type DraftStore = ReturnType<typeof draftStore>;
