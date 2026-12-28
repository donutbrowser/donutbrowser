use super::*;
use crate::profile_table::read::from_text;

const KEY: &str = "JBSWY3DPEHPK3PXP";
const ALL: Allowed = Allowed {
  new_shared: true,
  new_profile_in: &|_| true,
};

fn planned(text: &str, existing: &Existing, site: Option<&str>) -> Vec<Planned> {
  let rows = from_text(text).unwrap();
  let columns = Columns::from_headers(&rows[0].cells);
  let options = Options {
    columns: &columns,
    cookie_site: site,
    default_name: "Profile {n}",
    width: rows[0].cells.len(),
  };
  plan(&rows[1..], &options, existing, &ALL)
}

fn previews(text: &str, existing: &Existing) -> Vec<RowPreview> {
  planned(text, existing, None)
    .into_iter()
    .map(|row| row.preview)
    .collect()
}

fn failed_with(row: &RowPreview, code: &str) {
  assert_eq!(row.outcome, Outcome::Fail);
  let error = row.error.as_deref().unwrap();
  assert!(error.contains(code), "{error}");
}

#[test]
fn a_missing_name_gets_the_next_free_one() {
  let existing = Existing {
    names: HashSet::from(["profile 1".to_string()]),
    ..Default::default()
  };
  let rows = previews("name,note\n,a\nShop,b\n,c\nProfile 3,d\n,e", &existing);
  let names: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
  assert_eq!(
    names,
    ["Profile 2", "Shop", "Profile 4", "Profile 3", "Profile 5"]
  );
}

#[test]
fn repeated_names_and_ids_fail_and_a_known_id_is_skipped() {
  let existing = Existing {
    names: HashSet::from(["old".to_string()]),
    external_ids: HashSet::from(["7".to_string()]),
    ..Default::default()
  };
  let rows = previews(
    "id,name\n1,Shop\n2,SHOP\n1,Mail\n7,Whatever\n3,Old",
    &existing,
  );
  assert_eq!(rows[0].outcome, Outcome::Create);
  failed_with(&rows[1], "TABLE_NAME_REPEATED");
  assert!(rows[1].error.as_ref().unwrap().contains("\"row\":\"2\""));
  failed_with(&rows[2], "TABLE_ID_REPEATED");
  assert_eq!(rows[3].outcome, Outcome::Skip);
  failed_with(&rows[4], "PROFILE_NAME_EXISTS");
}

#[test]
fn a_row_that_fails_leaves_its_name_and_id_free() {
  let rows = previews(
    "id,name,proxy\n1,Shop,nonsense\n1,Shop,",
    &Existing::default(),
  );
  failed_with(&rows[0], "TABLE_PROXY_INVALID");
  assert_eq!(rows[1].outcome, Outcome::Create);
}

#[test]
fn a_row_with_too_many_cells_fails_and_a_short_one_does_not() {
  let rows = previews("name,note,tags\nA\nB,x,y,z\nC,x,y,,", &Existing::default());
  assert_eq!(rows[0].outcome, Outcome::Create);
  failed_with(&rows[1], "TABLE_ROW_SHIFTED");
  assert_eq!(rows[2].outcome, Outcome::Create);
}

#[test]
fn an_equal_proxy_or_group_is_used_again() {
  let stored = parse_proxy("http://u:p@10.0.0.1:80").unwrap();
  let existing = Existing {
    proxies: HashMap::from([(proxy_key(&stored), "p1".to_string())]),
    groups: HashMap::from([("shops".to_string(), "g1".to_string())]),
    ..Default::default()
  };
  let rows = previews(
    "name,proxy,group\nA,10.0.0.1:80:u:p,Shops\nB,10.0.0.2:80,Mail\nC,http://10.0.0.2:80,mail",
    &existing,
  );
  let new: Vec<(bool, bool)> = rows
    .iter()
    .map(|row| {
      (
        row.proxy.as_ref().unwrap().is_new,
        row.group.as_ref().unwrap().is_new,
      )
    })
    .collect();
  assert_eq!(new, [(false, false), (true, true), (false, false)]);
}

#[test]
fn a_proxy_that_reads_two_ways_is_settled_by_its_host() {
  let proxy = parse_proxy("10.0.0.1:8080:1234:5678").unwrap();
  assert_eq!(
    (proxy.host.as_str(), proxy.port, proxy.password.as_deref()),
    ("10.0.0.1", 8080, Some("5678"))
  );
  let proxy = parse_proxy("socks5://1234:5678:proxy.example:1080").unwrap();
  assert_eq!(
    (proxy.proxy_type.as_str(), proxy.host.as_str(), proxy.port),
    ("socks5", "proxy.example", 1080)
  );
  assert!(parse_proxy("a:1:b:2").unwrap_err().contains("AMBIGUOUS"));
  assert!(parse_proxy("10.0.0.1:80\n10.0.0.2:80").is_err());
}

#[test]
fn cookies_in_each_format_are_counted() {
  let json = r#""[{""name"":""a"",""value"":""1"",""domain"":"".shop.example""},{""name"":""b"",""value"":""2"",""domain"":"".shop.example"",""expirationDate"":1}]""#;
  let netscape = "\".shop.example\tTRUE\t/\tFALSE\t0\ta\t1\"";
  let text = format!("name,cookies\nA,{json}\nB,{netscape}\nC,a=1; b=2\nD,\"[{{broken\"");
  let rows = planned(&text, &Existing::default(), Some("shop.example"));
  assert_eq!(
    rows[0].preview.cookies,
    Some(CookieCount {
      count: 1,
      left_out: 1
    })
  );
  assert_eq!(rows[1].preview.cookies.as_ref().unwrap().count, 1);
  assert_eq!(rows[2].preview.cookies.as_ref().unwrap().count, 2);
  failed_with(&rows[3].preview, "TABLE_COOKIES_INVALID");
  let rows = planned(&text, &Existing::default(), None);
  failed_with(&rows[2].preview, "TABLE_COOKIES_NEED_SITE");
}

#[test]
fn nothing_the_window_gets_holds_a_secret() {
  let secret = "s3cretvalue";
  let text = format!(
    "name,proxy,cookies,2fa\n\
     A,http://{secret}:{secret}@10.0.0.1:80,\"[{{\"\"name\"\":\"\"a\"\",\"\"value\"\":\"\"{secret}\"\",\"\"domain\"\":\"\"x.example\"\"}}]\",{KEY}\n\
     B,{secret}:x:{secret},,\n\
     C,,{secret},\n\
     D,,,{secret}!\n\
     E,vless://{secret},,"
  );
  let rows = previews(&text, &Existing::default());
  assert_eq!(rows[0].outcome, Outcome::Create);
  assert!(rows[0].has_totp);
  assert!(rows[1..].iter().all(|row| row.outcome == Outcome::Fail));
  let sent = serde_json::to_string(&rows).unwrap();
  assert!(!sent.contains(secret), "{sent}");
  assert!(!sent.contains(KEY));
  for cell in [KEY, "10.0.0.1:80:u:p", "[{\"name\":\"a\"}]", "a=1"] {
    assert!(may_be_secret(cell), "{cell}");
  }
  assert!(!may_be_secret("External ID"));
}

#[test]
fn the_rules_of_a_member_decide_each_row() {
  let rows = from_text("name,group\nA,Shops\nB,\nC,New").unwrap();
  let columns = Columns::from_headers(&rows[0].cells);
  let options = Options {
    columns: &columns,
    cookie_site: None,
    default_name: "Profile {n}",
    width: 2,
  };
  let existing = Existing {
    groups: HashMap::from([("shops".to_string(), "g1".to_string())]),
    ..Default::default()
  };
  let allowed = Allowed {
    new_shared: false,
    new_profile_in: &|group| group != Some(Some("g1")),
  };
  let rows = plan(&rows[1..], &options, &existing, &allowed);
  failed_with(&rows[0].preview, "TEAM_RIGHT_DENIED");
  assert_eq!(rows[1].preview.outcome, Outcome::Create);
  failed_with(&rows[2].preview, "TEAM_RIGHT_DENIED");
}
