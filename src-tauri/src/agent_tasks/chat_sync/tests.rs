//! Several devices of one account against the in-memory server.

use super::crypto::ChatKey;
use super::doc::Doc;
use super::memory::{live_ids, Failure, Memory, Server};
use super::records::{fit, merge};
use super::remote::{Item, KeyState, Page, Remote, Waiting, WaitingDevice};
use super::syncer::{Deletes, Link, Local, Merge, Stamp, Syncer};
use crate::agent_tasks::chat::Chat;
use crate::agent_tasks::model::{Step, TaskStatus};
use crate::cloud_errors::BackendFailure;
use async_trait::async_trait;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Default)]
struct Phone {
  chats: Mutex<BTreeMap<String, Chat>>,
  running: Mutex<HashSet<String>>,
  removed: Mutex<Vec<String>>,
  listed: AtomicUsize,
  /// The devices that this one saw with a code.
  waiting: Mutex<Vec<String>>,
  may_not_make_a_key: AtomicBool,
  /// The key of a new start, and those that counted.
  next: Mutex<Option<ChatKey>>,
  counted: Mutex<Vec<ChatKey>>,
  voided: AtomicUsize,
  /// How often it heard that the key was replaced.
  doubts: AtomicUsize,
}

impl Phone {
  fn put(&self, chat: Chat) {
    self.chats.lock().unwrap().insert(chat.id.clone(), chat);
  }

  fn chat(&self, id: &str) -> Option<Chat> {
    self.chats.lock().unwrap().get(id).cloned()
  }

  fn ids(&self) -> Vec<String> {
    self.chats.lock().unwrap().keys().cloned().collect()
  }

  /// A change on this device: a new title and a later `updatedAt`.
  fn edit(&self, id: &str, title: &str, at: u64) {
    let mut chats = self.chats.lock().unwrap();
    let chat = chats.get_mut(id).unwrap();
    chat.title = title.to_string();
    chat.updated_at = at;
  }
}

#[async_trait]
impl Local for Phone {
  fn stamps(&self) -> Vec<Stamp> {
    let running = self.running.lock().unwrap();
    self
      .chats
      .lock()
      .unwrap()
      .values()
      .map(|chat| Stamp {
        id: chat.id.clone(),
        updated_at: chat.updated_at,
        active: running.contains(&chat.id),
        for_page: false,
      })
      .collect()
  }

  fn get(&self, id: &str) -> Option<Doc> {
    self.chat(id).map(Doc::from)
  }

  fn offer(&self, doc: Doc) -> Merge {
    let Doc::Chat(chat) = doc else {
      return Merge::Same;
    };
    let runs = self.running.lock().unwrap().contains(&chat.id);
    let mut chats = self.chats.lock().unwrap();
    let known = chats.get(&chat.id).map(|chat| chat.updated_at);
    let merged = merge(known, chat.updated_at, runs);
    if merged == Merge::Take {
      chats.insert(chat.id.clone(), *chat);
    }
    merged
  }

  fn link(&self) -> Option<Link> {
    Some(Link {
      key: "link".into(),
      instance_id: "instance".into(),
    })
  }

  async fn may_make_key(&self, _account: &str) -> Result<bool, BackendFailure> {
    Ok(!self.may_not_make_a_key.load(Ordering::SeqCst))
  }

  fn make_next_key(&self, _account: &str) -> bool {
    *self.next.lock().unwrap() = Some(ChatKey::mint());
    true
  }

  fn key_was_replaced(&self, _account: &str) {
    self.doubts.fetch_add(1, Ordering::SeqCst);
  }

  fn next_key(&self, _account: &str) -> Option<ChatKey> {
    self.next.lock().unwrap().clone()
  }

  fn next_key_is_void(&self, _account: &str) {
    *self.next.lock().unwrap() = None;
    self.voided.fetch_add(1, Ordering::SeqCst);
  }

  async fn next_key_counts(&self, _account: &str) {
    let next = self.next.lock().unwrap().take();
    self.counted.lock().unwrap().extend(next);
  }

  fn waits(&self, device: &WaitingDevice) {
    self.waiting.lock().unwrap().push(device.device_id.clone());
  }

  async fn remove(&self, id: &str) {
    self.running.lock().unwrap().remove(id);
    if self.chats.lock().unwrap().remove(id).is_some() {
      self.removed.lock().unwrap().push(id.to_string());
    }
  }

  fn profile_names(&self) -> HashMap<String, String> {
    HashMap::from([("p1".to_string(), "Travel".to_string())])
  }

  fn listed(&self) {
    self.listed.fetch_add(1, Ordering::SeqCst);
  }
}

struct Device {
  sync: Syncer,
  phone: Arc<Phone>,
  deletes: Arc<Deletes>,
}

fn cloud() -> Arc<Mutex<Server>> {
  Arc::new(Mutex::new(Server::default()))
}

fn device_with(remote: Box<dyn Remote>) -> Device {
  let phone = Arc::new(Phone::default());
  let deletes = Arc::new(Deletes::in_memory());
  let sync = Syncer::new("acct", remote, phone.clone(), deletes.clone(), None);
  Device {
    sync,
    phone,
    deletes,
  }
}

fn device(server: &Arc<Mutex<Server>>) -> Device {
  device_with(Box::new(Memory::new(server.clone())))
}

fn chat_at(title: &str, at: u64) -> Chat {
  let mut chat = Chat::new("p1", title.to_string(), at);
  chat.turns[0].task.status = TaskStatus::Done;
  chat
}

fn add_turn(chat: &mut Chat, text: &str, at: u64) {
  let mut turn = chat.turns[0].clone();
  turn.id = uuid::Uuid::new_v4().to_string();
  turn.text = text.to_string();
  turn.task.steps.clear();
  chat.turns.push(turn);
  chat.updated_at = at;
}

fn step(index: u64) -> Step {
  Step {
    point: None,
    index: Some(index),
    kind: "act".into(),
    text: format!("Clicked button number {index} on the page with a long label"),
    url: Some(format!("https://example.com/page/{index}")),
    tool: None,
    at: index,
  }
}

fn requests(server: &Arc<Mutex<Server>>, name: &str) -> usize {
  server
    .lock()
    .unwrap()
    .requests
    .iter()
    .filter(|r| *r == name)
    .count()
}

fn data_of(server: &Arc<Mutex<Server>>, id: &str) -> Option<String> {
  server
    .lock()
    .unwrap()
    .chats
    .get(id)
    .and_then(|row| row.data.clone())
}

/// The person types the code of `new` on the computer `there`, which gives it
/// the key.
fn let_in(there: &Device, new: &mut Device) {
  new.sync.hold(there.sync.key.clone().unwrap());
}

/// A and B, both holding the key, with `chat` synced to both.
async fn pair_with(server: &Arc<Mutex<Server>>, chat: Chat) -> (Device, Device) {
  let mut a = device(server);
  let mut b = device(server);
  a.phone.put(chat);
  a.sync.cycle().await.unwrap();
  b.sync.cycle().await.unwrap();
  let_in(&a, &mut b);
  b.sync.cycle().await.unwrap();
  assert!(!b.sync.locked);
  (a, b)
}

#[tokio::test]
async fn the_first_app_makes_the_key_and_the_next_device_waits_for_its_code() {
  let server = cloud();
  let mut a = device(&server);
  let flight = chat_at("Find the cheapest flight to Lisbon", 10);
  a.phone.put(flight.clone());
  a.sync.cycle().await.unwrap();
  assert!(!a.sync.locked);
  let key_id = server.lock().unwrap().key_id.clone().unwrap();
  assert_eq!(a.sync.key.as_ref().unwrap().id, key_id);
  let data = data_of(&server, &flight.id).unwrap();
  assert!(data.starts_with(&format!("v1.{key_id}.")));
  assert!(!data.contains("Lisbon"), "the server holds no words");

  let mut b = device(&server);
  b.phone.put(chat_at("A chat made while locked", 11));
  b.sync.cycle().await.unwrap();
  assert!(b.sync.locked);
  assert!(b.sync.key.is_none());
  assert_eq!(requests(&server, "list"), 1, "only A listed");
  assert_eq!(
    server.lock().unwrap().live(),
    1,
    "a locked device uploads nothing"
  );

  // A sees B once it shows a code. B gets the key when the person typed it.
  a.sync.cycle().await.unwrap();
  assert!(a.phone.waiting.lock().unwrap().is_empty());
  let b_id = b.sync.device_id.clone();
  let shows_a_code = |device: &mut super::memory::Device| device.waits = true;
  shows_a_code(server.lock().unwrap().devices.get_mut(&b_id).unwrap());
  a.sync.cycle().await.unwrap();
  assert_eq!(*a.phone.waiting.lock().unwrap(), [b_id]);
  b.sync.cycle().await.unwrap();
  assert!(b.sync.locked && b.sync.key.is_none());
  let_in(&a, &mut b);
  b.sync.cycle().await.unwrap();
  assert!(!b.sync.locked);
  assert_eq!(b.sync.key, a.sync.key);
  assert_eq!(b.phone.chat(&flight.id).unwrap().title, flight.title);
  assert_eq!(
    server.lock().unwrap().live(),
    2,
    "B's own chat went up once it held the key"
  );
  a.sync.cycle().await.unwrap();
  assert_eq!(a.phone.ids().len(), 2);
}

#[tokio::test]
async fn a_lost_key_race_waits_for_a_code() {
  struct LateCreate {
    inner: Memory,
  }
  #[async_trait]
  impl Remote for LateCreate {
    async fn key(&self, d: &str) -> Result<KeyState, BackendFailure> {
      self.inner.key(d).await
    }
    async fn register(&self, d: &str, l: &Link) -> Result<(), BackendFailure> {
      self.inner.register(d, l).await
    }
    async fn create_key(&self, k: &str, d: &str) -> Result<(), BackendFailure> {
      // Another app made the key between our read and our write.
      self.inner.server.lock().unwrap().key_id = Some("AAECAwQFBgcICQoLDA0ODw".into());
      self.inner.create_key(k, d).await
    }
    async fn waiting(&self) -> Result<Waiting, BackendFailure> {
      self.inner.waiting().await
    }
    async fn erase(&self) -> Result<(), BackendFailure> {
      self.inner.erase().await
    }
    async fn list(&self, after: Option<&str>) -> Result<Page, BackendFailure> {
      self.inner.list(after).await
    }
    async fn put_chat(&self, c: &str, d: &str, b: Option<i64>) -> Result<i64, BackendFailure> {
      self.inner.put_chat(c, d, b).await
    }
    async fn delete_chat(&self, c: &str) -> Result<(), BackendFailure> {
      self.inner.delete_chat(c).await
    }
  }
  let server = cloud();
  let mut loser = device_with(Box::new(LateCreate {
    inner: Memory::new(server.clone()),
  }));
  loser.sync.cycle().await.unwrap();
  assert!(loser.sync.locked);
  assert!(loser.sync.key.is_none(), "the loser drops its key");
  assert_eq!(
    server.lock().unwrap().key_id.as_deref(),
    Some("AAECAwQFBgcICQoLDA0ODw")
  );
}

#[tokio::test]
async fn the_newer_copy_wins_and_a_turn_running_here_keeps_its_own() {
  let server = cloud();
  let first = chat_at("Plan a trip", 10);
  let id = first.id.clone();
  let (mut a, mut b) = pair_with(&server, first).await;

  // Both change it; B's change is later, A's goes up first.
  a.phone.edit(&id, "A's title", 20);
  b.phone.edit(&id, "B's title", 30);
  a.sync.cycle().await.unwrap();
  b.sync.cycle().await.unwrap();
  a.sync.cycle().await.unwrap();
  assert_eq!(a.phone.chat(&id).unwrap().title, "B's title");
  assert_eq!(b.phone.chat(&id).unwrap().title, "B's title");

  // An upload that conflicts with an older copy tries again over it.
  b.phone.edit(&id, "B again", 50);
  a.phone.edit(&id, "A older", 40);
  a.sync.cycle().await.unwrap();
  let before = requests(&server, "put_chat");
  b.sync.push_only().await.unwrap();
  assert_eq!(
    requests(&server, "put_chat") - before,
    2,
    "409, then over it"
  );
  a.sync.cycle().await.unwrap();
  assert_eq!(a.phone.chat(&id).unwrap().title, "B again");

  // A newer copy does not replace a turn that runs here.
  a.phone.running.lock().unwrap().insert(id.clone());
  b.phone.edit(&id, "B while A works", 70);
  b.sync.cycle().await.unwrap();
  a.phone.edit(&id, "A working", 60);
  // Ten seconds since A's last upload.
  a.sync.last_upload.clear();
  a.sync.cycle().await.unwrap();
  assert_eq!(a.phone.chat(&id).unwrap().title, "A working");
  let server_copy = data_of(&server, &id).unwrap();
  let opened = super::crypto::open_chat(a.sync.key.as_ref().unwrap(), &id, &server_copy).unwrap();
  let on_server: Chat = serde_json::from_slice(&opened).unwrap();
  assert_eq!(on_server.title, "A working");
  assert_eq!(on_server.profile_name.as_deref(), Some("Travel"));
}

#[tokio::test]
async fn a_delete_reaches_every_device_and_always_wins() {
  let server = cloud();
  let first = chat_at("Check the weather", 10);
  let id = first.id.clone();
  let (mut a, mut b) = pair_with(&server, first).await;
  b.phone.running.lock().unwrap().insert(id.clone());

  // Deleted on A while offline: the delete waits, then goes.
  a.phone.remove(&id).await;
  a.deletes.add(&id);
  server.lock().unwrap().offline = true;
  assert!(a.sync.cycle().await.is_err());
  assert!(a.deletes.contains(&id));
  server.lock().unwrap().offline = false;
  a.sync.cycle().await.unwrap();
  assert!(!a.deletes.contains(&id));

  // B removes it and stops its turn.
  b.sync.cycle().await.unwrap();
  assert!(b.phone.chat(&id).is_none());
  assert_eq!(*b.phone.removed.lock().unwrap(), vec![id.clone()]);
  assert!(b.phone.listed.load(Ordering::SeqCst) > 0);
  assert!(live_ids(&server.lock().unwrap()).is_empty());

  // An edit made before B saw the delete gets 410 and goes too.
  let second = chat_at("Second", 20);
  let second_id = second.id.clone();
  a.phone.put(second);
  a.sync.cycle().await.unwrap();
  b.sync.cycle().await.unwrap();
  a.phone.remove(&second_id).await;
  a.deletes.add(&second_id);
  a.sync.cycle().await.unwrap();
  b.phone.edit(&second_id, "Edited too late", 30);
  b.sync.push_only().await.unwrap();
  assert!(b.phone.chat(&second_id).is_none());
  assert!(live_ids(&server.lock().unwrap()).is_empty());

  // A delete for a chat the server never had leaves a tombstone, so a late
  // first upload loses.
  let mut c = device(&server);
  let late = chat_at("Late", 40);
  let late_id = late.id.clone();
  Memory::new(server.clone())
    .delete_chat(&late_id)
    .await
    .unwrap();
  c.phone.put(late);
  c.sync.cycle().await.unwrap();
  let_in(&a, &mut c);
  c.sync.cycle().await.unwrap();
  assert!(c.phone.chat(&late_id).is_none());
}

#[tokio::test]
async fn a_full_pass_deletes_the_synced_chats_the_server_no_longer_has() {
  let server = cloud();
  server.lock().unwrap().page = 2;
  let mut a = device(&server);
  let chats: Vec<Chat> = (0..5).map(|n| chat_at(&format!("Chat {n}"), n)).collect();
  for chat in &chats {
    a.phone.put(chat.clone());
  }
  a.sync.cycle().await.unwrap();
  assert_eq!(server.lock().unwrap().live(), 5);

  // B reads all five over three pages.
  let mut b = device(&server);
  b.sync.cycle().await.unwrap();
  let_in(&a, &mut b);
  b.sync.cycle().await.unwrap();
  assert_eq!(b.phone.ids().len(), 5);

  // A tombstone purged after its time: an older cursor resets.
  let gone = chats[2].id.clone();
  {
    let mut s = server.lock().unwrap();
    s.chats.remove(&gone);
    s.rev += 1;
    s.purged_rev = s.rev;
  }
  let unsynced = chat_at("Only on B", 99);
  b.phone.put(unsynced.clone());
  b.sync.cycle().await.unwrap();
  assert!(b.phone.chat(&gone).is_none());
  assert_eq!(b.phone.ids().len(), 5, "four kept, one new");
  assert!(b.sync.state.cursor.is_some());
  assert!(live_ids(&server.lock().unwrap()).contains(&unsynced.id));
}

#[tokio::test]
async fn an_upload_of_a_chat_the_server_lost_deletes_it_here() {
  let server = cloud();
  let first = chat_at("Lost", 10);
  let id = first.id.clone();
  let (mut a, _b) = pair_with(&server, first).await;
  server.lock().unwrap().chats.remove(&id);
  a.phone.edit(&id, "Edited", 20);
  a.sync.push_only().await.unwrap();
  assert!(a.phone.chat(&id).is_none());
}

#[tokio::test]
async fn a_running_turn_uploads_at_most_every_ten_seconds() {
  let server = cloud();
  let mut a = device(&server);
  let chat = chat_at("Working", 10);
  let id = chat.id.clone();
  a.phone.put(chat);
  a.phone.running.lock().unwrap().insert(id.clone());
  a.sync.cycle().await.unwrap();
  assert_eq!(requests(&server, "put_chat"), 1, "a new chat goes at once");
  a.phone.edit(&id, "Step 1", 11);
  a.sync.push_only().await.unwrap();
  a.phone.edit(&id, "Step 2", 12);
  a.sync.push_only().await.unwrap();
  assert_eq!(requests(&server, "put_chat"), 1);
  assert!(a.sync.next_due.is_some());

  // The turn ends: the chat goes at once.
  a.phone.running.lock().unwrap().remove(&id);
  a.phone.edit(&id, "Done", 13);
  a.sync.push_only().await.unwrap();
  assert_eq!(requests(&server, "put_chat"), 2);
  a.sync.push_only().await.unwrap();
  assert_eq!(requests(&server, "put_chat"), 2, "nothing changed");
}

#[tokio::test]
async fn erase_unlocks_and_the_old_synced_chats_go_from_every_device() {
  let server = cloud();
  let old = chat_at("Synced under the first key", 10);
  let old_id = old.id.clone();
  let mut a = device(&server);
  a.phone.put(old);
  a.sync.cycle().await.unwrap();

  // C cannot unlock (A is away) and erases.
  let mut c = device(&server);
  let mine = chat_at("Made on C", 20);
  let mine_id = mine.id.clone();
  c.phone.put(mine);
  c.sync.cycle().await.unwrap();
  assert!(c.sync.locked);
  c.sync.start_over().await.unwrap();
  c.sync.cycle().await.unwrap();
  assert!(!c.sync.locked);
  assert_eq!(
    live_ids(&server.lock().unwrap()),
    [mine_id.clone()].into_iter().collect()
  );

  // A finds another key and asks its person. It has its code for the new one.
  a.sync.cycle().await.unwrap();
  assert!(a.sync.locked && a.sync.replaced);
  assert!(
    a.phone.chat(&old_id).is_some(),
    "kept until the person says so"
  );
  let a_id = a.sync.device_id.clone();
  assert!(
    server.lock().unwrap().devices.contains_key(&a_id),
    "the erase removed it, and only a registered device can show a code"
  );
  let_in(&c, &mut a);
  a.sync.cycle().await.unwrap();
  assert!(!a.sync.locked && !a.sync.replaced);
  assert!(a.phone.chat(&old_id).is_none(), "erased everywhere");
  assert!(a.phone.chat(&mine_id).is_some());
}

/// To take a computer out, this one starts again. It reads first what the others
/// wrote, so nothing is lost with the erase.
#[tokio::test]
async fn starting_again_keeps_what_another_computer_wrote_last() {
  let server = cloud();
  let first = chat_at("Shared", 10);
  let id = first.id.clone();
  let (mut a, mut b) = pair_with(&server, first).await;
  b.phone.edit(&id, "Written on B", 20);
  let late = chat_at("Made on B", 21);
  b.phone.put(late.clone());
  b.sync.cycle().await.unwrap();

  let old = a.sync.key.clone();
  a.sync.start_over().await.unwrap();
  a.sync.cycle().await.unwrap();
  assert_ne!(a.sync.key, old, "the removed one has the old key only");
  assert_eq!(a.phone.chat(&id).unwrap().title, "Written on B");
  assert!(a.phone.chat(&late.id).is_some());
  assert_eq!(server.lock().unwrap().live(), 2);
  b.sync.cycle().await.unwrap();
  assert!(b.sync.replaced, "and shows a code");
}

/// Whoever has a session can erase the key and make one, for as many devices as
/// they like.
#[tokio::test]
async fn a_stolen_session_that_erases_the_key_and_makes_one_gets_nothing() {
  let server = cloud();
  let mut a = device(&server);
  let mine = chat_at("The balance of the harbour account", 10);
  a.phone.put(mine.clone());
  a.sync.cycle().await.unwrap();
  let own = a.sync.key.clone().unwrap();

  let thief = Memory::new(server.clone());
  thief.erase().await.unwrap();
  let theirs = ChatKey::mint();
  thief.create_key(&theirs.id, "thief").await.unwrap();
  a.phone.put(chat_at("Written after the theft", 20));
  for _ in 0..3 {
    a.sync.cycle().await.unwrap();
    a.sync.push_only().await.unwrap();
  }
  assert!(a.sync.replaced && a.sync.locked);
  assert_eq!(a.sync.key.as_ref(), Some(&own), "it keeps its own key");
  assert_eq!(server.lock().unwrap().live(), 0, "nothing goes up");
  assert!(a.phone.chat(&mine.id).is_some(), "and nothing is lost here");

  // The person keeps what is here: a new key of this computer, all goes up.
  a.sync.start_over().await.unwrap();
  a.sync.cycle().await.unwrap();
  assert!(!a.sync.locked && !a.sync.replaced);
  assert_eq!(server.lock().unwrap().live(), 2);
}

/// The server shows the old key again, after this computer said that it was
/// replaced. A restart changes nothing either: only the person ends that.
#[tokio::test]
async fn an_old_key_that_comes_back_is_not_believed() {
  let dir = tempfile::tempdir().unwrap();
  let files = || super::syncer::Files {
    dir: dir.path().join("agent_chat_sync"),
  };
  let server = cloud();
  let phone = Arc::new(Phone::default());
  phone.put(chat_at("Mine", 10));
  let open = || {
    let deletes = Arc::new(Deletes::in_memory());
    let remote = Box::new(Memory::new(server.clone()));
    Syncer::new("acct", remote, phone.clone(), deletes, Some(files()))
  };
  let mut a = open();
  a.cycle().await.unwrap();
  let own = server.lock().unwrap().key_id.clone();
  server.lock().unwrap().key_id = Some("AAECAwQFBgcICQoLDA0ODw".into());
  a.cycle().await.unwrap();
  assert!(a.replaced);
  server.lock().unwrap().key_id = own;
  a.cycle().await.unwrap();
  assert!(a.replaced && a.locked);
  let mut again = open();
  again.cycle().await.unwrap();
  assert!(again.replaced && again.locked, "after a restart too");
  again.start_over().await.unwrap();
  again.cycle().await.unwrap();
  assert!(!again.replaced && !again.locked);
}

/// After an erase the computer that has the tasks makes the next key. A new one
/// without them waits for it, or both would show a code and nobody could type
/// one.
#[tokio::test]
async fn a_computer_without_the_tasks_makes_no_key_after_an_erase() {
  let server = cloud();
  let mut b = device(&server);
  b.phone.may_not_make_a_key.store(true, Ordering::SeqCst);
  b.phone.put(chat_at("Written on the new computer", 10));
  b.sync.cycle().await.unwrap();
  assert!(b.sync.locked && !b.sync.replaced);
  assert_eq!(server.lock().unwrap().key_id, None);
  // "Start new" is the person's word.
  b.sync.start_over().await.unwrap();
  b.sync.cycle().await.unwrap();
  assert!(!b.sync.locked);
}

/// Donut stops at each step of a new start, or an answer gets lost. The account
/// starts with the key that was made before the erase, and with no other: the
/// signing key of this computer came with it.
#[tokio::test]
async fn a_new_start_that_is_interrupted_ends_with_its_own_key() {
  for stops_at in ["erase", "erased", "create_key", "held"] {
    let dir = tempfile::tempdir().unwrap();
    let files = || super::syncer::Files {
      dir: dir.path().join("agent_chat_sync"),
    };
    let server = cloud();
    let phone = Arc::new(Phone::default());
    phone.put(chat_at("Mine", 10));
    let open = || {
      let deletes = Arc::new(Deletes::in_memory());
      let remote = Box::new(Memory::new(server.clone()));
      Syncer::new("acct", remote, phone.clone(), deletes, Some(files()))
    };
    let mut a = open();
    a.cycle().await.unwrap();
    // From here on it may make no key by itself.
    phone.may_not_make_a_key.store(true, Ordering::SeqCst);
    if stops_at == "erase" {
      // The server did it, and this device never heard that.
      server.lock().unwrap().fails = Some((stops_at.into(), Failure::AnswerLost));
      assert!(a.start_over().await.is_err());
      assert!(a.key.is_some());
    } else {
      a.start_over().await.unwrap();
    }
    let next = phone.next_key("acct").unwrap();
    match stops_at {
      "create_key" => {
        server.lock().unwrap().fails = Some((stops_at.into(), Failure::AnswerLost));
        assert!(a.cycle().await.is_err());
        assert!(a.key.is_none());
      }
      "held" => {
        a.cycle().await.unwrap();
        // It held the key, and did not come to the one that signs.
        phone.counted.lock().unwrap().clear();
        *phone.next.lock().unwrap() = Some(next.clone());
      }
      _ => {}
    }
    let mut again = open();
    again.cycle().await.unwrap();
    assert!(!again.locked, "{stops_at}");
    assert_eq!(again.key.as_ref(), Some(&next), "{stops_at}");
    assert_eq!(*phone.counted.lock().unwrap(), [next], "{stops_at}");
    assert!(phone.next_key("acct").is_none());
    assert_eq!(phone.voided.load(Ordering::SeqCst), 0, "{stops_at}");
    assert!(!again.replaced, "{stops_at}: nobody else erased it");
    assert_eq!(server.lock().unwrap().live(), 1);
  }
}

/// The new key counts when it is on the disk. Before that a restart would lose
/// it, with everything that goes up under it.
#[tokio::test]
async fn a_new_key_that_could_not_be_saved_does_not_count_yet() {
  let dir = tempfile::tempdir().unwrap();
  let folder = dir.path().join("agent_chat_sync");
  let server = cloud();
  let phone = Arc::new(Phone::default());
  phone.put(chat_at("Mine", 10));
  let mut a = Syncer::new(
    "acct",
    Box::new(Memory::new(server.clone())),
    phone.clone(),
    Arc::new(Deletes::in_memory()),
    Some(super::syncer::Files {
      dir: folder.clone(),
    }),
  );
  a.cycle().await.unwrap();
  a.start_over().await.unwrap();
  let next = phone.next_key("acct").unwrap();
  // A file where the folder was.
  std::fs::remove_dir_all(&folder).unwrap();
  std::fs::write(&folder, "").unwrap();
  a.cycle().await.unwrap();
  assert_eq!(a.key.as_ref(), Some(&next));
  assert!(a.unsaved && phone.counted.lock().unwrap().is_empty());
  assert_eq!(phone.next_key("acct").as_ref(), Some(&next));

  std::fs::remove_file(&folder).unwrap();
  a.cycle().await.unwrap();
  assert!(!a.unsaved);
  assert_eq!(*phone.counted.lock().unwrap(), [next]);
}

/// The erase got no answer, the server still had the old key at the next look,
/// and carried the erase out after that. From the look that sees it on, this
/// device doubts what others signed.
#[tokio::test]
async fn an_erase_that_comes_late_is_seen_as_one_of_somebody_else() {
  let server = cloud();
  let mut a = device(&server);
  a.phone.put(chat_at("Mine", 10));
  a.sync.cycle().await.unwrap();
  let own = a.sync.key.clone();
  let doubts = |a: &Device| a.phone.doubts.load(Ordering::SeqCst);

  server.lock().unwrap().fails = Some(("erase".into(), Failure::NotThere));
  assert!(a.sync.start_over().await.is_err());
  assert!(
    a.phone.next_key("acct").is_some(),
    "until the server is asked"
  );
  a.sync.cycle().await.unwrap();
  assert!(a.phone.next_key("acct").is_none() && doubts(&a) == 0);
  assert_eq!(a.sync.key, own, "all is as before");

  Memory::new(server.clone()).erase().await.unwrap();
  a.sync.cycle().await.unwrap();
  assert!(a.sync.replaced, "it asks its person");
  assert_eq!(doubts(&a), 1);
  a.sync.cycle().await.unwrap();
  assert_eq!(doubts(&a), 2, "also when Donut stopped after the first");
  a.sync.start_over().await.unwrap();
  let before = doubts(&a);
  a.sync.cycle().await.unwrap();
  assert!(!a.sync.replaced);
  assert_eq!(doubts(&a), before, "the new keys end it");
}

/// The server names another key, and the request after that fails. This device
/// knows enough to believe nothing of the old key any more.
#[tokio::test]
async fn a_replaced_key_is_seen_also_when_the_next_request_fails() {
  let server = cloud();
  let mut a = device(&server);
  a.phone.put(chat_at("Mine", 10));
  a.sync.cycle().await.unwrap();
  server.lock().unwrap().key_id = Some(ChatKey::mint().id);
  server.lock().unwrap().fails = Some(("register".into(), Failure::NotThere));
  assert!(a.sync.cycle().await.is_err());
  assert!(
    server.lock().unwrap().fails.is_none(),
    "it was the one that failed"
  );
  assert!(a.sync.replaced && a.sync.locked);
  assert_eq!(a.phone.doubts.load(Ordering::SeqCst), 1);
  // The next look registers, because the last one could not.
  let before = requests(&server, "register");
  a.sync.cycle().await.unwrap();
  assert_eq!(requests(&server, "register"), before + 1);

  // A new account whose first request fails has nothing to wait for.
  let server = cloud();
  server.lock().unwrap().fails = Some(("register".into(), Failure::NotThere));
  let mut new = device(&server);
  assert!(new.sync.cycle().await.is_err());
  assert!(!new.sync.locked);
  new.sync.cycle().await.unwrap();
  assert!(new.sync.key.is_some());
}

/// The first request after a restart fails. What was on the disk still counts,
/// so the replaced key is not taken for the account's, and no signature counts.
#[tokio::test]
async fn a_replaced_key_stays_locked_after_a_restart_without_a_network() {
  let dir = tempfile::tempdir().unwrap();
  let server = cloud();
  let phone = Arc::new(Phone::default());
  let open = || {
    let deletes = Arc::new(Deletes::in_memory());
    let remote = Box::new(Memory::new(server.clone()));
    let files = super::syncer::Files {
      dir: dir.path().join("agent_chat_sync"),
    };
    Syncer::new("acct", remote, phone.clone(), deletes, Some(files))
  };
  let mut a = open();
  a.cycle().await.unwrap();
  let own = open();
  assert!(own.key.is_some());
  assert_eq!(own.key_that_counts(), a.key, "nobody replaced it");

  server.lock().unwrap().key_id = Some(ChatKey::mint().id);
  a.cycle().await.unwrap();
  assert!(a.replaced);
  let mut again = open();
  assert_eq!(again.key_that_counts(), None, "before the first request");
  server.lock().unwrap().offline = true;
  assert!(again.cycle().await.is_err());
  assert_eq!(again.key_that_counts(), None, "and after it failed");
  assert!(again.key.is_some() && again.replaced && again.locked);
}

/// Between two looks at the key a chat changes. The server refuses it under the
/// old key, and this device knows from that.
#[tokio::test]
async fn an_upload_under_a_replaced_key_is_refused_and_tells_of_the_new_one() {
  let server = cloud();
  let mut a = device(&server);
  let mine = chat_at("Mine", 10);
  a.phone.put(mine.clone());
  a.sync.cycle().await.unwrap();
  let thief = Memory::new(server.clone());
  thief.erase().await.unwrap();
  let theirs = ChatKey::mint();
  thief.create_key(&theirs.id, "thief").await.unwrap();

  a.phone.edit(&mine.id, "Written after that", 20);
  a.sync.push_only().await.unwrap();
  assert_eq!(server.lock().unwrap().live(), 0, "nothing goes up");
  assert!(a.sync.replaced && a.sync.locked);
  assert_eq!(a.phone.doubts.load(Ordering::SeqCst), 1);
  assert!(a.phone.chat(&mine.id).is_some(), "and nothing is lost here");
}

/// Nobody replaced anything, so nothing is doubted.
#[tokio::test]
async fn a_device_without_a_network_or_without_its_key_doubts_nothing() {
  let server = cloud();
  let (mut a, _b) = pair_with(&server, chat_at("Shared", 10)).await;
  server.lock().unwrap().offline = true;
  assert!(a.sync.cycle().await.is_err());
  assert!(!a.sync.replaced);
  server.lock().unwrap().offline = false;
  a.sync.cycle().await.unwrap();
  // Somebody else was signed in here for a time: the key is gone, and the
  // account still has it.
  let mut again = device(&server);
  again.sync.cycle().await.unwrap();
  assert!(again.sync.locked && !again.sync.replaced);
  for device in [&a, &again] {
    assert_eq!(device.phone.doubts.load(Ordering::SeqCst), 0);
  }
}

/// A server that says no changes nothing. After that an erase is somebody
/// else's, and this device asks.
#[tokio::test]
async fn a_new_start_that_was_refused_changes_nothing() {
  let server = cloud();
  let mut a = device(&server);
  a.phone.put(chat_at("Mine", 10));
  a.sync.cycle().await.unwrap();
  let own = a.sync.key.clone();
  server.lock().unwrap().fails = Some(("erase".into(), Failure::Refused(403)));
  assert!(a.sync.start_over().await.is_err());
  a.sync.cycle().await.unwrap();
  assert_eq!(a.phone.voided.load(Ordering::SeqCst), 1, "it is over");
  assert!(a.phone.next_key("acct").is_none());
  assert_eq!(a.sync.key, own);
  Memory::new(server.clone()).erase().await.unwrap();
  a.sync.cycle().await.unwrap();
  assert!(a.sync.replaced, "it asks its person");
  assert_eq!(a.sync.key, own);
  assert_eq!(server.lock().unwrap().key_id, None);
}

#[tokio::test]
async fn an_erase_that_nobody_followed_with_a_key_asks_too() {
  let server = cloud();
  let mut a = device(&server);
  a.phone.put(chat_at("Kept", 10));
  a.sync.cycle().await.unwrap();
  Memory::new(server.clone()).erase().await.unwrap();
  a.sync.cycle().await.unwrap();
  assert!(a.sync.replaced);
  assert_eq!(server.lock().unwrap().key_id, None, "no key by itself");
  assert_eq!(a.phone.ids().len(), 1, "and nothing is lost here");
}

#[tokio::test]
async fn a_chat_too_large_goes_up_trimmed_and_stays_whole_here() {
  let server = cloud();
  let mut a = device(&server);
  let mut chat = chat_at("Long", 10);
  for turn in 1..6u64 {
    add_turn(&mut chat, &format!("Turn {turn}"), 10 + turn);
  }
  for (n, turn) in chat.turns.iter_mut().enumerate() {
    turn.task.status = TaskStatus::Done;
    for index in 0..60 {
      turn.task.steps.push_back(step(index * 100 + n as u64));
    }
  }
  let id = chat.id.clone();
  // A server that takes less than the whole chat: it answers 413.
  let whole = fit(
    &super::crypto::ChatKey::mint(),
    chat.clone().into(),
    usize::MAX,
  )
  .unwrap();
  server.lock().unwrap().max_bytes = whole.len() * 6 / 10;
  a.phone.put(chat.clone());
  a.sync.cycle().await.unwrap();
  let data = data_of(&server, &id).expect("a trimmed copy went up");
  assert!(requests(&server, "put_chat") > 1);
  let opened = super::crypto::open_chat(a.sync.key.as_ref().unwrap(), &id, &data).unwrap();
  let uploaded: Chat = serde_json::from_slice(&opened).unwrap();
  assert_eq!(uploaded.turns.len(), 6);
  assert!(
    uploaded.turns[0].task.steps.is_empty(),
    "the oldest turn lost its steps"
  );
  assert_eq!(
    a.phone.chat(&id).unwrap().turns[0].task.steps.len(),
    60,
    "the local chat keeps them"
  );
}

#[test]
fn trimming_takes_old_steps_then_old_turns() {
  let key = super::crypto::ChatKey::mint();
  let mut chat = chat_at("Trim", 1);
  for turn in 1..4u64 {
    add_turn(&mut chat, &format!("Turn {turn}"), turn);
  }
  for turn in &mut chat.turns {
    for index in 0..40 {
      turn.task.steps.push_back(step(index));
    }
  }
  let whole = fit(&key, chat.clone().into(), usize::MAX).unwrap();
  let open = |data: &str| -> Chat {
    serde_json::from_slice(&super::crypto::open_chat(&key, &chat.id, data).unwrap()).unwrap()
  };
  assert_eq!(open(&whole).turns[0].task.steps.len(), 40);
  let trimmed = open(&fit(&key, chat.clone().into(), whole.len() - 1).unwrap());
  assert!(trimmed.turns[0].task.steps.is_empty());
  assert_eq!(
    trimmed.turns[3].task.steps.len(),
    40,
    "the newest turn last"
  );
  assert!(fit(&key, chat.into(), 10).is_none());
}

#[test]
fn the_merge_rule() {
  assert_eq!(merge(None, 20, false), Merge::Take);
  assert_eq!(merge(Some(20), 20, false), Merge::Same);
  assert_eq!(merge(Some(20), 30, false), Merge::Take);
  assert_eq!(merge(Some(20), 30, true), Merge::Keep);
  assert_eq!(merge(Some(20), 10, false), Merge::Keep);
}

#[test]
fn a_task_goes_up_as_a_record_of_its_own_and_gets_smaller_when_it_must() {
  let mut task = crate::agent_tasks::batch::Batch::new(
    "66666666-6666-4666-8666-666666666666".into(),
    serde_json::from_value(serde_json::json!({
      "prompt": "Read the orders", "startUrl": null, "autonomy": "ask", "maxCredits": null,
      "headless": false, "brief": {},
    }))
    .unwrap(),
    vec!["p1".into(), "p2".into()],
    2,
    5,
  );
  for (n, each) in task.tasks.iter_mut().enumerate() {
    each.status = TaskStatus::Done;
    each.steps.extend((0..60).map(step));
    let rows: Vec<_> = (0..200)
      .map(|row| serde_json::json!({ "Order": row * n }))
      .collect();
    each.data = Some(serde_json::Value::Array(rows));
  }
  let doc = || Doc::Task(Box::new(task.clone()));
  let key = super::crypto::ChatKey::mint();
  let open = |data: &str| {
    let json = super::crypto::open_chat(&key, &task.id, data).unwrap();
    match Doc::read(&json).unwrap() {
      Doc::Task(task) => *task,
      other => panic!("{other:?}"),
    }
  };
  let whole = fit(&key, doc(), usize::MAX).unwrap();
  assert_eq!(open(&whole).tasks[1].steps.len(), 60);
  assert_eq!(open(&whole).order.prompt, "Read the orders");
  let less = open(&fit(&key, doc(), whole.len() - 1).unwrap());
  assert_eq!(less.tasks[1].steps.len(), 10, "the newest steps stay");
  assert_eq!(less.tasks[1].steps[9].index, Some(59));
  assert!(!less.tasks[1].data_more);
  let mut bare = doc();
  for round in 0..5 {
    assert!(bare.shrink(round));
  }
  let Doc::Task(bare) = bare else { panic!() };
  assert_eq!(bare.tasks[0].steps.len(), 0);
  assert_eq!(
    bare.tasks[0]
      .data
      .as_ref()
      .unwrap()
      .as_array()
      .unwrap()
      .len(),
    20
  );
  assert!(
    bare.tasks[0].data_more,
    "the page says that there were more"
  );
  assert!(fit(&key, doc(), 10).is_none());
  assert!(Doc::read(br#"{"kind":"something new","id":"x"}"#).is_none());
}

#[test]
fn a_listing_reads_as_the_server_sends_it() {
  let page: Page = serde_json::from_str(
    r#"{"chats":[{"id":"a","rev":3,"data":"v1.x"},{"id":"b","rev":4,"data":null}],"cursor":"1.4","more":false,"reset":true}"#,
  )
  .unwrap();
  assert_eq!(
    page.chats[1],
    Item {
      id: "b".into(),
      rev: 4,
      data: None
    }
  );
  assert!(page.reset);
  let failure = crate::cloud_errors::classify(
    409,
    r#"{"code":"CHAT_CHANGED","rev":null,"data":null}"#,
    super::remote::CODES,
  );
  assert_eq!(failure.code, "CHAT_CHANGED");
  assert!(!failure.params.contains_key("rev"));
  let failure = crate::cloud_errors::classify(
    409,
    r#"{"code":"CHAT_CHANGED","rev":12,"data":"v1.k.n.s"}"#,
    super::remote::CODES,
  );
  assert_eq!(failure.params.get("rev").map(String::as_str), Some("12"));
  assert_eq!(
    failure.params.get("data").map(String::as_str),
    Some("v1.k.n.s")
  );
}

#[tokio::test]
async fn the_key_survives_a_restart_sealed_and_another_account_starts_over() {
  let dir = tempfile::tempdir().unwrap();
  let _guard = crate::app_dirs::set_test_data_dir(dir.path().to_path_buf());
  let files = || super::syncer::Files {
    dir: dir.path().join("agent_chat_sync"),
  };
  let server = cloud();
  let phone = Arc::new(Phone::default());
  phone.put(chat_at("Kept", 10));
  let deletes = Arc::new(Deletes::in_file(files().deletes()));
  let open = |account: &str| {
    Syncer::new(
      account,
      Box::new(Memory::new(server.clone())),
      phone.clone(),
      deletes.clone(),
      Some(files()),
    )
  };
  let mut first = open("acct");
  first.cycle().await.unwrap();
  let key = first.key.clone().unwrap();
  deletes.add("55555555-5555-4555-8555-555555555555");

  let again = open("acct");
  assert_eq!(again.device_id, first.device_id);
  assert_eq!(again.key.as_ref(), Some(&key));
  assert_eq!(again.state, first.state);
  assert!(Deletes::in_file(files().deletes()).contains("55555555-5555-4555-8555-555555555555"));
  let sealed = std::fs::read(files().dir.join("key.dat")).unwrap();
  let needle = key.key_b64();
  assert!(
    !sealed.windows(needle.len()).any(|w| w == needle.as_bytes()),
    "the key is sealed on disk"
  );

  let other = open("someone-else");
  assert_ne!(other.device_id, first.device_id);
  assert!(other.key.is_none());
  assert_eq!(other.state, Default::default());
  assert!(deletes.list().is_empty());
}

#[test]
fn a_turn_running_on_another_device_does_not_run_here() {
  let mut chat = chat_at("Remote", 1);
  chat.turns[0].task.status = TaskStatus::Running;
  assert!(super::runs_here(&chat));
  super::foreign().insert(chat.id.clone(), chat.turns[0].id.clone());
  assert!(!super::runs_here(&chat));
  add_turn(&mut chat, "Then this", 2);
  assert!(super::runs_here(&chat), "a turn started here");
  super::foreign().remove(&chat.id);
}
