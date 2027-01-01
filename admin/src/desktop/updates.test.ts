import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { save } from "@tauri-apps/plugin-dialog";
import { DesktopUpdates } from "./updates";

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
  Channel: class {
    constructor(public onmessage: (percent: number) => void) {}
  },
}));
vi.mock("@tauri-apps/plugin-dialog", () => ({ save: vi.fn() }));

const current = "0.1.0";
const release = { version: "0.1.1", name: "OpenFlow-0.1.1-macOS-arm64.dmg", size: 300, url: "https://github.com/KMMoonlight/open-flow-bot/releases/tag/v0.1.1" };
const path = "/tmp/update.dmg";

beforeEach(() => {
  vi.resetAllMocks();
  vi.stubGlobal("localStorage", { getItem: vi.fn(), setItem: vi.fn() });
  vi.mocked(invoke).mockResolvedValue({ current, release });
});

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe("desktop updates", () => {
  it("checks once on mount, reschedules from manual checks and stops on unmount", async () => {
    vi.useFakeTimers();
    const updates = new DesktopUpdates();
    updates.watch()();
    const stop = updates.watch();
    const hour = 3600_000;
    await vi.advanceTimersByTimeAsync(hour);
    window.dispatchEvent(new Event("focus"));
    expect(invoke).toHaveBeenCalledTimes(1);
    await updates.check();
    await vi.advanceTimersByTimeAsync(6 * hour - 1);
    expect(invoke).toHaveBeenCalledTimes(2);
    await vi.advanceTimersByTimeAsync(1);
    expect(invoke).toHaveBeenCalledTimes(3);
    stop();
    await vi.advanceTimersByTimeAsync(7 * hour);
    window.dispatchEvent(new Event("focus"));
    expect(invoke).toHaveBeenCalledTimes(3);
  });

  it("deduplicates checks and downloads and keeps the verified file through a network failure", async () => {
    const updates = new DesktopUpdates();
    await Promise.all([updates.check(), updates.check()]);
    expect(invoke).toHaveBeenCalledTimes(1);
    expect(invoke).toHaveBeenCalledWith("check_update");
    vi.mocked(save).mockResolvedValue(path);
    await Promise.all([updates.download(), updates.check(), updates.download()]);
    expect(save).toHaveBeenCalledTimes(1);
    expect(invoke).toHaveBeenCalledTimes(2);
    expect(invoke).toHaveBeenLastCalledWith("download_update", expect.objectContaining({ name: release.name, path }));
    vi.mocked(invoke).mockResolvedValueOnce({ current, issue: "limited" });
    await updates.check();
    expect(updates.read()).toMatchObject({ saved: path, release, issue: "limited" });
    vi.mocked(invoke).mockResolvedValueOnce({ current });
    await updates.check();
    expect(updates.read().saved).toBeUndefined();
    expect(updates.read().release).toBeUndefined();
  });

  it("recovers from a failed save dialog and ignores late progress after cancellation", async () => {
    const updates = new DesktopUpdates();
    await updates.check();
    vi.mocked(save).mockRejectedValueOnce(new Error()).mockResolvedValue(path);
    await updates.download();
    expect(updates.read()).toMatchObject({ phase: "idle", issue: "save" });
    vi.mocked(invoke).mockRejectedValueOnce("cancelled");
    await updates.download();
    const params = vi.mocked(invoke).mock.calls[1][1] as { progress: { onmessage: (value: number) => void } };
    params.progress.onmessage(50);
    expect(updates.read()).toMatchObject({ phase: "idle", percent: 0, issue: undefined });
    expect(updates.read().saved).toBeUndefined();
  });

  it("only restarts on request after a verified download and blocks competing actions until exit", async () => {
    const updates = new DesktopUpdates();
    await updates.check();
    await updates.install();
    expect(invoke).toHaveBeenCalledTimes(1);
    vi.mocked(save).mockResolvedValue(path);
    await updates.download();
    expect(invoke).toHaveBeenCalledTimes(2);
    await Promise.all([updates.install(), updates.install(), updates.download(), updates.check(), updates.reveal()]);
    expect(invoke).toHaveBeenCalledTimes(3);
    expect(invoke).toHaveBeenLastCalledWith("install_update", { name: release.name });
    expect(updates.read()).toMatchObject({ phase: "installing", saved: path });
    expect(save).toHaveBeenCalledTimes(1);
  });

  it("keeps the verified download for retry after rollback but clears it for a replaced asset", async () => {
    const updates = new DesktopUpdates();
    vi.mocked(invoke).mockResolvedValueOnce({ current, release, saved: path });
    await updates.check();
    vi.mocked(invoke).mockRejectedValueOnce("restart");
    await updates.install();
    expect(updates.read()).toMatchObject({ phase: "idle", issue: "restart", saved: path });
    await updates.check();
    await updates.install();
    expect(updates.read().saved).toBeUndefined();
    expect(invoke).toHaveBeenCalledTimes(3);
  });

  it.each(["missing", "integrity", "identity", "expired"])("requires another download after %s", async issue => {
    const updates = new DesktopUpdates();
    vi.mocked(invoke).mockResolvedValueOnce({ current, release, saved: path }).mockRejectedValueOnce(issue);
    await updates.check();
    await updates.install();
    await updates.install();
    expect(updates.read()).toMatchObject({ phase: "idle", issue, saved: undefined });
    expect(invoke).toHaveBeenCalledTimes(2);
  });
});
