import type { TFunction } from "i18next";
import { BUILTIN_ROLES } from "@/lib/permissions";

/** `org_owner` → "Владелец организации"; `custom:Name` → "Name". */
export function roleLabel(
  t: TFunction,
  role: string | null | undefined,
): string {
  if (!role) return "—";
  if (role.startsWith("custom:")) return role.slice("custom:".length);
  return (BUILTIN_ROLES as readonly string[]).includes(role)
    ? t(`roles.${role}`)
    : role;
}
