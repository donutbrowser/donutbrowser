import { useId, useState } from "react";
import { useTranslation } from "react-i18next";
import { LuArrowUp } from "react-icons/lu";
import { Button } from "@/components/ui/button";
import { MAX_PROMPT_CHARS } from "@/lib/agent-tasks";
import { cn } from "@/lib/utils";

/** One line to the agent: a word while it works, or more to do after. */
export function TellBar({
  placeholder,
  mode,
  onSend,
  autoFocus = false,
  className,
}: {
  placeholder: string;
  mode: "steer" | "followUp";
  /** Resolves to whether the words went out; else they stay. */
  onSend: (text: string) => Promise<boolean>;
  autoFocus?: boolean;
  className?: string;
}) {
  const { t } = useTranslation();
  const id = useId();
  const [text, setText] = useState("");
  const [sending, setSending] = useState(false);
  const send = async () => {
    const value = text.trim();
    if (!value || sending) return;
    setSending(true);
    if (await onSend(value)) setText("");
    setSending(false);
  };
  return (
    <form
      data-slot="chat-composer"
      data-mode={mode}
      data-variant="dock"
      className={cn(
        "flex shrink-0 items-end gap-1 rounded-2xl bg-foreground/6 p-1.5 focus-within:bg-foreground/9",
        className,
      )}
      onSubmit={(event) => {
        event.preventDefault();
        void send();
      }}
    >
      <label htmlFor={id} className="sr-only">
        {placeholder}
      </label>
      <textarea
        id={id}
        rows={1}
        value={text}
        maxLength={MAX_PROMPT_CHARS}
        placeholder={placeholder}
        // biome-ignore lint/a11y/noAutofocus: a new question follows the answer the person reads
        autoFocus={autoFocus}
        data-slot="chat-input"
        className="field-sizing-content max-h-32 min-h-8 min-w-0 flex-1 resize-none bg-transparent px-2.5 py-1 text-sm leading-6 outline-none placeholder:text-muted-foreground"
        onChange={(event) => {
          setText(event.target.value);
        }}
        onKeyDown={(event) => {
          if (
            event.key === "Enter" &&
            !event.shiftKey &&
            !event.nativeEvent.isComposing
          ) {
            event.preventDefault();
            void send();
          }
        }}
      />
      <Button
        type="submit"
        size="sm"
        variant="soft"
        disabled={!text.trim() || sending}
        aria-busy={sending}
        aria-label={t("agent.chat.send")}
        title={t("agent.chat.send")}
        data-slot="chat-send"
        className="size-8 rounded-xl p-0"
      >
        <LuArrowUp className="size-4" aria-hidden="true" />
      </Button>
    </form>
  );
}
