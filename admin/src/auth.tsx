import { tr } from "@/i18n";
import { PRODUCT_NAME } from "@/brand";
import { desktop } from "@/desktop/bridge";
import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
  type ReactNode,
} from "react";
import {
  api,
  request,
  storeToken,
  storedToken,
  TOKEN_STORAGE_KEY,
} from "@/api";
import type { Me, PairResult, Settings } from "@/types";
import { clearPrivateDrafts } from "./workspace/drafts";

interface AuthContextValue {
  token: string | null;
  me: Me | null;
  loading: boolean;
  loginWithToken: (token: string) => Promise<void>;
  pairWithCode: (code: string, deviceName: string) => Promise<void>;
  loginWithPassword: (username: string, password: string) => Promise<void>;
  setPassword: (password: string) => Promise<void>;
  saveAvatar: (avatar: string) => Promise<void>;
  logout: () => void;
  refresh: () => Promise<void>;
}

const AuthContext = createContext<AuthContextValue | null>(null);

const UNAUTHORIZED_EVENT = "wency:unauthorized";

function storedSession() {
  const token = storedToken();
  return { token, me: null as Me | null, loading: Boolean(token) };
}

export function AuthProvider({ children }: { children: ReactNode }) {
  const [{ token, me, loading }, setSession] = useState(storedSession);

  const clear = useCallback(() => {
    clearPrivateDrafts();
    storeToken(null);
    setSession({ token: null, me: null, loading: false });
  }, []);

  useEffect(() => {
    const onStorage = (event: StorageEvent) => {
      if (event.key !== TOKEN_STORAGE_KEY && event.key !== null) return;
      clearPrivateDrafts(false);
      const next = storedSession();
      setSession((current) => current.token === next.token ? current : next);
    };
    window.addEventListener(UNAUTHORIZED_EVENT, clear);
    window.addEventListener("storage", onStorage);
    return () => {
      window.removeEventListener(UNAUTHORIZED_EVENT, clear);
      window.removeEventListener("storage", onStorage);
    };
  }, [clear]);

  useEffect(() => {
    if (!token || !loading) return;
    const controller = new AbortController();
    const finish = (profile: Me | null) => {
      if (controller.signal.aborted) return;
      setSession((current) => current.token === token
        ? { token, me: profile, loading: false } : current);
    };
    request<Me>("/v1/me", { token, signal: controller.signal })
      .then(finish, () => finish(null));
    return () => controller.abort();
  }, [token, loading]);

  const loginWithToken = useCallback(async (nextToken: string) => {
    const trimmed = nextToken.trim();
    if (!trimmed) throw new Error(tr("请输入设备 token"));
    const profile = await api.get<Me>("/v1/me", trimmed);
    if (storedToken() && storedToken() !== trimmed) clearPrivateDrafts();
    storeToken(trimmed);
    setSession({ token: trimmed, me: profile, loading: false });
  }, []);

  const pairWithCode = useCallback(
    async (code: string, deviceName: string) => {
      const result = await request<PairResult>("/v1/pair", {
        method: "POST",
        body: {
          code: code.trim(),
          device_name: deviceName.trim() || "Admin Console",
          platform: "web",
        },
      });
      await loginWithToken(result.token);
    },
    [loginWithToken],
  );

  const loginWithPassword = useCallback(
    async (username: string, password: string) => {
      const result = await request<PairResult>("/v1/auth/login", {
        method: "POST",
        body: {
          username: username.trim(),
          password,
          device_name: desktop ? `${PRODUCT_NAME} Desktop · macOS` : "Web Console",
        },
      });
      await loginWithToken(result.token);
    },
    [loginWithToken],
  );

  const setPassword = useCallback(
    async (password: string) => {
      const result = await request<{ ok: boolean; username: string }>(
        "/v1/auth/password/setup",
        { method: "POST", body: { password } },
      );
      await loginWithPassword(result.username, password);
    },
    [loginWithPassword],
  );

  const saveAvatar = useCallback(async (avatar: string) => {
    if (!token) throw Error(tr("请重新登录"));
    const saved = await api.put<Settings>("/v1/settings", token, { values: { user_avatar: avatar } });
    const value = saved.user_avatar;
    if (avatar.startsWith("data:") ? !value?.startsWith("photo:") : value !== avatar) {
      throw Error(tr("头像还未更新，请重新保存"));
    }
    setSession(current => current.token === token && current.me
      ? { ...current, me: { ...current.me, user: { ...current.me.user, avatar: value } } }
      : current);
  }, [token]);

  const refresh = useCallback(async () => {
    if (!token) return;
    const profile = await api.get<Me>("/v1/me", token);
    setSession((current) => current.token === token ? { ...current, me: profile } : current);
  }, [token]);

  const value = useMemo(
    () => ({
      token,
      me,
      loading,
      loginWithToken,
      pairWithCode,
      loginWithPassword,
      setPassword,
      saveAvatar,
      logout: clear,
      refresh,
    }),
    [
      token,
      me,
      loading,
      loginWithToken,
      pairWithCode,
      loginWithPassword,
      setPassword,
      saveAvatar,
      clear,
      refresh,
    ],
  );

  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}

export function useAuth(): AuthContextValue {
  const context = useContext(AuthContext);
  if (!context) throw new Error("useAuth must be used inside AuthProvider");
  return context;
}
