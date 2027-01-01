import { Channel, invoke } from "@tauri-apps/api/core";
import { save } from "@tauri-apps/plugin-dialog";

const interval = 6 * 60 * 60 * 1000;
const dismissedKey = "openflow.desktop.dismissedUpdate";

type Release = { version: string; name: string; size: number; url: string };
type Report = { current: string; release?: Release; issue?: string; saved?: string };
type Snapshot = Partial<Report> & {
  phase: "idle" | "checking" | "choosing" | "downloading" | "cancelling" | "revealing" | "installing";
  percent: number;
  dismissed?: string;
};

export class DesktopUpdates {
  private state: Snapshot = { phase: "idle", percent: 0 };
  private listeners = new Set<() => void>();
  private nextCheck = 0;

  read = () => this.state;

  subscribe = (callback: () => void) => {
    this.listeners.add(callback);
    return () => { this.listeners.delete(callback); };
  };

  private change(values: Partial<Snapshot>) {
    this.state = { ...this.state, ...values };
    this.listeners.forEach(notify => notify());
  }

  watch = () => {
    let timer: number;
    const due = () => {
      window.clearTimeout(timer);
      if (Date.now() >= this.nextCheck) void this.check();
      timer = window.setTimeout(due, Math.max(60_000, this.nextCheck - Date.now()));
    };
    due();
    window.addEventListener("focus", due);
    return () => {
      window.clearTimeout(timer);
      window.removeEventListener("focus", due);
    };
  };

  check = async () => {
    if (this.state.phase !== "idle") return;
    this.nextCheck = Date.now() + interval;
    this.change({ phase: "checking", issue: undefined });
    try {
      const { current, release, issue, saved } = await invoke<Report>("check_update");
      const keep = issue === "network" || issue === "limited" || issue === "busy";
      this.change({
        current, issue,
        release: keep ? this.state.release : release,
        saved: keep ? this.state.saved : saved,
        dismissed: localStorage.getItem(dismissedKey) ?? undefined,
      });
    } catch {
      this.change({ issue: "network" });
    } finally {
      this.change({ phase: "idle" });
    }
  };

  dismiss = () => {
    const dismissed = this.state.release?.version;
    if (!dismissed) return;
    localStorage.setItem(dismissedKey, dismissed);
    this.change({ dismissed });
  };

  download = async () => {
    const { release, phase } = this.state;
    if (!release || phase !== "idle") return;
    this.change({ phase: "choosing", issue: undefined, percent: 0 });
    try {
      const path = await save({ defaultPath: release.name, filters: [{ name: "DMG", extensions: ["dmg"] }] });
      if (!path) return;
      this.change({ phase: "downloading" });
      const progress = new Channel<number>(percent => this.change({ percent }));
      try {
        await invoke("download_update", { name: release.name, path, progress });
        this.change({ saved: path, issue: undefined });
      } finally {
        progress.onmessage = () => {};
      }
    } catch (cause) {
      if (cause !== "cancelled") this.change({ issue: this.state.phase === "choosing" ? "save" : String(cause) });
    } finally {
      this.change({ phase: "idle" });
    }
  };

  cancel = async () => {
    if (this.state.phase !== "downloading") return;
    this.change({ phase: "cancelling" });
    try {
      await invoke("cancel_update_download");
    } catch {
      if (this.read().phase === "cancelling") this.change({ phase: "downloading", issue: "cancel" });
    }
  };

  install = async () => {
    const { release, saved, phase } = this.state;
    if (!release || !saved || phase !== "idle") return;
    this.change({ phase: "installing", issue: undefined });
    try {
      await invoke("install_update", { name: release.name });
    } catch (cause) {
      const issue = typeof cause === "string" ? cause : "install";
      const discard = ["integrity", "missing", "identity", "expired"].includes(issue);
      this.change({ phase: "idle", issue, saved: discard ? undefined : saved, release: issue === "expired" ? undefined : release });
    }
  };

  reveal = async () => {
    const { saved, phase } = this.state;
    if (!saved || phase !== "idle") return;
    this.change({ phase: "revealing", issue: undefined });
    try {
      await invoke("open_saved_file", { path: saved, mode: "reveal" });
    } catch {
      this.change({ issue: "reveal" });
    } finally {
      this.change({ phase: "idle" });
    }
  };
}
