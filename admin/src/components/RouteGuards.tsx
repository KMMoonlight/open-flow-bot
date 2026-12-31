import { Link, Navigate, Outlet, useLocation } from "react-router-dom";
import { useAuth } from "@/auth";
import { Button } from "@/components/ui";

export function ProtectedRoute({ admin = false }: { admin?: boolean }) {
  const current=useLocation();
  const { token, loading, me, refresh, logout } = useAuth();
  if (loading) return <div className="grid min-h-dvh place-items-center text-sm text-ink-muted">正在连接…</div>;
  if (!token) return <Navigate to="/login" replace state={admin?null:{next:current.pathname+current.search+current.hash}} />;
  if (!me) return <div className="grid min-h-dvh place-items-center p-5"><div className="space-y-4 text-center">
    <p>服务暂时断开，请重新连接</p>
    <Button onClick={() => void refresh().catch(() => {})}>重新连接</Button>
    <Button onClick={logout}>返回登录</Button>
  </div></div>;
  if (admin && me.user.role !== "admin") return <div className="grid min-h-dvh place-items-center p-5"><div className="max-w-sm space-y-4 text-center">
    <h1 className="text-xl font-semibold">使用管理员账号进入管理后台</h1>
    <p className="text-sm text-ink-muted">你的账号可以使用个人工作空间。</p>
    <a className="btn btn-primary" href="/">进入用户端</a>
    <Button onClick={logout}>切换账号</Button>
  </div></div>;
  return <Outlet key={me.user.id} />;
}

export function NotFoundPage() {
  return <div className="grid min-h-[50vh] place-items-center text-center"><div>
    <h1 className="text-3xl font-semibold">请从首页选择要访问的页面</h1>
    <Link to="/" className="app-link mt-4 inline-block">返回首页</Link>
  </div></div>;
}
