import { type FormEvent, useCallback, useState } from "react";
import type { z } from "zod";
import { issueMap } from "@/lib/schemas";

/**
 * Controlled form state checked by a Zod schema on submit. Errors are message
 * keys under `validation.` per field path (`assets.0.url`).
 */
export function useZodForm<
  S extends z.ZodType<unknown, Record<string, unknown>>,
>(schema: S, initial: z.input<S>) {
  type Values = z.input<S>;
  const [values, setValues] = useState<Values>(initial);
  const [errors, setErrors] = useState<Record<string, string>>({});

  const set = useCallback(
    <K extends keyof Values>(key: K, value: Values[K]) => {
      setValues((current) => ({ ...current, [key]: value }));
      setErrors((current) => {
        if (!(String(key) in current)) return current;
        const next = { ...current };
        delete next[String(key)];
        return next;
      });
    },
    [],
  );

  const reset = useCallback((next: Values) => {
    setValues(next);
    setErrors({});
  }, []);

  function handleSubmit(
    onValid: (output: z.output<S>) => void | Promise<void>,
  ) {
    return (event?: FormEvent) => {
      event?.preventDefault();
      const result = schema.safeParse(values);
      if (!result.success) {
        setErrors(issueMap(result.error));
        return;
      }
      setErrors({});
      return onValid(result.data);
    };
  }

  return { values, set, setValues, errors, reset, handleSubmit };
}
