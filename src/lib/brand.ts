/** JFT Browser identity for the frontend; mirrors src-tauri/src/branding.rs. */
export const PRODUCT_NAME = "JFT Browser";
export const REPOSITORY_URL = "https://github.com/JFT-git/donutbrowser";
export const DOCS_URL = `${REPOSITORY_URL}/tree/develop/docs`;
export const UPSTREAM_NAME = "Donut Browser";
export const UPSTREAM_URL = "https://github.com/donutbrowser/donutbrowser";

/**
 * Pages that only work against the upstream vendor's cloud (its hosted
 * agent, its account sign-in). JFT Browser does not use that cloud, so they
 * are not offered. The Cookie Bot page is JFT's own local session tester
 * (`session_tests`), not the vendor's cloud profile warming.
 */
export const VENDOR_CLOUD_PAGES: ReadonlySet<string> = new Set([
  "agent",
  "account",
]);
