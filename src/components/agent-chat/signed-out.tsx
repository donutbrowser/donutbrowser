import { useTranslation } from "react-i18next";
import { FeatureClip } from "@/components/feature-clip";
import { Button } from "@/components/ui/button";

/**
 * The agent page without an account: what the agent does, a recording of it
 * at work, and the sign-in.
 */
export function AgentSignedOut({ onSignIn }: { onSignIn: () => void }) {
  const { t } = useTranslation();
  return (
    <section
      data-testid="agent-setup-signed-out"
      aria-label={t("agent.setup.signedOutTitle")}
      className="@container flex min-h-0 flex-1 flex-col overflow-y-auto"
    >
      <div className="m-auto grid w-full max-w-5xl items-center gap-8 px-4 py-6 @3xl:grid-cols-[minmax(0,2fr)_minmax(0,3fr)] @3xl:gap-12">
        <div className="flex flex-col items-start gap-4">
          <h2 className="text-2xl font-medium tracking-tight text-balance">
            {t("agent.setup.signedOutTitle")}
          </h2>
          <Button
            size="sm"
            className="h-9 rounded-lg"
            data-testid="agent-setup-sign-in"
            onClick={onSignIn}
          >
            {t("agent.setup.signedOutAction")}
          </Button>
        </div>
        <FeatureClip
          id="agent-run"
          className="aspect-[2/1] w-full rounded-xl"
        />
      </div>
    </section>
  );
}
