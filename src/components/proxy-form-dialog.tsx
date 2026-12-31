import { invoke } from "@tauri-apps/api/core";
import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { ConnectThroughSelect } from "@/components/connect-through-select";
import { LoadingButton } from "@/components/loading-button";
import {
  Dialog,
  DialogContent,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import { Label } from "@/components/ui/label";
import {
  Select,
  SelectContent,
  SelectGroup,
  SelectItem,
  SelectLabel,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Textarea } from "@/components/ui/textarea";
import { translateBackendError } from "@/lib/backend-errors";
import { clearCreateDraft, useCreateDraft } from "@/lib/create-drafts";
import { looksLikeRotationUrl } from "@/lib/proxy-rotation";
import {
  isFirstHopEncrypted,
  isXrayProxyType,
  pickParsedProxy,
} from "@/lib/proxy-string";
import { canonicalProxyType } from "@/lib/proxy-type";
import type { ProxyParseResult, StoredProxy } from "@/types";
import { RippleButton } from "./ui/ripple";

interface ProxyFormData {
  name: string;
  proxy_type: string;
  host: string;
  port: number;
  username: string;
  password: string;
  vless_uri: string;
  rotation_url: string;
  /** The id of the saved proxy to connect through; empty connects directly. */
  via_proxy_id: string;
}

interface ProxyFormDialogProps {
  isOpen: boolean;
  onClose: () => void;
  editingProxy?: StoredProxy | null;
}

const DEFAULT_FORM: ProxyFormData = {
  name: "",
  proxy_type: "http",
  host: "",
  port: 8080,
  username: "",
  password: "",
  vless_uri: "",
  rotation_url: "",
  via_proxy_id: "",
};

const NO_IDS: readonly string[] = [];

/**
 * The type list, split by what the hop from this machine to the proxy actually
 * does on the wire rather than presented as one flat menu.
 *
 * A flat list rendered `HTTPS` next to `HTTP` and let it read as "the encrypted
 * one", which is not what Donut dials: `https` is a provider label on a
 * plaintext CONNECT endpoint. The stored value is untouched, it is the URL
 * scheme the Rust worker matches on, only the grouping and the label change.
 *
 * Shadowsocks has a heading of its own rather than sitting under the encrypted
 * one. Its hop is only as encrypted as its cipher, and the cipher is empty the
 * instant the type is picked, so "First hop encrypted" promised something the
 * note directly below the Select then denied, both readable in one glance. A
 * heading that says the cipher decides is the true one, and it stays true for
 * the `none` cipher that the encrypted heading never covered either.
 *
 * The Xray types get one for the same reason: their share link picks TLS,
 * REALITY or nothing at all, and until the backend accepts a link the note
 * below says the link decides. Hysteria2 always runs over QUIC, but under the
 * encrypted heading it met that same note, so it sits here with the others.
 */
const ALWAYS_ENCRYPTED_FIRST_HOP_TYPES = ["httpstls"] as const;
const LINK_DEPENDENT_FIRST_HOP_TYPES = [
  "vless",
  "vmess",
  "trojan",
  "hysteria2",
] as const;
const CIPHER_DEPENDENT_FIRST_HOP_TYPES = ["ss"] as const;
const PLAINTEXT_FIRST_HOP_TYPES = [
  "http",
  "https",
  "socks4",
  "socks5",
] as const;

const TYPE_GROUPS = [
  {
    labelKey: "proxies.form.firstHopGroupEncrypted",
    types: ALWAYS_ENCRYPTED_FIRST_HOP_TYPES,
  },
  {
    labelKey: "proxies.form.firstHopGroupLink",
    types: LINK_DEPENDENT_FIRST_HOP_TYPES,
  },
  {
    labelKey: "proxies.form.firstHopGroupCipher",
    types: CIPHER_DEPENDENT_FIRST_HOP_TYPES,
  },
  {
    labelKey: "proxies.form.firstHopGroupPlaintext",
    types: PLAINTEXT_FIRST_HOP_TYPES,
  },
] as const;

/** What `validate_vless_uri` reads out of a share link Donut can use. */
interface ShareLinkSummary {
  proxy_type: string;
  host: string;
  port: number;
}

/** The backend's answer for one exact link. */
interface ShareLinkValidation {
  link: string;
  summary: ShareLinkSummary | null;
  error: string | null;
}

function formFromProxy(proxy: StoredProxy): ProxyFormData {
  return {
    name: proxy.name,
    proxy_type: proxy.proxy_settings.proxy_type,
    host: proxy.proxy_settings.host,
    port: proxy.proxy_settings.port,
    username: proxy.proxy_settings.username ?? "",
    password: proxy.proxy_settings.password ?? "",
    vless_uri: proxy.proxy_settings.vless_uri ?? "",
    rotation_url: proxy.rotation_url ?? "",
    via_proxy_id: proxy.via_proxy_id ?? "",
  };
}

export function ProxyFormDialog({
  isOpen,
  onClose,
  editingProxy,
}: ProxyFormDialogProps) {
  const { t } = useTranslation();
  const [busy, setBusy] = useState(false);
  const handleClose = useCallback(() => {
    if (!busy) onClose();
  }, [busy, onClose]);

  return (
    <Dialog open={isOpen} onOpenChange={handleClose}>
      <DialogContent className="max-w-md">
        <DialogHeader>
          <DialogTitle>
            {editingProxy ? t("proxies.edit") : t("proxies.add")}
          </DialogTitle>
        </DialogHeader>
        <ProxyForm
          editingProxy={editingProxy}
          onDone={onClose}
          onCancel={handleClose}
          onBusyChange={setBusy}
        />
      </DialogContent>
    </Dialog>
  );
}

/**
 * The proxy fields and their footer, without a dialog: the proxy dialog and
 * the New surface both show it. A new proxy's input is the session's draft.
 */
export function ProxyForm({
  editingProxy,
  onDone,
  onCancel,
  onBusyChange,
}: {
  editingProxy?: StoredProxy | null;
  onDone: () => void;
  onCancel: () => void;
  onBusyChange?: (busy: boolean) => void;
}) {
  const { t } = useTranslation();
  const [isSubmitting, setIsSubmitting] = useState(false);
  const [form, setForm] = useCreateDraft<ProxyFormData>(
    editingProxy ? null : "proxy",
    editingProxy ? formFromProxy(editingProxy) : DEFAULT_FORM,
  );
  useEffect(() => {
    onBusyChange?.(isSubmitting);
  }, [isSubmitting, onBusyChange]);
  // A share link is read by the Rust parser alone: VMess hides its server in
  // base64, and whether Donut can use a transport or a security layer is the
  // parser's call. Ask it (below) and show the specific reason while the user
  // is still editing rather than after they save. The answer is kept with the
  // link it is for, so an answer for an older link never counts. Declared here
  // because `handleSubmit` guards on it.
  const [validation, setValidation] = useState<ShareLinkValidation | null>(
    null,
  );
  const trimmedLink = form.vless_uri.trim();
  // A link left in the form after switching to, say, HTTP is not this proxy.
  const isCurrentValidation =
    isXrayProxyType(form.proxy_type) && validation?.link === trimmedLink;
  const linkSummary = isCurrentValidation ? validation.summary : null;
  const linkError = isCurrentValidation ? validation.error : null;

  const handleSubmit = useCallback(async () => {
    if (!form.name.trim()) {
      toast.error(t("proxies.form.nameRequired"));
      return;
    }

    const canonicalType = canonicalProxyType(form.proxy_type);
    const isXray = isXrayProxyType(canonicalType);

    if (isXray && !form.vless_uri.trim()) {
      toast.error(t("proxies.form.vlessUriRequired"));
      return;
    }

    if (isXray && linkError) {
      toast.error(linkError);
      return;
    }

    if (isXray && !linkSummary) {
      toast.error(t("proxies.form.vlessUriInvalid"));
      return;
    }

    if (!isXray && (!form.host.trim() || !form.port)) {
      toast.error(t("proxies.form.hostPortRequired"));
      return;
    }

    if (
      canonicalType === "ss" &&
      (!form.username.trim() || !form.password.trim())
    ) {
      toast.error(t("proxies.form.ssCipherRequired"));
      return;
    }

    const rotationUrl = form.rotation_url.trim();
    if (rotationUrl && !looksLikeRotationUrl(rotationUrl)) {
      toast.error(t("backendErrors.proxyRotationUrlInvalid"));
      return;
    }

    setIsSubmitting(true);
    try {
      const payload = {
        name: form.name.trim(),
        proxySettings: {
          proxy_type: linkSummary?.proxy_type ?? form.proxy_type,
          host: linkSummary?.host ?? form.host.trim(),
          port: linkSummary?.port ?? form.port,
          username: isXray ? undefined : form.username.trim() || undefined,
          password: isXray ? undefined : form.password.trim() || undefined,
          vless_uri: isXray ? form.vless_uri.trim() : undefined,
        },
        viaProxyId: isXray ? "" : form.via_proxy_id,
      };

      if (editingProxy) {
        await invoke("update_stored_proxy", {
          proxyId: editingProxy.id,
          ...payload,
        });
        if (rotationUrl !== (editingProxy.rotation_url ?? "")) {
          await invoke("set_proxy_rotation_url", {
            proxyId: editingProxy.id,
            rotationUrl: rotationUrl || null,
          });
        }
        toast.success(t("toasts.success.proxyUpdated"));
      } else {
        const created = await invoke<StoredProxy>(
          "create_stored_proxy",
          payload,
        );
        if (rotationUrl) {
          await invoke("set_proxy_rotation_url", {
            proxyId: created.id,
            rotationUrl,
          });
        }
        toast.success(t("toasts.success.proxyCreated"));
        clearCreateDraft("proxy");
      }

      onDone();
    } catch (error) {
      console.error("Failed to save proxy:", error);
      toast.error(
        t("proxies.form.saveFailed", {
          error: translateBackendError(t, error),
        }),
      );
    } finally {
      setIsSubmitting(false);
    }
  }, [editingProxy, form, onDone, t, linkError, linkSummary]);

  const handleClose = onCancel;
  const selfIds = useMemo(
    () => (editingProxy ? [editingProxy.id] : NO_IDS),
    [editingProxy],
  );

  // Proxies are copied around as one string — `socks5://user:pass@host:1080`,
  // `host:1080:user:pass`, and a dozen variants of both — so a paste into any
  // one field is almost never meant for that field alone. Hand the clipboard to
  // the same Rust parser the import dialog uses and spread the result across
  // the form. The default paste is left alone until the answer comes back, so a
  // string that isn't a proxy (a hostname, a port) lands where it was dropped.
  const handleProxyPaste = useCallback(
    (event: React.ClipboardEvent<HTMLInputElement | HTMLTextAreaElement>) => {
      const content = event.clipboardData.getData("text").trim();
      if (!content) {
        return;
      }

      // Captured before the browser applies the paste, so a proxy string
      // dropped into the empty name field names the proxy after its endpoint
      // instead of keeping the raw line.
      const nameBeforePaste = form.name.trim();

      void invoke<ProxyParseResult[]>("parse_txt_proxies", { content })
        .then((results) => {
          const parsed = pickParsedProxy(results);
          if (!parsed) {
            return;
          }
          setForm((previous) => ({
            ...previous,
            name: nameBeforePaste || `${parsed.host}:${parsed.port}`,
            proxy_type: parsed.proxy_type,
            host: parsed.host,
            port: parsed.port,
            username: parsed.username ?? "",
            password: parsed.password ?? "",
            vless_uri: parsed.vless_uri ?? "",
          }));
        })
        .catch((error: unknown) => {
          console.error("Failed to parse pasted proxy:", error);
        });
    },
    [form.name, setForm],
  );

  // The stored spelling is not the UI's to assume: a Shadowsocks proxy created
  // through the REST API arrives as `shadowsocks`, and every branch that asked
  // `=== "ss"` skipped it. Derive the type once and compare against that.
  const canonicalType = canonicalProxyType(form.proxy_type);
  const isXray = isXrayProxyType(canonicalType);
  const isShadowsocks = canonicalType === "ss";
  // The cipher decides for Shadowsocks, and this form keeps it in `username`.
  // Asked with `canonicalType`, not the raw stored spelling, so the answer
  // cannot disagree with the field labels two lines below: a REST-stored
  // `"ss "` was trimmed for the labels and not for this, and the form called a
  // proxy with a real cipher unencrypted while calling its field "Cipher".
  // A share link only counts once the backend has accepted it, so a link it
  // refuses is never called encrypted.
  const firstHopEncrypted = isFirstHopEncrypted(
    canonicalType,
    form.username,
    linkSummary ? form.vless_uri : "",
  );
  // Shadowsocks is the one type whose hop is only as encrypted as its cipher,
  // and the cipher is empty until the user fills it in. Saying "not encrypted"
  // there states as settled something nobody has chosen yet, right under a
  // heading about encryption. Nothing downstream reads this: `firstHopEncrypted`
  // stays false, so every guard still fails closed on an empty cipher.
  const cipherUndecided = isShadowsocks && form.username.trim().length === 0;
  // The same holds for a share link that is not there yet, or that Donut
  // cannot use: nothing has decided the hop, so the note says the link will.
  const linkUndecided = isXray && !linkSummary;
  // What a filled field on a plaintext hop actually exposes, which is not the
  // same thing for every protocol: for the credentialed types it is the
  // username and password (see the payload built in handleSubmit), and for
  // Shadowsocks, whose password never touches the wire and whose field here is
  // the cipher, it is the destination and the payload. Same condition, two
  // different truths, so the panel below picks its sentence from the type.
  const showPlaintextExposure =
    !isXray && !firstHopEncrypted && form.username.trim().length > 0;
  // Radix matches an item by its value, so the item standing for this proxy
  // carries the proxy's own spelling. Without it a stored `shadowsocks` left
  // the trigger on its placeholder, and picking the visible Shadowsocks entry
  // to clear that silently retyped the proxy to `ss`.
  const typeItemValue = (type: string) =>
    type === canonicalType ? form.proxy_type : type;

  // Nothing is set here synchronously. Clearing the answer on every keystroke
  // made the textarea lose about one typed character in 50; the answer is
  // matched to its link above instead.
  useEffect(() => {
    if (!isXray || trimmedLink.length === 0) {
      return;
    }
    let cancelled = false;
    const timer = window.setTimeout(() => {
      void invoke<ShareLinkSummary>("validate_vless_uri", { uri: trimmedLink })
        .then((summary) => {
          if (cancelled) return;
          setValidation({ link: trimmedLink, summary, error: null });
        })
        .catch((error: unknown) => {
          if (cancelled) return;
          setValidation({
            link: trimmedLink,
            summary: null,
            error: translateBackendError(t, error),
          });
        });
    }, 300);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [isXray, trimmedLink, t]);

  // The link names its protocol, and the backend stores the proxy under it, so
  // the type shown follows an accepted link: a VMess link pasted under VLESS
  // shows as VMess, and picking another Xray type keeps the link's own.
  const linkProxyType = linkSummary?.proxy_type;
  useEffect(() => {
    if (linkProxyType && linkProxyType !== canonicalType) {
      setForm((previous) => ({ ...previous, proxy_type: linkProxyType }));
    }
  }, [linkProxyType, canonicalType, setForm]);

  const hasInvalidLink = isXray && linkError !== null;
  const isFormValid =
    form.name.trim() &&
    (isXray
      ? linkSummary !== null
      : form.host.trim() &&
        form.port > 0 &&
        form.port <= 65535 &&
        (!isShadowsocks || (form.username.trim() && form.password.trim())));

  return (
    <>
      <div className="@container grid gap-4 py-4">
        <div className="grid gap-2">
          <Label htmlFor="proxy-name">{t("proxies.form.name")}</Label>
          <Input
            id="proxy-name"
            value={form.name}
            onChange={(e) => {
              setForm({ ...form, name: e.target.value });
            }}
            onPaste={handleProxyPaste}
            placeholder={t("proxies.form.namePlaceholder")}
            disabled={isSubmitting}
          />
        </div>

        <div className="grid gap-2">
          <Label htmlFor="proxy-type">{t("proxies.form.type")}</Label>
          <Select
            value={form.proxy_type}
            onValueChange={(value) => {
              setForm({ ...form, proxy_type: value });
            }}
            disabled={isSubmitting}
          >
            <SelectTrigger
              id="proxy-type"
              aria-describedby={
                canonicalType === "httpstls"
                  ? "proxy-type-first-hop proxy-type-tls-hint"
                  : "proxy-type-first-hop"
              }
            >
              <SelectValue placeholder={t("proxies.form.selectType")} />
            </SelectTrigger>
            <SelectContent>
              {TYPE_GROUPS.map((group) => (
                <SelectGroup key={group.labelKey}>
                  <SelectLabel>{t(group.labelKey)}</SelectLabel>
                  {group.types.map((type) => (
                    <SelectItem key={type} value={typeItemValue(type)}>
                      {t(`proxies.types.${type}`)}
                    </SelectItem>
                  ))}
                </SelectGroup>
              ))}
            </SelectContent>
          </Select>
          <p
            id="proxy-type-first-hop"
            className="text-xs text-muted-foreground"
          >
            {firstHopEncrypted
              ? t("proxies.form.firstHopEncryptedNote")
              : cipherUndecided
                ? t("proxies.form.firstHopCipherNote")
                : linkUndecided
                  ? t("proxies.form.firstHopLinkNote")
                  : t("proxies.form.firstHopPlaintextNote")}
          </p>
          {canonicalType === "httpstls" && (
            <p
              id="proxy-type-tls-hint"
              className="text-xs text-muted-foreground"
            >
              {t("proxies.form.httpsTlsHint")}
            </p>
          )}
        </div>

        {isXray ? (
          <div className="grid gap-2">
            <Label htmlFor="proxy-vless-uri">
              {t("proxies.form.vlessUri")}
            </Label>
            <Textarea
              id="proxy-vless-uri"
              value={form.vless_uri}
              onChange={(e) => {
                setForm({ ...form, vless_uri: e.target.value });
              }}
              onPaste={handleProxyPaste}
              placeholder={t("proxies.form.vlessUriPlaceholder", {
                scheme: canonicalType,
              })}
              disabled={isSubmitting}
              aria-invalid={hasInvalidLink}
              aria-describedby="proxy-vless-uri-help"
              autoCapitalize="none"
              autoComplete="off"
              spellCheck={false}
              className="min-h-24 resize-y font-mono text-xs leading-relaxed"
            />
            <p
              id="proxy-vless-uri-help"
              className={
                hasInvalidLink
                  ? "text-xs text-destructive-text"
                  : "text-xs text-muted-foreground"
              }
              role={hasInvalidLink ? "alert" : undefined}
            >
              {linkError ?? t("proxies.form.vlessUriHint")}
            </p>
          </div>
        ) : (
          <>
            <div className="grid grid-cols-2 gap-4">
              <div className="grid gap-2">
                <Label htmlFor="proxy-host">{t("proxies.form.host")}</Label>
                <Input
                  id="proxy-host"
                  value={form.host}
                  onChange={(e) => {
                    setForm({ ...form, host: e.target.value });
                  }}
                  onPaste={handleProxyPaste}
                  placeholder={t("proxies.form.hostPlaceholder")}
                  disabled={isSubmitting}
                />
              </div>

              <div className="grid gap-2">
                <Label htmlFor="proxy-port">{t("proxies.form.port")}</Label>
                <Input
                  id="proxy-port"
                  type="number"
                  value={form.port}
                  onChange={(e) => {
                    setForm({
                      ...form,
                      port: Number.parseInt(e.target.value, 10) || 0,
                    });
                  }}
                  onPaste={handleProxyPaste}
                  placeholder={t("proxies.form.portPlaceholder")}
                  min="1"
                  max="65535"
                  disabled={isSubmitting}
                />
              </div>
            </div>

            <div className="grid grid-cols-1 gap-4 @sm:grid-cols-2">
              <div className="grid gap-2">
                <Label htmlFor="proxy-username">
                  {isShadowsocks
                    ? t("proxies.form.cipher")
                    : t("proxies.form.username")}
                </Label>
                <Input
                  id="proxy-username"
                  value={form.username}
                  onChange={(e) => {
                    setForm({ ...form, username: e.target.value });
                  }}
                  placeholder={
                    isShadowsocks
                      ? t("proxies.form.cipherPlaceholder")
                      : t("proxies.form.usernamePlaceholder")
                  }
                  disabled={isSubmitting}
                />
              </div>

              <div className="grid gap-2">
                <Label htmlFor="proxy-password">
                  {t("proxies.form.password")}
                </Label>
                <Input
                  id="proxy-password"
                  type="password"
                  value={form.password}
                  onChange={(e) => {
                    setForm({ ...form, password: e.target.value });
                  }}
                  placeholder={t("proxies.form.passwordPlaceholder")}
                  disabled={isSubmitting}
                />
              </div>
            </div>

            {showPlaintextExposure && (
              <div
                role="note"
                className="space-y-1 rounded-lg bg-warning/10 p-3"
              >
                <p className="text-sm font-medium text-warning-text">
                  {isShadowsocks
                    ? t("proxies.form.nullCipherHeading")
                    : t("proxies.form.credentialsInClearHeading")}
                </p>
                <p className="text-xs text-muted-foreground">
                  {isShadowsocks
                    ? t("proxies.form.nullCipherBody")
                    : t("proxies.form.credentialsInClearBody")}
                </p>
              </div>
            )}
          </>
        )}

        {!isXray && (
          <div className="grid gap-2">
            <Label htmlFor="proxy-connect-through">
              {t("proxies.chain.label")}
            </Label>
            <ConnectThroughSelect
              id="proxy-connect-through"
              value={form.via_proxy_id}
              onChange={(value) => {
                setForm({ ...form, via_proxy_id: value });
              }}
              selfIds={selfIds}
              disabled={isSubmitting}
            />
            <p
              id="proxy-connect-through-hint"
              className="text-xs text-muted-foreground"
            >
              {t("proxies.chain.hint")}
            </p>
          </div>
        )}

        <div className="grid gap-2">
          <Label htmlFor="proxy-rotation-url">
            {t("proxies.rotation.label")}
          </Label>
          <Input
            id="proxy-rotation-url"
            value={form.rotation_url}
            onChange={(e) => {
              setForm({ ...form, rotation_url: e.target.value });
            }}
            placeholder={t("proxies.rotation.placeholder")}
            spellCheck={false}
            autoComplete="off"
            disabled={isSubmitting}
          />
          <p className="text-xs text-muted-foreground">
            {t("proxies.rotation.hint")}
          </p>
        </div>
      </div>

      <DialogFooter>
        <RippleButton
          variant="outline"
          onClick={handleClose}
          disabled={isSubmitting}
        >
          {t("common.buttons.cancel")}
        </RippleButton>
        <LoadingButton
          isLoading={isSubmitting}
          onClick={handleSubmit}
          disabled={!isFormValid}
        >
          {editingProxy ? t("proxies.edit") : t("proxies.add")}
        </LoadingButton>
      </DialogFooter>
    </>
  );
}
