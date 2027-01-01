import { tr } from "@/i18n";
import { useState } from "react";
import { LogOut } from "lucide-react";
import { useAuth } from "@/auth";
import { ConfirmDialog } from "@/components/ui";
import { desktop } from "@/desktop/bridge";

export function LogoutButton({
  className,
  display = "text",
}: {
  className: string;
  display?: "text" | "icon" | "both";
}) {
  const { logout } = useAuth();
  const [open, setOpen] = useState(false);
  return (
    <>
      <button
        type="button"
        className={className}
        aria-haspopup="dialog"
        aria-label={display === "icon" ? tr("退出登录") : undefined}
        title={display === "icon" ? tr("退出登录") : undefined}
        onClick={event => {
          event.currentTarget.focus({ preventScroll: true });
          setOpen(true);
        }}
      >
        {display !== "text" && <LogOut size={16} strokeWidth={1.5} aria-hidden="true" />}
        {display !== "icon" && tr("退出登录")}
      </button>
      <ConfirmDialog
        open={open}
        icon={LogOut}
        title={tr("退出登录？")}
        message={desktop
          ? tr("退出后将清除本机的个人对话草稿。")
          : tr("此站点的其他标签页也会退出，浏览器中的个人对话草稿将被清除。")}
        confirmLabel={tr("退出登录")}
        onClose={() => setOpen(false)}
        onConfirm={logout}
      />
    </>
  );
}
