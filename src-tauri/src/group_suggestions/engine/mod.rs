//! Decides which profiles belong together. Pure: facts in, suggestions out, no
//! files, no clock, no log. The trainer in `scripts/group-model` compiles these
//! same files, so what it measures is what the app does.

mod decide;
mod forest;
mod people;
mod sets;
mod table;
mod themes;
mod words;

#[allow(unused_imports)]
pub use decide::{candidates, may_be_tried, suggest, Candidate, Judge, Reason, Suggestion, Target};
#[allow(unused_imports)]
pub use forest::{Model, Trees};
#[allow(unused_imports)]
pub use sets::{About, Workspace, FIT_FEATURES, SET_FEATURES};
pub use table::Table;
#[allow(unused_imports)]
pub use words::country_in;

/// A site a profile knows.
#[derive(Debug, Clone, Default)]
pub struct Site {
  /// The registered domain.
  pub domain: String,
  /// How often its pages were opened.
  pub visits: u32,
  /// It has a cookie that this site sets only for somebody who is signed in.
  pub signed_in: bool,
  /// It has a cookie that looks like the one of a session.
  pub session: bool,
  /// It keeps data in the browser.
  pub storage: bool,
  pub bookmark: bool,
  /// One of the pages the profile opens at its start.
  pub start_page: bool,
}

/// What is known about one profile.
#[derive(Debug, Clone, Default)]
pub struct Facts {
  pub name: String,
  pub tags: Vec<String>,
  pub note: Option<String>,
  /// Of the proxy or the VPN. Two capital letters.
  pub country: Option<String>,
  pub city: Option<String>,
  /// Who the address belongs to.
  pub provider: Option<String>,
  /// Which proxy or VPN it is.
  pub route: Option<String>,
  /// The name of it.
  pub extension_group: Option<String>,
  pub status: Option<String>,
  pub os: Option<String>,
  pub time_zone: Option<String>,
  pub language: Option<String>,
  /// Unix seconds.
  pub created: Option<u64>,
  pub launched: Option<u64>,
  pub launches: u32,
  /// The most used ones, best first.
  pub sites: Vec<Site>,
  /// Place in the list of groups.
  pub group: Option<usize>,
}
