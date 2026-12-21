-- Organization policies, enforced by the server (src/routes/policies.rs).
-- No row means the defaults: everything allowed, server session lifetime.

CREATE TABLE org_policies (
  org_id uuid PRIMARY KEY REFERENCES organizations (id) ON DELETE CASCADE,
  -- GET /orgs/{org}/profiles/{id}/export.
  allow_profile_export boolean NOT NULL DEFAULT true,
  -- Members may create API keys.
  allow_api_keys boolean NOT NULL DEFAULT true,
  -- Members may get donut-sync tokens.
  allow_sync boolean NOT NULL DEFAULT true,
  -- Browsers a profile may name; NULL: any.
  allowed_browsers text[],
  -- Lifetime of new sessions of members, in hours; NULL: JFT_SESSION_TTL_SECS.
  max_session_hours integer CHECK (max_session_hours BETWEEN 1 AND 8760),
  updated_by uuid,
  updated_at timestamptz NOT NULL DEFAULT now()
);
