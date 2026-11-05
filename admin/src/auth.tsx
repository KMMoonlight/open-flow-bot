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
  type ApiError,
} from "@/api";
import type { Me, PairResult, SetupStatus } from "@/types";

interface AuthContextValue {
  token: string | null;
  me: Me | null;
  setup: SetupStatus | null;
  loading: boolean;
  loginWithToken: (token: string) => Promise<void>;
  pairWithCode: (code: string, deviceName: string) => Promise<void>;
  loginWithPassword: (username: string, password: string) => Promise<void>;
  setPassword: (password: string) => Promise<void>;
  logout: () => void;
  refresh: () => Promise<void>;
}

const AuthContext = createContext<AuthContextValue | null>(null);

const UNAUTHORIZED_EVENT = "wency:unauthorized";

export function AuthProvider({ children }: { children: ReactNode }) {
  const [token, setToken] = useState<string | null>(() => storedToken());
  const [me, setMe] = useState<Me | null>(null);
  const [setup, setSetup] = useState<SetupStatus | null>(null);
  const [loading, setLoading] = useState(true);

  const clear = useCallback(() => {
    storeToken(null);
    setToken(null);
    setMe(null);
  }, []);

  useEffect(() => {
    request<SetupStatus>("/v1/setup/status")
      .then(setSetup)
      .catch(() => setSetup(null));
  }, []);

  useEffect(() => {
    const onUnauthorized = () => clear();
    const onStorage = (event: StorageEvent) => {
      if (event.key !== TOKEN_STORAGE_KEY && event.key !== null) return;
      setMe(null);
      setToken(storedToken());
    };
    window.addEventListener(UNAUTHORIZED_EVENT, onUnauthorized);
    window.addEventListener("storage", onStorage);
    return () => {
      window.removeEventListener(UNAUTHORIZED_EVENT, onUnauthorized);
      window.removeEventListener("storage", onStorage);
    };
  }, [clear]);

  useEffect(() => {
    let cancelled = false;
    if (!token) {
      setMe(null);
      setLoading(false);
      return;
    }
    setLoading(true);
    api
      .get<Me>("/v1/me", token)
      .then((value) => {
        if (!cancelled) setMe(value);
      })
      .catch((error: ApiError) => {
        if (cancelled) return;
        if (error.status === 401) clear();
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [token, clear]);

  const loginWithToken = useCallback(async (nextToken: string) => {
    const trimmed = nextToken.trim();
    if (!trimmed) throw new Error("请输入设备 token");
    const profile = await api.get<Me>("/v1/me", trimmed);
    storeToken(trimmed);
    setToken(trimmed);
    setMe(profile);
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
      storeToken(result.token);
      setToken(result.token);
      const profile = await api.get<Me>("/v1/me", result.token);
      setMe(profile);
    },
    [],
  );

  const loginWithPassword = useCallback(
    async (username: string, password: string) => {
      const result = await request<PairResult>("/v1/auth/login", {
        method: "POST",
        body: {
          username: username.trim(),
          password,
          device_name: "Web Console",
        },
      });
      storeToken(result.token);
      setToken(result.token);
      const profile = await api.get<Me>("/v1/me", result.token);
      setMe(profile);
    },
    [],
  );

  const setPassword = useCallback(
    async (password: string) => {
      const result = await request<{ ok: boolean; username: string }>(
        "/v1/auth/password/setup",
        { method: "POST", body: { password } },
      );
      await loginWithPassword(result.username, password);
      setSetup((current) => current ? { ...current, needs_password: false } : current);
    },
    [loginWithPassword],
  );

  const refresh = useCallback(async () => {
    if (!token) return;
    try {
      const profile = await api.get<Me>("/v1/me", token);
      setMe(profile);
    } catch (error) {
      if ((error as ApiError).status === 401) clear();
      throw error;
    }
  }, [token, clear]);

  const value = useMemo(
    () => ({
      token,
      me,
      setup,
      loading,
      loginWithToken,
      pairWithCode,
      loginWithPassword,
      setPassword,
      logout: clear,
      refresh,
    }),
    [
      token,
      me,
      setup,
      loading,
      loginWithToken,
      pairWithCode,
      loginWithPassword,
      setPassword,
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

export function useToken(): string {
  const { token } = useAuth();
  if (!token) throw new Error("No authentication token");
  return token;
}
