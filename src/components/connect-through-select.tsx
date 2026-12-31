import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { useProxyEvents } from "@/hooks/use-proxy-events";
import { firstHopChoices } from "@/lib/proxy-chain";

/** Radix refuses an empty value, and a proxy id is a UUID. */
const DIRECT = "direct";

/**
 * The saved proxy to connect through before the one that is edited. An empty
 * value connects directly.
 */
export function ConnectThroughSelect({
  id,
  value,
  onChange,
  selfIds,
  disabled,
}: {
  id: string;
  value: string;
  onChange: (value: string) => void;
  /** The proxies that are edited. They cannot connect through themselves. */
  selfIds: readonly string[];
  disabled?: boolean;
}) {
  const { t } = useTranslation();
  const { storedProxies, isLoading } = useProxyEvents();
  const choices = useMemo(
    () => firstHopChoices(storedProxies, selfIds),
    [storedProxies, selfIds],
  );
  // One that is not on this device stays chosen: the proxy does not work then,
  // and a silent change to a direct connection would hide why.
  const isMissing =
    !isLoading && value !== "" && !choices.some((proxy) => proxy.id === value);

  return (
    <Select
      value={value || DIRECT}
      onValueChange={(next) => onChange(next === DIRECT ? "" : next)}
      disabled={disabled}
    >
      <SelectTrigger
        id={id}
        aria-describedby={`${id}-hint`}
        className="max-w-full"
      >
        <SelectValue />
      </SelectTrigger>
      <SelectContent>
        <SelectItem value={DIRECT}>{t("proxies.chain.direct")}</SelectItem>
        {choices.map((proxy) => (
          <SelectItem key={proxy.id} value={proxy.id}>
            {proxy.name}
          </SelectItem>
        ))}
        {isMissing && (
          <SelectItem value={value}>{t("proxies.chain.missing")}</SelectItem>
        )}
      </SelectContent>
    </Select>
  );
}
