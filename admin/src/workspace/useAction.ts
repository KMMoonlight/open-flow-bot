import { useRef, useState } from "react";
import { errorMessage } from "@/api";

export function useAction(reload?: () => void) {
  const lock = useRef(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  async function run(callback: () => Promise<unknown>) {
    if (lock.current) return;
    lock.current = true;
    setBusy(true);
    setError("");
    try {
      await callback();
    } catch (e) {
      setError(errorMessage(e));
    } finally {
      lock.current = false;
      setBusy(false);
      reload?.();
    }
  }
  return { run, busy, error, setError };
}
