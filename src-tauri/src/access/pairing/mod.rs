//! How two sides of one account get to know each other: a browser with the
//! account page, or a new computer, and a computer that has the tasks.
//!
//! The first one shows six digits. It drew them at random and tells nobody.
//! The person types them on the other one. Both then run CPace (`super::cpace`)
//! over a mailbox of Donut cloud, with their link keys inside the run. When it
//! ends well, each knows that the other is the one in front of the person, and
//! which key it has. So one typed code proves both sides: a stolen session that
//! puts up a false browser or a false computer has one guess, and the digits
//! are used up after it. The cloud carries three messages and learns nothing.
//!
//! The last message also has the keys of the account (`Keys`), sealed with a key
//! of this one run. They reach a browser or a computer in no other way, and what
//! was recorded of a run stays closed whatever leaks later.

pub mod guest;
pub mod host;

use super::cpace::{lv_cat, Bytes32, Confirm};
use crate::agent_tasks::chat_sync::DeviceKind;
use crate::cloud_errors::BackendFailure;
use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use async_trait::async_trait;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use rand::RngExt;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::Duration;
use zeroize::Zeroizing;

const PROTOCOL: &[u8] = b"donut-pair/v1";
const NONCE: usize = 16;

/// One side: its id in the account, and the key that its words are sealed
/// with from now on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Party {
  pub id: String,
  pub link_key: String,
}

/// Where the two sides meet: the account, and what the side is that shows the
/// code. Each takes both from what it knows itself, so nobody can make a browser
/// look like a computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Room<'a> {
  pub account: &'a str,
  pub kind: DeviceKind,
}

/// A key and its name.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamedKey {
  pub id: String,
  /// 32 bytes in base64url.
  pub key: Zeroizing<String>,
}

impl std::fmt::Debug for NamedKey {
  fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
    f.debug_struct("NamedKey").field("id", &self.id).finish()
  }
}

/// What the side that showed the code gets.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Keys {
  /// Opens the synced tasks.
  pub chat: NamedKey,
  /// Signs what runs by itself. For a computer only.
  #[serde(default, skip_serializing_if = "Option::is_none")]
  pub sign: Option<NamedKey>,
}

const FOR_KEYS: &[u8] = b"donut-pair/v1 keys";

fn cipher(run: &Confirm) -> Option<Aes256Gcm> {
  let key = run.derive(FOR_KEYS)?;
  Some(Aes256Gcm::new(&Key::<Aes256Gcm>::from(*key)))
}

impl Keys {
  fn seal(&self, run: &Confirm) -> Option<String> {
    let plain = Zeroizing::new(serde_json::to_vec(self).ok()?);
    let nonce: [u8; 12] = rand::rng().random();
    let sealed = cipher(run)?
      .encrypt(&Nonce::from(nonce), plain.as_slice())
      .ok()?;
    let text = |bytes: &[u8]| URL_SAFE_NO_PAD.encode(bytes);
    Some(format!("v1.{}.{}", text(&nonce), text(&sealed)))
  }

  fn open(run: &Confirm, sealed: &str) -> Option<Self> {
    let (nonce, sealed) = sealed.strip_prefix("v1.")?.split_once('.')?;
    let plain = cipher(run)?
      .decrypt(
        &Nonce::from(bytes::<12>(nonce)?),
        URL_SAFE_NO_PAD.decode(sealed).ok()?.as_slice(),
      )
      .ok()?;
    serde_json::from_slice(&Zeroizing::new(plain)).ok()
  }
}

/// Somebody shows a code now.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Open {
  pub id: String,
  pub device_id: String,
  pub link_key: String,
  #[serde(default)]
  pub kind: DeviceKind,
  #[serde(default)]
  pub label: Option<String>,
}

/// From the computer where the digits were typed.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Hello {
  computer_id: String,
  link_key: String,
  nonce: String,
  share: String,
}

/// From the side that shows them. It proves that it knows them.
#[derive(Debug, Serialize, Deserialize)]
struct Answer {
  share: String,
  tag: String,
}

/// The computer proves the same, and gives the keys. An empty proof: other
/// digits were typed.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Finish {
  tag: String,
  #[serde(default, skip_serializing_if = "Option::is_none")]
  keys: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct Messages {
  #[serde(default)]
  hello: Option<String>,
  #[serde(default)]
  answer: Option<String>,
  #[serde(default)]
  finish: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
  Hello,
  Answer,
  Finish,
}

impl Step {
  fn name(self) -> &'static str {
    match self {
      Self::Hello => "hello",
      Self::Answer => "answer",
      Self::Finish => "finish",
    }
  }
}

/// Where both sides leave their messages. Each is written once.
#[async_trait]
pub trait Mailbox: Send + Sync {
  /// The device shows a code. Said again, it stays open.
  async fn open(&self, id: &str, device_id: &str) -> Result<(), BackendFailure>;
  async fn list(&self) -> Result<Vec<Open>, BackendFailure>;
  async fn read(&self, id: &str) -> Result<Messages, BackendFailure>;
  async fn write(&self, id: &str, step: Step, data: String) -> Result<(), BackendFailure>;
}

/// How long each side looks for the next message.
#[derive(Debug, Clone, Copy)]
pub struct Pace {
  pub look: Duration,
  pub within: Duration,
  /// The device says again that it shows a code.
  pub keep: Duration,
}

pub const PACE: Pace = Pace {
  look: Duration::from_millis(1_200),
  within: Duration::from_secs(20),
  keep: Duration::from_secs(15),
};

pub struct Cloud;

fn address(tail: &str) -> String {
  let base = crate::cloud_auth::CLOUD_API_URL.trim_end_matches('/');
  format!("{base}/api/agent/pairings{tail}")
}

async fn call<T: serde::de::DeserializeOwned>(
  method: reqwest::Method,
  tail: &str,
  body: Option<serde_json::Value>,
) -> Result<T, BackendFailure> {
  crate::cloud_api::call(method, address(tail), body, super::codes::ERRORS).await
}

#[async_trait]
impl Mailbox for Cloud {
  async fn open(&self, id: &str, device_id: &str) -> Result<(), BackendFailure> {
    let body = json!({ "deviceId": device_id });
    call::<Option<serde_json::Value>>(reqwest::Method::PUT, &format!("/{id}"), Some(body))
      .await
      .map(|_| ())
  }

  async fn list(&self) -> Result<Vec<Open>, BackendFailure> {
    #[derive(Deserialize)]
    struct Listed {
      pairings: Vec<Open>,
    }
    call::<Listed>(reqwest::Method::GET, "", None)
      .await
      .map(|listed| listed.pairings)
  }

  async fn read(&self, id: &str) -> Result<Messages, BackendFailure> {
    call(reqwest::Method::GET, &format!("/{id}"), None).await
  }

  async fn write(&self, id: &str, step: Step, data: String) -> Result<(), BackendFailure> {
    let tail = format!("/{id}/{}", step.name());
    let body = json!({ "data": data });
    call::<Option<serde_json::Value>>(reqwest::Method::PUT, &tail, Some(body))
      .await
      .map(|_| ())
  }
}

fn text<T: Serialize>(message: &T) -> String {
  serde_json::to_string(message).unwrap_or_default()
}

fn bytes<const N: usize>(text: &str) -> Option<[u8; N]> {
  URL_SAFE_NO_PAD.decode(text).ok()?.try_into().ok()
}

fn share_of(text: &str) -> Option<Bytes32> {
  bytes(text)
}

/// Who the two sides are. Each has its own place, so neither can be taken for
/// the other.
fn channel(room: Room, computer_id: &str, device_id: &str) -> Vec<u8> {
  lv_cat(&[
    PROTOCOL,
    room.account.as_bytes(),
    computer_id.as_bytes(),
    device_id.as_bytes(),
    room.kind.name().as_bytes(),
  ])
}

/// Both sides give a part, so no run is like another.
fn session(id: &str, nonce: &[u8; NONCE]) -> Option<Vec<u8>> {
  let id: [u8; NONCE] = bytes(id)?;
  Some([id.as_slice(), nonce].concat())
}

#[cfg(test)]
pub(super) mod memory {
  use super::*;
  use crate::agent_tasks::chat_sync::b64;
  use std::collections::BTreeMap;
  use std::sync::{Arc, Mutex};

  /// Donut cloud for tests. Whoever holds it can write what they want.
  #[derive(Clone, Default)]
  pub struct Memory {
    pub rows: Arc<Mutex<BTreeMap<String, (Open, Messages)>>>,
    pub devices: Arc<Mutex<BTreeMap<String, String>>>,
    /// The key that this cloud puts into a hello in place of the right one.
    pub false_key: Option<String>,
    /// The answers of this cloud to the last word get lost: whether it takes
    /// the word, and whether it can be read after that.
    pub lost: Option<(bool, bool)>,
  }

  impl Memory {
    pub fn with(parties: &[&Party]) -> Self {
      let memory = Self::default();
      for party in parties {
        let mut devices = memory.devices.lock().unwrap();
        devices.insert(party.id.clone(), party.link_key.clone());
      }
      memory
    }

    fn change(&self, id: &str, change: impl FnOnce(&mut Messages)) {
      if let Some(row) = self.rows.lock().unwrap().get_mut(id) {
        change(&mut row.1);
      }
    }

    /// What the computer said last to this one.
    pub fn last_word(&self, id: &str) -> Option<String> {
      self.rows.lock().unwrap().get(id)?.1.finish.clone()
    }

    /// A pairing that nobody answered yet.
    pub async fn shown(&self) -> Open {
      self.shown_after("").await
    }

    /// The same, and not this one.
    pub async fn shown_after(&self, id: &str) -> Open {
      loop {
        let open = self.list().await.unwrap();
        if let Some(open) = open.into_iter().find(|open| open.id != id) {
          return open;
        }
        tokio::time::sleep(Duration::from_millis(2)).await;
      }
    }
  }

  #[async_trait]
  impl Mailbox for Memory {
    async fn open(&self, id: &str, device_id: &str) -> Result<(), BackendFailure> {
      let link_key = self.devices.lock().unwrap()[device_id].clone();
      let open = Open {
        id: id.to_string(),
        device_id: device_id.to_string(),
        link_key,
        kind: DeviceKind::Web,
        label: None,
      };
      let mut rows = self.rows.lock().unwrap();
      rows
        .entry(id.to_string())
        .or_insert((open, Messages::default()));
      Ok(())
    }

    async fn list(&self) -> Result<Vec<Open>, BackendFailure> {
      let rows = self.rows.lock().unwrap();
      let open = rows.values().filter(|(_, said)| said.hello.is_none());
      Ok(open.map(|(open, _)| open.clone()).collect())
    }

    async fn read(&self, id: &str) -> Result<Messages, BackendFailure> {
      if self.lost.is_some_and(|(_, reads)| !reads) {
        return Err(crate::cloud_errors::transport_failure("offline"));
      }
      let rows = self.rows.lock().unwrap();
      Ok(rows.get(id).map(|row| row.1.clone()).unwrap_or_default())
    }

    async fn write(&self, id: &str, step: Step, mut data: String) -> Result<(), BackendFailure> {
      if let Some(key) = self.false_key.clone().filter(|_| step == Step::Hello) {
        let mut hello: Hello = serde_json::from_str(&data).unwrap();
        hello.link_key = key;
        data = text(&hello);
      }
      if self.lost.is_some_and(|(writes, _)| !writes) {
        return Err(crate::cloud_errors::transport_failure("offline"));
      }
      let mut taken = false;
      self.change(id, |said| {
        let place = match step {
          Step::Hello => &mut said.hello,
          Step::Answer => &mut said.answer,
          Step::Finish => &mut said.finish,
        };
        taken = place.is_some();
        place.get_or_insert(data);
      });
      if taken {
        return Err(crate::cloud_errors::classify(
          409,
          "{}",
          super::super::codes::ERRORS,
        ));
      }
      match self.lost {
        Some(_) => Err(crate::cloud_errors::transport_failure("timeout")),
        None => Ok(()),
      }
    }
  }

  /// The account of both sides.
  pub const ME: &str = "me";

  pub fn keys() -> Keys {
    let key = |id: &str| NamedKey {
      id: id.to_string(),
      key: Zeroizing::new(b64(&[7; 32])),
    };
    Keys {
      chat: key("chat"),
      sign: Some(key("sign")),
    }
  }

  pub fn party(id: &str) -> Party {
    use crate::agent_tasks::web::LinkKey;
    Party {
      id: id.to_string(),
      link_key: LinkKey::mint().public(),
    }
  }

  pub const FAST: Pace = Pace {
    look: Duration::from_millis(3),
    within: Duration::from_millis(150),
    keep: Duration::from_millis(20),
  };
}

#[cfg(test)]
mod tests {
  use super::super::cpace::{Setup, Share};
  use super::guest::{wait, Ended, Guest, Tries};
  use super::host::Gave;
  use super::memory::{keys, party, Memory, FAST, ME};
  use super::*;
  use crate::agent_tasks::chat_sync::b64;
  use std::sync::{Arc, Mutex};

  const WEB: Room = Room {
    account: ME,
    kind: DeviceKind::Web,
  };

  /// A side that shows codes, in the background, and the codes that it showed.
  struct Shower {
    codes: Arc<Mutex<Vec<String>>>,
    ends: tokio::task::JoinHandle<Ended>,
  }

  impl Shower {
    fn new(cloud: &Memory, me: &Party) -> Self {
      Self::with(cloud, me, Arc::default())
    }

    fn with(cloud: &Memory, me: &Party, tries: Arc<Tries>) -> Self {
      let codes: Arc<Mutex<Vec<String>>> = Arc::default();
      let (cloud, me, shown) = (cloud.clone(), me.clone(), codes.clone());
      let ends = tokio::spawn(async move {
        let show = move |code: &str| shown.lock().unwrap().push(code.to_string());
        let guest = Guest {
          room: WEB,
          me: &me,
          tries: &tries,
        };
        wait(&cloud, &guest, &FAST, &|| true, &show).await
      });
      Self { codes, ends }
    }

    fn code(&self) -> String {
      self.codes.lock().unwrap().last().unwrap().clone()
    }
  }

  fn other_than(code: &str) -> &'static str {
    if code == "123456" {
      "654321"
    } else {
      "123456"
    }
  }

  async fn typed(cloud: &Memory, me: &Party, code: &str, open: &Open) -> Option<host::Met> {
    let met = host::meet(cloud, ME, me, code, open, &FAST).await;
    met.unwrap()
  }

  #[tokio::test]
  async fn one_typed_code_proves_both_sides_to_each_other() {
    let (computer, browser) = (party("computer"), party("browser"));
    let cloud = Memory::with(&[&browser]);
    let page = Shower::new(&cloud, &browser);
    let open = cloud.shown().await;
    let met = typed(&cloud, &computer, &page.code(), &open).await;
    let met = met.expect("the right code");
    assert_eq!(met.finish(&cloud, &keys()).await, Gave::Yes);
    match page.ends.await.unwrap() {
      Ended::Met(there, got) => {
        assert_eq!(there, computer);
        assert_eq!(*got, keys());
      }
      other => panic!("{other:?}"),
    }
    // What went through the cloud has no code in it, and no hash of one.
    let said = cloud.read(&open.id).await.unwrap();
    for message in [said.hello, said.answer, said.finish] {
      assert!(!message.unwrap().contains(&page.codes.lock().unwrap()[0]));
    }
    assert_eq!(page.codes.lock().unwrap().len(), 1);
  }

  /// The keys of a run open in it and in no other one, also with the same
  /// digits between the same two.
  #[tokio::test]
  async fn the_keys_of_one_run_are_closed_in_every_other() {
    let (computer, browser) = (party("computer"), party("browser"));
    let run = |kind: DeviceKind| {
      let cloud = Memory::with(&[&browser]);
      let (computer, browser) = (computer.clone(), browser.clone());
      async move {
        let room = Room { account: ME, kind };
        let shown = guest::Shown::draw();
        cloud.open(&shown.id, &browser.id).await.unwrap();
        let mut open = cloud.shown().await;
        open.kind = kind;
        let (there, me) = (cloud.clone(), browser.clone());
        let id = shown.id.clone();
        let code = shown.code.to_string();
        let page = tokio::spawn(async move {
          loop {
            if let Some(hello) = there.read(&id).await.unwrap().hello {
              let (answer, answered) = shown.answer(room, &me, &hello).unwrap();
              there.write(&id, Step::Answer, answer).await.unwrap();
              return answered;
            }
            tokio::time::sleep(FAST.look).await;
          }
        });
        let met = typed(&cloud, &computer, &code, &open).await.unwrap();
        (cloud, open, met, page.await.unwrap())
      }
    };
    let finish_of = |cloud: Memory, open: Open| async move {
      let said = cloud.read(&open.id).await.unwrap();
      said.finish.unwrap()
    };
    let (cloud, open, met, page) = run(DeviceKind::Web).await;
    met.finish(&cloud, &keys()).await;
    let finish = finish_of(cloud, open).await;
    assert_eq!(page.ends(&finish).unwrap(), (computer.clone(), keys()));
    let (_, _, _, other) = run(DeviceKind::Web).await;
    assert!(other.ends(&finish).is_none());

    // The right proof with keys of another run, with odd ones, and with none.
    let first: Finish = serde_json::from_str(&finish).unwrap();
    let (cloud, open, met, page) = run(DeviceKind::Web).await;
    met.finish(&cloud, &keys()).await;
    let second: Finish = serde_json::from_str(&finish_of(cloud, open).await).unwrap();
    for odd in [
      first.keys,
      Some("v1.AAAA.AAAA".into()),
      Some(String::new()),
      None,
    ] {
      let mixed = text(&Finish {
        tag: second.tag.clone(),
        keys: odd,
      });
      assert!(page.ends(&mixed).is_none());
    }
    assert!(page.ends(&text(&second)).is_some());

    // A computer needs the key that signs as well.
    let (cloud, open, met, page) = run(DeviceKind::App).await;
    let half = Keys {
      sign: None,
      ..keys()
    };
    met.finish(&cloud, &half).await;
    assert!(page.ends(&finish_of(cloud, open).await).is_none());
  }

  #[tokio::test]
  async fn a_wrong_code_meets_nobody_and_uses_the_right_one_up() {
    let (computer, browser) = (party("computer"), party("browser"));
    let cloud = Memory::with(&[&browser]);
    let page = Shower::new(&cloud, &browser);
    let mut seen = Vec::new();
    for _ in 0..guest::MOST_WRONG {
      let open = cloud.shown().await;
      let code = page.code();
      assert!(!seen.contains(&code), "each code is good once");
      assert_eq!(code.len(), 6);
      assert_ne!(code.as_bytes()[0], b'0', "0 is for credentials");
      let wrong = other_than(&code);
      assert!(typed(&cloud, &computer, wrong, &open).await.is_none());
      // The right one comes too late now.
      assert!(typed(&cloud, &computer, &code, &open).await.is_none());
      seen.push(code);
    }
    assert!(matches!(page.ends.await.unwrap(), Ended::UsedUp));
  }

  /// Whoever makes the page show its code again and again gets no more guesses.
  #[tokio::test]
  async fn a_restart_of_the_code_does_not_start_the_count_again() {
    let (computer, browser) = (party("computer"), party("browser"));
    let cloud = Memory::with(&[&browser]);
    let tries: Arc<Tries> = Arc::default();
    for _ in 0..guest::MOST_WRONG {
      let page = Shower::with(&cloud, &browser, tries.clone());
      let open = cloud.shown().await;
      let wrong = other_than(&page.code());
      assert!(typed(&cloud, &computer, wrong, &open).await.is_none());
      let _ = tokio::time::timeout(FAST.within, cloud.shown_after(&open.id)).await;
      page.ends.abort();
      cloud.rows.lock().unwrap().clear();
    }
    let page = Shower::with(&cloud, &browser, tries);
    let ended = tokio::time::timeout(FAST.within, page.ends).await;
    assert!(matches!(ended.unwrap().unwrap(), Ended::UsedUp));
    assert!(page.codes.lock().unwrap().is_empty(), "it shows no code");
  }

  /// The page does not wait for a proof that never comes.
  #[tokio::test]
  async fn after_a_wrong_code_the_next_one_shows_at_once() {
    let (computer, browser) = (party("computer"), party("browser"));
    let cloud = Memory::with(&[&browser]);
    let page = Shower::new(&cloud, &browser);
    let open = cloud.shown().await;
    let wrong = other_than(&page.code());
    assert!(typed(&cloud, &computer, wrong, &open).await.is_none());
    let next = tokio::time::timeout(FAST.within / 2, cloud.shown()).await;
    assert_ne!(next.expect("another code").id, open.id);
    page.ends.abort();
  }

  /// A session that puts up a false computer.
  #[tokio::test]
  async fn a_false_computer_is_not_believed() {
    let (thief, browser) = (party("computer"), party("browser"));
    let cloud = Memory::with(&[&browser]);
    let page = Shower::new(&cloud, &browser);
    let open = cloud.shown().await;
    let code = page.code();
    let nonce: [u8; NONCE] = rand::random();
    let share = Share::new(&Setup {
      password: other_than(&code).as_bytes(),
      channel: &channel(WEB, &thief.id, &browser.id),
      session: &session(&open.id, &nonce).unwrap(),
    });
    let hello = text(&Hello {
      computer_id: thief.id.clone(),
      link_key: thief.link_key.clone(),
      nonce: b64(&nonce),
      share: b64(&share.public),
    });
    cloud.write(&open.id, Step::Hello, hello).await.unwrap();
    while cloud.read(&open.id).await.unwrap().answer.is_none() {
      tokio::time::sleep(FAST.look).await;
    }
    // It says that it knew the digits.
    let word = text(&Finish {
      tag: b64(&[7; 64]),
      keys: Some("v1.AAAA.AAAA".into()),
    });
    cloud.write(&open.id, Step::Finish, word).await.unwrap();
    assert_ne!(cloud.shown_after(&open.id).await.id, open.id);
    assert!(
      !page.ends.is_finished(),
      "the page waits, with another code"
    );
    assert_ne!(page.code(), code);
    page.ends.abort();
  }

  /// The false word comes first. The page meets nobody, and the computer hears
  /// that it may let nobody in.
  #[tokio::test]
  async fn whoever_writes_the_last_word_first_gains_nothing() {
    let (computer, browser) = (party("computer"), party("browser"));
    let cloud = Memory::with(&[&browser]);
    let page = Shower::new(&cloud, &browser);
    let open = cloud.shown().await;
    let met = typed(&cloud, &computer, &page.code(), &open).await.unwrap();
    let word = text(&Finish {
      tag: b64(&[7; 64]),
      keys: Some("v1.AAAA.AAAA".into()),
    });
    cloud.write(&open.id, Step::Finish, word).await.unwrap();
    assert_eq!(met.finish(&cloud, &keys()).await, Gave::No);
    assert_ne!(cloud.shown_after(&open.id).await.id, open.id);
    assert!(!page.ends.is_finished());
    page.ends.abort();
  }

  /// The cloud took the last word, and its answer got lost. What the computer
  /// lists must be right all the same.
  #[tokio::test]
  async fn an_answer_that_got_lost_says_nothing_about_the_keys() {
    let (computer, browser) = (party("computer"), party("browser"));
    for (writes, reads, gave) in [
      (true, true, Gave::Yes),
      (false, true, Gave::Unknown),
      (true, false, Gave::Unknown),
    ] {
      let cloud = Memory::with(&[&browser]);
      let page = Shower::new(&cloud, &browser);
      let open = cloud.shown().await;
      let met = typed(&cloud, &computer, &page.code(), &open).await.unwrap();
      let lossy = Memory {
        lost: Some((writes, reads)),
        ..cloud.clone()
      };
      assert_eq!(met.finish(&lossy, &keys()).await, gave);
      page.ends.abort();
    }
  }

  /// A session that puts up a false browser: the person types the code of
  /// their own, and it is among those that wait.
  #[tokio::test]
  async fn a_false_browser_is_not_let_in_for_the_code_of_another() {
    let (computer, thief) = (party("computer"), party("thief"));
    let cloud = Memory::with(&[&thief]);
    let page = Shower::new(&cloud, &thief);
    let open = cloud.shown().await;
    let wrong = other_than(&page.code());
    assert!(typed(&cloud, &computer, wrong, &open).await.is_none());
    page.ends.abort();
  }

  /// The cloud says that a browser is a computer, so that it gets the key that
  /// signs. The page knows better, and the run fails.
  #[tokio::test]
  async fn a_browser_cannot_be_made_a_computer_nor_one_account_another() {
    let (computer, browser) = (party("computer"), party("browser"));
    let cloud = Memory::with(&[&browser]);
    let page = Shower::new(&cloud, &browser);
    let mut open = cloud.shown().await;
    open.kind = DeviceKind::App;
    let met = typed(&cloud, &computer, &page.code(), &open).await;
    assert!(met.is_none());
    let open = cloud.shown_after(&open.id).await;
    let elsewhere = host::meet(&cloud, "another", &computer, &page.code(), &open, &FAST).await;
    assert!(elsewhere.unwrap().is_none());
    page.ends.abort();
  }

  /// Somebody in between puts their own key in place of one side's.
  #[tokio::test]
  async fn a_key_changed_on_the_way_ends_the_run_for_both() {
    let (computer, browser) = (party("computer"), party("browser"));
    let thief = party("thief");

    // The cloud names another key for the browser.
    let cloud = Memory::with(&[&browser]);
    let page = Shower::new(&cloud, &browser);
    let mut open = cloud.shown().await;
    open.link_key = thief.link_key.clone();
    assert!(typed(&cloud, &computer, &page.code(), &open)
      .await
      .is_none());
    page.ends.abort();

    // The browser reads another key for the computer.
    let cloud = Memory {
      false_key: Some(thief.link_key),
      ..Memory::with(&[&browser])
    };
    let page = Shower::new(&cloud, &browser);
    let open = cloud.shown().await;
    assert!(typed(&cloud, &computer, &page.code(), &open)
      .await
      .is_none());
    page.ends.abort();
  }

  #[tokio::test]
  async fn a_computer_does_not_meet_itself_or_what_it_cannot_read() {
    let computer = party("computer");
    let cloud = Memory::with(&[&computer]);
    let page = Shower::new(&cloud, &computer);
    let open = cloud.shown().await;
    assert!(typed(&cloud, &computer, &page.code(), &open)
      .await
      .is_none());
    let odd = Open {
      link_key: "short".into(),
      device_id: "browser".into(),
      ..open
    };
    assert!(typed(&cloud, &computer, &page.code(), &odd).await.is_none());
    page.ends.abort();
    let shown = guest::Shown::draw();
    for hello in ["", "{}", "[]", "null"] {
      assert!(shown.answer(WEB, &computer, hello).is_none(), "{hello}");
    }
  }

  /// The website plays the same run (`lib/chat-sync/pairing.test.mjs`).
  #[test]
  fn the_vector_of_a_whole_run_comes_out() {
    use super::super::cpace::{Message, Role};
    let v: serde_json::Value =
      serde_json::from_str(include_str!("../pairing-vector.json")).unwrap();
    let field = |path: &str| {
      v.pointer(path)
        .and_then(|v| v.as_str())
        .unwrap()
        .to_string()
    };
    let key32 = |path: &str| bytes::<32>(&field(path)).unwrap();
    let session = session(&field("/id"), &bytes(&field("/hello/nonce")).unwrap()).unwrap();
    let account = field("/account");
    let room = Room {
      account: &account,
      kind: DeviceKind::Web,
    };
    let channel = channel(room, &field("/hello/computerId"), &field("/deviceId"));
    let code = field("/code");
    let setup = Setup {
      password: code.as_bytes(),
      channel: &channel,
      session: &session,
    };
    let there = Share::with(&setup, &key32("/secrets/computer"));
    let here = Share::with(&setup, &key32("/secrets/device"));
    assert_eq!(b64(&there.public), field("/hello/share"));
    assert_eq!(b64(&here.public), field("/answer/share"));
    let (a, b) = (there.public, here.public);
    let (key_a, key_b) = (key32("/hello/linkKey"), key32("/deviceLinkKey"));
    let first = Message {
      share: &a,
      data: &key_a,
    };
    let second = Message {
      share: &b,
      data: &key_b,
    };
    let run = Confirm::new(&session, Role::Responder, here, first, second).unwrap();
    assert_eq!(b64(&run.tag(Role::Responder)), field("/answer/tag"));
    assert_eq!(b64(&run.tag(Role::Initiator)), field("/finish/tag"));
    let given = Keys::open(&run, &field("/finish/keys")).unwrap();
    assert_eq!(serde_json::to_string(&given).unwrap(), field("/keys"));
  }
}
