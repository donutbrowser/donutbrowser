import { useTranslation } from "react-i18next";
import { Badge } from "@/components/ui/badge";
import { PERMISSIONS } from "@/lib/permissions";

export function permissionLabelKey(permission: string): string | null {
  return (PERMISSIONS as readonly string[]).includes(permission)
    ? `permissions.${permission}`
    : null;
}

export function PermissionBadges({
  permissions,
}: {
  permissions: readonly string[];
}) {
  const { t } = useTranslation();
  return (
    <div className="flex max-w-xl flex-wrap gap-1">
      {permissions.map((p) => {
        const key = permissionLabelKey(p);
        return (
          <Badge key={p} variant="outline" title={p}>
            {key ? t(key) : p}
          </Badge>
        );
      })}
    </div>
  );
}
