//! Which column of a table holds what.

use serde::{Deserialize, Serialize};

use super::read::Row;

/// The column of each field, by index.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Columns {
  pub name: Option<usize>,
  pub proxy: Option<usize>,
  pub cookies: Option<usize>,
  pub totp: Option<usize>,
  pub group: Option<usize>,
  pub tags: Option<usize>,
  pub note: Option<usize>,
  pub external_id: Option<usize>,
}

/// The headers of each field, best first, as `normalized` leaves them. They
/// hold the label of the field in each language of the app, so a saved sample
/// is read back in any of them.
const HEADERS: [&[&str]; 8] = [
  &[
    "name",
    "profile",
    "profilename",
    "account",
    "accountname",
    "nombre",
    "nom",
    "nome",
    "ad",
    "profil",
    "perfil",
    "tên",
    "hồsơ",
    "имя",
    "название",
    "профиль",
    "名前",
    "プロファイル",
    "이름",
    "프로필",
    "名称",
    "名字",
    "配置文件",
  ],
  &[
    "proxy",
    "proxies",
    "proxyurl",
    "proxyserver",
    "прокси",
    "プロキシ",
    "프록시",
    "代理",
  ],
  &[
    "cookies",
    "cookie",
    "cookiejson",
    "cookiesjson",
    "çerezler",
    "çerez",
    "куки",
    "クッキー",
    "쿠키",
  ],
  &[
    "2fakey",
    "2fa",
    "2fasecret",
    "totp",
    "totpsecret",
    "otp",
    "otpsecret",
    "twofactor",
    "authenticator",
    "2faschlüssel",
    "clave2fa",
    "clé2fa",
    "chave2fa",
    "ключ2fa",
    "2faキー",
    "2fa키",
    "2faanahtarı",
    "khóa2fa",
    "2fa密钥",
  ],
  &[
    "group",
    "groupname",
    "folder",
    "gruppe",
    "grupo",
    "groupe",
    "grup",
    "nhóm",
    "группа",
    "グループ",
    "그룹",
    "分组",
  ],
  &[
    "tags",
    "tag",
    "labels",
    "etiquetas",
    "étiquettes",
    "etiketler",
    "thẻ",
    "теги",
    "タグ",
    "태그",
    "标签",
  ],
  &[
    "note",
    "notes",
    "comment",
    "comments",
    "remark",
    "notiz",
    "nota",
    "not",
    "ghichú",
    "заметка",
    "メモ",
    "메모",
    "备注",
  ],
  &[
    "externalid",
    "id",
    "accountid",
    "uid",
    "externeid",
    "idexterno",
    "idexterne",
    "внешнийid",
    "外部id",
    "외부id",
    "haricikimlik",
    "idngoài",
  ],
];

impl Columns {
  fn slots(&mut self) -> [&mut Option<usize>; 8] {
    [
      &mut self.name,
      &mut self.proxy,
      &mut self.cookies,
      &mut self.totp,
      &mut self.group,
      &mut self.tags,
      &mut self.note,
      &mut self.external_id,
    ]
  }

  /// From a header row.
  pub fn from_headers(headers: &[String]) -> Self {
    let headers: Vec<String> = headers.iter().map(|header| normalized(header)).collect();
    let mut columns = Self::default();
    for (slot, known) in columns.slots().into_iter().zip(HEADERS) {
      *slot = known
        .iter()
        .find_map(|name| headers.iter().position(|header| header == name));
    }
    columns
  }

  /// From what the cells hold, for a table without headers. The first column
  /// that is nothing else is the name.
  pub fn from_cells(rows: &[Row]) -> Self {
    const SAMPLE: usize = 20;
    let mut columns = Self::default();
    for index in 0..width(rows) {
      let cells: Vec<&str> = rows
        .iter()
        .filter_map(|row| row.cells.get(index))
        .map(|cell| cell.trim())
        .filter(|cell| !cell.is_empty())
        .take(SAMPLE)
        .collect();
      if cells.is_empty() {
        continue;
      }
      let all = |is: fn(&str) -> bool| cells.iter().all(|cell| is(cell));
      let slot = if all(super::rows::is_cookie_export) {
        &mut columns.cookies
      } else if all(super::rows::is_totp_link) {
        &mut columns.totp
      } else if all(super::rows::is_proxy) {
        &mut columns.proxy
      } else {
        &mut columns.name
      };
      slot.get_or_insert(index);
    }
    columns
  }

  /// Without the columns the table does not have.
  pub fn within(mut self, width: usize) -> Self {
    for slot in self.slots() {
      *slot = slot.filter(|index| *index < width);
    }
    self
  }
}

/// The columns most rows have. A cell past them is a sign of a broken row.
pub fn usual_width(rows: &[Row]) -> usize {
  let mut counts = std::collections::BTreeMap::new();
  for row in rows {
    *counts.entry(filled_width(row)).or_insert(0usize) += 1;
  }
  counts
    .into_iter()
    .max_by_key(|(_, count)| *count)
    .map_or(0, |(width, _)| width)
}

pub fn width(rows: &[Row]) -> usize {
  rows.iter().map(filled_width).max().unwrap_or(0)
}

/// The cells of a row up to its last filled one.
pub fn filled_width(row: &Row) -> usize {
  row
    .cells
    .iter()
    .rposition(|cell| !cell.trim().is_empty())
    .map_or(0, |last| last + 1)
}

/// How many cells are headers this import knows.
pub fn known_headers(cells: &[String]) -> usize {
  cells
    .iter()
    .map(|cell| normalized(cell))
    .filter(|cell| HEADERS.iter().any(|known| known.contains(&cell.as_str())))
    .count()
}

fn normalized(header: &str) -> String {
  header
    .chars()
    .filter(|c| c.is_alphanumeric())
    .flat_map(char::to_lowercase)
    .collect()
}

#[cfg(test)]
mod tests {
  use super::*;

  fn row(cells: &[&str]) -> Row {
    Row {
      number: 1,
      cells: cells.iter().map(|cell| cell.to_string()).collect(),
    }
  }

  #[test]
  fn headers_match_in_any_order_case_and_language() {
    let columns =
      Columns::from_headers(&row(&["External ID", "PROXY", "", "Name", "2FA-Key"]).cells);
    assert_eq!(
      columns,
      Columns {
        name: Some(3),
        proxy: Some(1),
        totp: Some(4),
        external_id: Some(0),
        ..Default::default()
      }
    );
    assert_eq!(
      Columns::from_headers(&row(&["Группа", "Имя"]).cells).name,
      Some(1)
    );
  }

  #[test]
  fn the_sample_table_of_each_language_is_read_back() {
    let fields = [
      "name",
      "proxy",
      "cookies",
      "totp",
      "group",
      "tags",
      "note",
      "externalId",
    ];
    let locales = concat!(env!("CARGO_MANIFEST_DIR"), "/../src/i18n/locales");
    for file in std::fs::read_dir(locales).unwrap().flatten() {
      let text = std::fs::read_to_string(file.path()).unwrap();
      let locale: serde_json::Value = serde_json::from_str(&text).unwrap();
      let labels: Vec<String> = fields
        .iter()
        .map(|field| {
          locale["importTable"]["fields"][field]
            .as_str()
            .unwrap()
            .to_string()
        })
        .collect();
      let mut columns = Columns::from_headers(&labels);
      for (index, slot) in columns.slots().into_iter().enumerate() {
        assert_eq!(
          *slot,
          Some(index),
          "{:?} {}",
          file.file_name(),
          fields[index]
        );
      }
    }
  }

  #[test]
  fn without_headers_the_cells_tell() {
    let rows = [
      row(&[
        "",
        "10.0.0.1:8080:user:pass",
        "Shop",
        "[{\"name\":\"a\"}]",
        "x",
      ]),
      row(&["", "socks5://10.0.0.2:1080", "Mail", "", "y"]),
    ];
    assert_eq!(
      Columns::from_cells(&rows),
      Columns {
        proxy: Some(1),
        name: Some(2),
        cookies: Some(3),
        ..Default::default()
      }
    );
  }

  #[test]
  fn the_usual_width_ignores_one_broken_row() {
    let rows = [
      row(&["a", "b", ""]),
      row(&["a", "b"]),
      row(&["a", "b", "c", "d"]),
    ];
    assert_eq!(usual_width(&rows), 2);
    assert_eq!(width(&rows), 4);
  }
}
