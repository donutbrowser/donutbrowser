import { useQuery } from "@tanstack/react-query";
import {
  createContext,
  type ReactNode,
  useContext,
  useEffect,
  useMemo,
  useState,
} from "react";
import { api, call, type Schemas } from "@/api/client";
import { isSuperAdmin } from "@/lib/permissions";
import { useMe } from "./auth";

const KEY = "jft-admin.org";

interface OrgContextValue {
  /** The organization the org-scoped sections work in; null: none chosen (Super Administrator). */
  orgId: string | null;
  org: Schemas["Organization"] | null;
  /** Organizations the user can pick from. */
  orgs: Schemas["Organization"][];
  canSwitch: boolean;
  setOrgId: (id: string | null) => void;
}

const OrgContext = createContext<OrgContextValue | null>(null);

export function OrgProvider({ children }: { children: ReactNode }) {
  const me = useMe();
  const superAdmin = isSuperAdmin(me);
  const [chosen, setChosen] = useState<string | null>(() =>
    superAdmin ? localStorage.getItem(KEY) : null,
  );
  const orgsQuery = useQuery({
    queryKey: ["orgs", "picker"],
    queryFn: () =>
      call(api.GET("/api/v1/orgs", { params: { query: { per_page: 200 } } })),
  });
  const orgs = orgsQuery.data?.items ?? [];

  // A remembered organization that no longer exists is dropped.
  useEffect(() => {
    if (
      superAdmin &&
      chosen &&
      orgsQuery.data &&
      !orgs.some((o) => o.id === chosen)
    ) {
      setChosen(null);
      localStorage.removeItem(KEY);
    }
  }, [superAdmin, chosen, orgsQuery.data, orgs]);

  const orgId = superAdmin ? chosen : (me.org_id ?? null);
  const value = useMemo<OrgContextValue>(
    () => ({
      orgId,
      org: orgs.find((o) => o.id === orgId) ?? null,
      orgs,
      canSwitch: superAdmin,
      setOrgId: (id) => {
        if (!superAdmin) return;
        if (id) localStorage.setItem(KEY, id);
        else localStorage.removeItem(KEY);
        setChosen(id);
      },
    }),
    [orgId, orgs, superAdmin],
  );
  return <OrgContext.Provider value={value}>{children}</OrgContext.Provider>;
}

export function useOrg(): OrgContextValue {
  const value = useContext(OrgContext);
  if (!value) throw new Error("useOrg outside OrgProvider");
  return value;
}
