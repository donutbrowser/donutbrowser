import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  createContext,
  type ReactNode,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useState,
} from "react";
import type { SessionEndReason } from "@/api/auth-fetch";
import {
  ApiError,
  api,
  call,
  onSessionEnded,
  type Schemas,
  sessionStore,
} from "@/api/client";
import { SESSION_KEY, sessionFromTokens } from "@/api/session";

export type Me = Schemas["Me"];

interface AuthContextValue {
  /** A session is stored (it may still turn out to be expired). */
  hasSession: boolean;
  me: Me | null;
  meError: unknown;
  meLoading: boolean;
  /** Why the last session ended, until the next sign-in. */
  endReason: SessionEndReason | "signed_out" | null;
  /** Signs in; throws an ApiError (`totp_required`, `invalid_totp`, ...). */
  login: (email: string, password: string, totpCode?: string) => Promise<void>;
  logout: () => Promise<void>;
}

const AuthContext = createContext<AuthContextValue | null>(null);

export function AuthProvider({ children }: { children: ReactNode }) {
  const queryClient = useQueryClient();
  const [hasSession, setHasSession] = useState(
    () => sessionStore.get() !== null,
  );
  const [endReason, setEndReason] =
    useState<AuthContextValue["endReason"]>(null);

  const meQuery = useQuery({
    queryKey: ["me"],
    queryFn: () => call(api.GET("/api/v1/auth/me")),
    enabled: hasSession,
    retry: false,
    staleTime: 60_000,
  });

  const signedOut = useCallback(
    (reason: AuthContextValue["endReason"]) => {
      setHasSession(false);
      setEndReason(reason);
      queryClient.clear();
    },
    [queryClient],
  );

  useEffect(() => onSessionEnded((reason) => signedOut(reason)), [signedOut]);

  // Another tab signed in or out.
  useEffect(() => {
    const onStorage = (event: StorageEvent) => {
      if (event.key !== SESSION_KEY) return;
      if (event.newValue === null) signedOut("signed_out");
      else if (!hasSession) {
        setHasSession(true);
        setEndReason(null);
      }
    };
    window.addEventListener("storage", onStorage);
    return () => window.removeEventListener("storage", onStorage);
  }, [hasSession, signedOut]);

  const login = useCallback(
    async (email: string, password: string, totpCode?: string) => {
      const { data, error, response } = await api.POST("/api/v1/auth/login", {
        body: { email, password, totp_code: totpCode ?? null, device_id: null },
      });
      if (!response.ok || !data) {
        const envelope = error as {
          error?: { code?: string; message?: string; request_id?: string };
        };
        throw new ApiError(
          response.status,
          envelope?.error?.code ?? `http_${response.status}`,
          envelope?.error?.message ?? response.statusText,
          envelope?.error?.request_id ?? null,
          undefined,
        );
      }
      sessionStore.set(sessionFromTokens(data, Date.now()));
      queryClient.clear();
      setEndReason(null);
      setHasSession(true);
    },
    [queryClient],
  );

  const logout = useCallback(async () => {
    try {
      await api.POST("/api/v1/auth/logout");
    } catch {
      // The local session goes away even when the server cannot be reached.
    }
    sessionStore.clear();
    signedOut("signed_out");
  }, [signedOut]);

  const value = useMemo<AuthContextValue>(
    () => ({
      hasSession,
      me: hasSession ? (meQuery.data ?? null) : null,
      meError: meQuery.error,
      meLoading: hasSession && meQuery.isPending,
      endReason,
      login,
      logout,
    }),
    [
      hasSession,
      meQuery.data,
      meQuery.error,
      meQuery.isPending,
      endReason,
      login,
      logout,
    ],
  );
  return <AuthContext.Provider value={value}>{children}</AuthContext.Provider>;
}

export function useAuth(): AuthContextValue {
  const value = useContext(AuthContext);
  if (!value) throw new Error("useAuth outside AuthProvider");
  return value;
}

/** The signed-in user; only inside the protected layout. */
export function useMe(): Me {
  const { me } = useAuth();
  if (!me) throw new Error("useMe without a signed-in user");
  return me;
}
