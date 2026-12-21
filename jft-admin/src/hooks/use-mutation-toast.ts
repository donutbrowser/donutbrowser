import {
  type QueryKey,
  useMutation,
  useQueryClient,
} from "@tanstack/react-query";
import { useTranslation } from "react-i18next";
import { toast } from "sonner";
import { describeError, requestIdOf } from "@/lib/errors";

/**
 * A mutation that reports its outcome as a toast and refreshes the queries it
 * changed. Errors show the server's request id for support.
 */
export function useApiMutation<TVariables, TData>({
  mutationFn,
  success,
  invalidate = [],
  onSuccess,
}: {
  mutationFn: (variables: TVariables) => Promise<TData>;
  success?: string | ((data: TData) => string);
  invalidate?: QueryKey[];
  onSuccess?: (data: TData, variables: TVariables) => void;
}) {
  const { t } = useTranslation();
  const queryClient = useQueryClient();
  return useMutation({
    mutationFn,
    onSuccess: async (data, variables) => {
      await Promise.all(
        invalidate.map((queryKey) =>
          queryClient.invalidateQueries({ queryKey }),
        ),
      );
      if (success)
        toast.success(typeof success === "function" ? success(data) : success);
      onSuccess?.(data, variables);
    },
    onError: (error) => {
      const requestId = requestIdOf(error);
      toast.error(describeError(t, error), {
        description: requestId
          ? `${t("errors.requestId")}: ${requestId}`
          : undefined,
      });
    },
  });
}
