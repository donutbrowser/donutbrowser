import { KeyRound, ShieldAlert } from "lucide-react";
import { useState } from "react";
import { useTranslation } from "react-i18next";
import { Navigate, useNavigate, useSearchParams } from "react-router";
import { ApiError } from "@/api/client";
import { useAuth } from "@/auth/auth";
import { Field } from "@/components/field";
import { Footer } from "@/components/layout/app-layout";
import { Alert, AlertDescription } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card";
import { Input } from "@/components/ui/input";
import { useZodForm } from "@/hooks/use-form";
import { describeError } from "@/lib/errors";
import { loginSchema, totpSchema } from "@/lib/schemas";

/** Only paths inside the panel: never an absolute or protocol-relative URL. */
function safeNext(next: string | null): string {
  return next?.startsWith("/") && !next.startsWith("//") ? next : "/";
}

export function LoginPage() {
  const { t } = useTranslation();
  const { hasSession, login, endReason } = useAuth();
  const navigate = useNavigate();
  const [params] = useSearchParams();
  const [step, setStep] = useState<"password" | "totp">("password");
  const [error, setError] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const credentials = useZodForm(loginSchema, { email: "", password: "" });
  const totp = useZodForm(totpSchema, { code: "" });
  const next = safeNext(params.get("next"));

  if (hasSession) return <Navigate to={next} replace />;

  async function attempt(email: string, password: string, code?: string) {
    setPending(true);
    setError(null);
    try {
      await login(email, password, code);
      navigate(next, { replace: true });
    } catch (e) {
      if (e instanceof ApiError && e.code === "totp_required") {
        setStep("totp");
      } else if (e instanceof ApiError && e.code === "invalid_totp") {
        setError(t("errors.codes.invalid_totp"));
        totp.reset({ code: "" });
      } else {
        setError(describeError(t, e));
      }
    } finally {
      setPending(false);
    }
  }

  const notice =
    endReason === "expired" || endReason === "revoked"
      ? t(`auth.${endReason}`)
      : endReason === "signed_out"
        ? t("auth.signedOut")
        : null;

  return (
    <div className="flex min-h-svh flex-col">
      <div className="flex flex-1 items-center justify-center p-4">
        <Card className="w-full max-w-sm">
          <CardHeader>
            <CardTitle className="text-xl">{t("auth.title")}</CardTitle>
            <CardDescription>
              {step === "password" ? t("auth.subtitle") : t("auth.totpHint")}
            </CardDescription>
          </CardHeader>
          <CardContent className="grid gap-4">
            {notice && !error ? (
              <Alert>
                <ShieldAlert />
                <AlertDescription>{notice}</AlertDescription>
              </Alert>
            ) : null}
            {error ? (
              <Alert variant="destructive">
                <ShieldAlert />
                <AlertDescription data-testid="login-error">
                  {error}
                </AlertDescription>
              </Alert>
            ) : null}
            {step === "password" ? (
              <form
                className="grid gap-4"
                noValidate
                onSubmit={credentials.handleSubmit((v) =>
                  attempt(v.email, v.password),
                )}
              >
                <Field
                  label={t("auth.email")}
                  htmlFor="email"
                  error={credentials.errors.email}
                >
                  <Input
                    id="email"
                    type="email"
                    autoComplete="username"
                    autoFocus
                    value={credentials.values.email}
                    onChange={(e) => credentials.set("email", e.target.value)}
                    aria-invalid={Boolean(credentials.errors.email)}
                  />
                </Field>
                <Field
                  label={t("auth.password")}
                  htmlFor="password"
                  error={credentials.errors.password}
                >
                  <Input
                    id="password"
                    type="password"
                    autoComplete="current-password"
                    value={credentials.values.password}
                    onChange={(e) =>
                      credentials.set("password", e.target.value)
                    }
                    aria-invalid={Boolean(credentials.errors.password)}
                  />
                </Field>
                <Button type="submit" disabled={pending}>
                  {t("auth.signIn")}
                </Button>
              </form>
            ) : (
              <form
                className="grid gap-4"
                noValidate
                onSubmit={totp.handleSubmit((v) =>
                  attempt(
                    credentials.values.email.trim(),
                    credentials.values.password,
                    v.code,
                  ),
                )}
              >
                <Field
                  label={t("auth.totpCode")}
                  htmlFor="totp"
                  error={totp.errors.code}
                >
                  <Input
                    id="totp"
                    inputMode="numeric"
                    autoComplete="one-time-code"
                    maxLength={6}
                    autoFocus
                    value={totp.values.code}
                    onChange={(e) => totp.set("code", e.target.value)}
                    aria-invalid={Boolean(totp.errors.code)}
                  />
                </Field>
                <Button type="submit" disabled={pending}>
                  <KeyRound /> {t("auth.verify")}
                </Button>
                <Button
                  type="button"
                  variant="ghost"
                  onClick={() => {
                    setStep("password");
                    setError(null);
                    totp.reset({ code: "" });
                  }}
                >
                  {t("common.back")}
                </Button>
              </form>
            )}
          </CardContent>
        </Card>
      </div>
      <Footer />
    </div>
  );
}
