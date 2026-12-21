import { AlertTriangle } from "lucide-react";
import { Component, type ErrorInfo, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert";
import { Button } from "@/components/ui/button";

function Fallback({ onReset }: { onReset: () => void }) {
  const { t } = useTranslation();
  return (
    <Alert variant="destructive">
      <AlertTriangle />
      <AlertTitle>{t("errors.renderTitle")}</AlertTitle>
      <AlertDescription>
        <p>{t("errors.renderHint")}</p>
        <Button size="sm" variant="outline" className="mt-2" onClick={onReset}>
          {t("common.retry")}
        </Button>
      </AlertDescription>
    </Alert>
  );
}

/** Keeps a failing section from blanking the whole panel; `resetKey` (the path) clears it. */
export class ErrorBoundary extends Component<
  { children: ReactNode; resetKey: string },
  { failed: boolean; key: string }
> {
  state = { failed: false, key: this.props.resetKey };

  static getDerivedStateFromError() {
    return { failed: true };
  }

  static getDerivedStateFromProps(
    props: { resetKey: string },
    state: { failed: boolean; key: string },
  ) {
    return props.resetKey !== state.key
      ? { failed: false, key: props.resetKey }
      : null;
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error("Section failed to render", error, info.componentStack);
  }

  render() {
    return this.state.failed ? (
      <Fallback onReset={() => this.setState({ failed: false })} />
    ) : (
      this.props.children
    );
  }
}
