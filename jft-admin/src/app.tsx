import { lazy, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { Navigate, Route, Routes, useLocation } from "react-router";
import { useAuth, useMe } from "@/auth/auth";
import { OrgProvider, useOrg } from "@/auth/org";
import { AppLayout } from "@/components/layout/app-layout";
import {
  ErrorBlock,
  LoadingBlock,
  NoAccess,
  SelectOrgNotice,
} from "@/components/states";
import { Button } from "@/components/ui/button";
import { type SectionId, sectionFor } from "@/lib/permissions";
import { LoginPage } from "@/pages/login";

// Each section is its own chunk, loaded when first opened.
const AuditPage = lazy(() =>
  import("@/pages/audit").then((m) => ({ default: m.AuditPage })),
);
const BackupsPage = lazy(() =>
  import("@/pages/backups").then((m) => ({ default: m.BackupsPage })),
);
const DashboardPage = lazy(() =>
  import("@/pages/dashboard").then((m) => ({ default: m.DashboardPage })),
);
const DevicesPage = lazy(() =>
  import("@/pages/devices").then((m) => ({ default: m.DevicesPage })),
);
const MonitoringPage = lazy(() =>
  import("@/pages/monitoring").then((m) => ({ default: m.MonitoringPage })),
);
const NetworkPage = lazy(() =>
  import("@/pages/network").then((m) => ({ default: m.NetworkPage })),
);
const OrganizationsPage = lazy(() =>
  import("@/pages/organizations").then((m) => ({
    default: m.OrganizationsPage,
  })),
);
const PoliciesPage = lazy(() =>
  import("@/pages/policies").then((m) => ({ default: m.PoliciesPage })),
);
const ProfilesPage = lazy(() =>
  import("@/pages/profiles").then((m) => ({ default: m.ProfilesPage })),
);
const QuotasPage = lazy(() =>
  import("@/pages/quotas").then((m) => ({ default: m.QuotasPage })),
);
const RolesPage = lazy(() =>
  import("@/pages/roles").then((m) => ({ default: m.RolesPage })),
);
const SettingsPage = lazy(() =>
  import("@/pages/settings").then((m) => ({ default: m.SettingsPage })),
);
const TasksPage = lazy(() =>
  import("@/pages/tasks").then((m) => ({ default: m.TasksPage })),
);
const UpdatesPage = lazy(() =>
  import("@/pages/updates").then((m) => ({ default: m.UpdatesPage })),
);
const UsersPage = lazy(() =>
  import("@/pages/users").then((m) => ({ default: m.UsersPage })),
);

function RequireAuth({ children }: { children: ReactNode }) {
  const { t } = useTranslation();
  const { hasSession, me, meError, meLoading, logout, endReason } = useAuth();
  const location = useLocation();
  if (!hasSession) {
    // After an explicit sign-out the next person starts on the dashboard;
    // after an expired session the same person returns where they were.
    if (endReason === "signed_out") return <Navigate to="/login" replace />;
    const next = `${location.pathname}${location.search}`;
    return <Navigate to={`/login?next=${encodeURIComponent(next)}`} replace />;
  }
  if (meLoading) {
    return (
      <div className="mx-auto mt-24 max-w-md p-6">
        <LoadingBlock rows={3} />
      </div>
    );
  }
  if (!me) {
    return (
      <div className="mx-auto mt-24 grid max-w-md gap-4 p-6">
        <ErrorBlock error={meError} />
        <Button variant="outline" onClick={() => void logout()}>
          {t("layout.signOut")}
        </Button>
      </div>
    );
  }
  return <OrgProvider>{children}</OrgProvider>;
}

/** Shows a section only to those who may use it, and only with an organization when it needs one. */
function Section({ id, children }: { id: SectionId; children: ReactNode }) {
  const me = useMe();
  const { orgId } = useOrg();
  const section = sectionFor(id);
  if (!section.visible(me)) return <NoAccess />;
  if (section.orgScoped && !orgId) return <SelectOrgNotice />;
  return <>{children}</>;
}

export function App() {
  const { t } = useTranslation();
  return (
    <Routes>
      <Route path="/login" element={<LoginPage />} />
      <Route
        element={
          <RequireAuth>
            <AppLayout />
          </RequireAuth>
        }
      >
        <Route index element={<DashboardPage />} />
        <Route path="organizations" element={<OrganizationsPage />} />
        <Route
          path="users"
          element={
            <Section id="users">
              <UsersPage />
            </Section>
          }
        />
        <Route
          path="roles"
          element={
            <Section id="roles">
              <RolesPage />
            </Section>
          }
        />
        <Route
          path="devices"
          element={
            <Section id="devices">
              <DevicesPage />
            </Section>
          }
        />
        <Route
          path="profiles"
          element={
            <Section id="profiles">
              <ProfilesPage />
            </Section>
          }
        />
        <Route
          path="network"
          element={
            <Section id="network">
              <NetworkPage />
            </Section>
          }
        />
        <Route
          path="policies"
          element={
            <Section id="policies">
              <PoliciesPage />
            </Section>
          }
        />
        <Route
          path="quotas"
          element={
            <Section id="quotas">
              <QuotasPage />
            </Section>
          }
        />
        <Route
          path="tasks"
          element={
            <Section id="tasks">
              <TasksPage />
            </Section>
          }
        />
        <Route
          path="backups"
          element={
            <Section id="backups">
              <BackupsPage />
            </Section>
          }
        />
        <Route
          path="audit"
          element={
            <Section id="audit">
              <AuditPage />
            </Section>
          }
        />
        <Route
          path="monitoring"
          element={
            <Section id="monitoring">
              <MonitoringPage />
            </Section>
          }
        />
        <Route
          path="updates"
          element={
            <Section id="updates">
              <UpdatesPage />
            </Section>
          }
        />
        <Route path="settings" element={<SettingsPage />} />
        <Route
          path="*"
          element={
            <p className="text-muted-foreground">{t("common.notFound")}</p>
          }
        />
      </Route>
    </Routes>
  );
}
