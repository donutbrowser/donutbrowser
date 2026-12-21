import { useEffect, useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Label } from "@/components/ui/label";
import { RippleButton } from "@/components/ui/ripple";
import { Textarea } from "@/components/ui/textarea";
import { translateBackendError } from "@/lib/backend-errors";
import { sessionTestsApi } from "@/lib/session-tests";
import { showErrorToast, showSuccessToast } from "@/lib/toast-utils";

/** The step types a scenario takes, listed beside the editor. */
const STEP_TYPES = [
  "navigate",
  "click",
  "fill",
  "wait",
  "expect_cookie",
  "expect_no_cookie",
  "expect_element",
  "clear_cookies",
  "restart_browser",
  "logout",
  "assert_logged_in",
  "assert_logged_out",
  "check_isolation",
  "expect_blocked",
] as const;

/** Edit a scenario as JSON. `readOnly` shows a built-in one. */
export function ScenarioEditorDialog({
  json,
  readOnly,
  onClose,
  onSaved,
}: {
  json: string | null;
  readOnly: boolean;
  onClose: () => void;
  onSaved: () => void;
}) {
  const { t } = useTranslation();
  const editorId = useId();
  const [text, setText] = useState(json ?? "");
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    setText(json ?? "");
  }, [json]);

  if (json === null) return null;

  const save = async () => {
    setSaving(true);
    try {
      await sessionTestsApi.saveScenario(text);
      showSuccessToast(t("sessionTests.scenarios.saved"));
      onSaved();
      onClose();
    } catch (error) {
      showErrorToast(translateBackendError(t, error));
    } finally {
      setSaving(false);
    }
  };

  return (
    <Dialog open onOpenChange={(open) => !open && onClose()}>
      <DialogContent className="flex max-h-[85vh] max-w-3xl flex-col">
        <DialogHeader>
          <DialogTitle>
            {readOnly
              ? t("sessionTests.scenarios.viewTitle")
              : t("sessionTests.scenarios.editTitle")}
          </DialogTitle>
          <DialogDescription>
            {t("sessionTests.scenarios.editorHint")}
          </DialogDescription>
        </DialogHeader>
        <div className="flex min-h-0 flex-1 gap-4">
          <div className="flex min-w-0 flex-1 flex-col gap-1.5">
            <Label htmlFor={editorId} className="text-xs font-medium">
              {t("sessionTests.scenarios.json")}
            </Label>
            <Textarea
              id={editorId}
              spellCheck={false}
              readOnly={readOnly}
              className="min-h-[50vh] flex-1 font-mono text-xs"
              value={text}
              onChange={(e) => setText(e.target.value)}
            />
          </div>
          <aside className="hidden w-48 shrink-0 flex-col gap-2 md:flex">
            <span className="text-xs font-medium">
              {t("sessionTests.scenarios.stepTypes")}
            </span>
            <ul className="flex flex-col gap-1">
              {STEP_TYPES.map((type) => (
                <li key={type}>
                  <code className="text-xs text-muted-foreground">{type}</code>
                </li>
              ))}
            </ul>
            <p className="text-xs text-muted-foreground">
              {t("sessionTests.scenarios.placeholdersHint", {
                server: "{{server}}",
                serverAlt: "{{server_alt}}",
                user: "{{test_user}}",
                password: "{{test_password}}",
              })}
            </p>
          </aside>
        </div>
        <DialogFooter>
          <Button variant="outline" size="sm" onClick={onClose}>
            {readOnly ? t("common.buttons.close") : t("common.buttons.cancel")}
          </Button>
          {!readOnly && (
            <RippleButton
              size="sm"
              disabled={saving || !text.trim()}
              onClick={() => void save()}
            >
              {saving ? t("common.buttons.saving") : t("common.buttons.save")}
            </RippleButton>
          )}
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
