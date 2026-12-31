import { useEffect, useState } from "react";
import { Rows3, Rows4 } from "lucide-react";
import { cn } from "@/components/ui";

export type TableDensity = "comfortable" | "compact";

const STORAGE_KEY = "wency.admin.density";

function readDensity(): TableDensity {
  try {
    const raw = localStorage.getItem(STORAGE_KEY);
    if (raw === "compact" || raw === "comfortable") return raw;
  } catch {
    void 0;
  }
  return "comfortable";
}

export function useDensity() {
  const [density, setDensity] = useState<TableDensity>(readDensity);

  useEffect(() => {
    document.documentElement.dataset.density = density;
    try {
      localStorage.setItem(STORAGE_KEY, density);
    } catch {
      void 0;
    }
    return () => {
      delete document.documentElement.dataset.density;
    };
  }, [density]);

  const toggle = () => setDensity((current) => (current === "compact" ? "comfortable" : "compact"));

  return { density, setDensity, toggle };
}

export function DensityToggle({ className }: { className?: string }) {
  const { density, toggle } = useDensity();
  const compact = density === "compact";
  const label = compact ? "切换为舒适密度" : "切换为紧凑密度";

  return (
    <button
      type="button"
      onClick={toggle}
      aria-label={label}
      title={label}
      className={cn("btn btn-ghost h-8 w-8 rounded-lg p-0", className)}
    >
      {compact ? <Rows4 size={16} strokeWidth={1.5} /> : <Rows3 size={16} strokeWidth={1.5} />}
    </button>
  );
}
