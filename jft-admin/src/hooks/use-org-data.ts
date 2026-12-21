import { useQuery } from "@tanstack/react-query";
import { api, call } from "@/api/client";

/** Built-in roles with their permissions (GET /roles). */
export function useBuiltinRoles() {
  return useQuery({
    queryKey: ["roles", "builtin"],
    queryFn: () => call(api.GET("/api/v1/roles")),
    staleTime: Number.POSITIVE_INFINITY,
  });
}

export function useCustomRoles(orgId: string) {
  return useQuery({
    queryKey: ["roles", "custom", orgId],
    queryFn: () =>
      call(
        api.GET("/api/v1/orgs/{org_id}/roles", {
          params: { path: { org_id: orgId } },
        }),
      ),
  });
}

export function useGroups(orgId: string, enabled = true) {
  return useQuery({
    queryKey: ["groups", orgId],
    queryFn: () =>
      call(
        api.GET("/api/v1/orgs/{org_id}/groups", {
          params: { path: { org_id: orgId } },
        }),
      ),
    enabled,
  });
}

/** Every user of the organization, for pickers and for showing emails by id. */
export function useAllUsers(orgId: string, enabled = true) {
  return useQuery({
    queryKey: ["users", orgId, "all"],
    queryFn: () =>
      call(
        api.GET("/api/v1/orgs/{org_id}/users", {
          params: { path: { org_id: orgId }, query: { per_page: 200 } },
        }),
      ),
    enabled,
  });
}

export function useDevices(orgId: string, includeRevoked = false) {
  return useQuery({
    queryKey: ["devices", orgId, includeRevoked],
    queryFn: () =>
      call(
        api.GET("/api/v1/orgs/{org_id}/devices", {
          params: {
            path: { org_id: orgId },
            query: { include_revoked: includeRevoked },
          },
        }),
      ),
  });
}
