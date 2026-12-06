import { Toaster as Sonner, type ToasterProps } from "sonner";
import { useTheme } from "@/components/theme-provider";
import { TOAST_LAYER } from "@/lib/toast-utils";

const Toaster = ({ ...props }: ToasterProps) => {
  const { theme = "system" } = useTheme();

  return (
    <Sonner
      theme={theme as ToasterProps["theme"]}
      className="group toaster"
      // Toasts of different heights (a download under a waiting create) show
      // whole, one above the other, rather than peeking from behind.
      expand
      style={
        {
          "--normal-bg": "var(--card)",
          "--normal-text": "var(--card-foreground)",
          "--normal-border": "var(--border)",
          zIndex: TOAST_LAYER,
        } as React.CSSProperties
      }
      toastOptions={{
        style: {
          zIndex: TOAST_LAYER,
          pointerEvents: "auto",
          backdropFilter: "saturate(1.2)",
        },
      }}
      {...props}
    />
  );
};

export { Toaster };
