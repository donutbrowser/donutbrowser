//! The computer where the person types the digits.

use super::super::cpace::{Confirm, Message, Role, Setup, Share};
use super::{
  bytes, channel, session, share_of, text, Answer, Finish, Hello, Keys, Mailbox, Open, Pace, Party,
  Room, Step, NONCE,
};
use crate::agent_tasks::chat_sync::b64;
use crate::cloud_errors::BackendFailure;
use rand::RngExt;
use std::time::Instant;

/// The other side proved that it shows the digits. It waits for our proof.
pub struct Met {
  id: String,
  run: Confirm,
}

/// Whether the other side has the keys.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Gave {
  Yes,
  /// Somebody else wrote the last word, and nobody was met.
  No,
  /// The cloud took the word and did not say so, or it is away.
  Unknown,
}

impl Met {
  /// Said last, with the keys. The other side believes this computer from then
  /// on.
  pub async fn finish(self, cloud: &dyn Mailbox, keys: &Keys) -> Gave {
    let Some(sealed) = keys.seal(&self.run) else {
      self.refuse(cloud).await;
      return Gave::No;
    };
    let word = text(&Finish {
      tag: b64(&self.run.tag(Role::Initiator)),
      keys: Some(sealed),
    });
    match cloud.write(&self.id, Step::Finish, word.clone()).await {
      Ok(()) => return Gave::Yes,
      Err(e) if matches!(e.status, 404 | 409) => return Gave::No,
      Err(e) => log::warn!("Keys sent, no answer status={} code={}", e.status, e.code),
    }
    // An answer that got lost says nothing about the keys.
    match cloud.read(&self.id).await {
      Ok(said) if said.finish.as_ref() == Some(&word) => Gave::Yes,
      Ok(said) if said.finish.is_some() => Gave::No,
      _ => Gave::Unknown,
    }
  }

  /// The digits were right, and this computer has nothing to give.
  pub async fn refuse(self, cloud: &dyn Mailbox) {
    say_no(cloud, &self.id).await;
  }
}

/// An empty proof. The other side then shows its next code at once, so a person
/// who made a mistake does not type the used one again.
async fn say_no(cloud: &dyn Mailbox, id: &str) {
  let no = text(&Finish::default());
  if let Err(e) = cloud.write(id, Step::Finish, no).await {
    log::debug!("Wrong code not told status={} code={}", e.status, e.code);
  }
}

/// One run with one that shows a code. None: it shows another one.
pub async fn meet(
  cloud: &dyn Mailbox,
  account: &str,
  me: &Party,
  code: &str,
  open: &Open,
  pace: &Pace,
) -> Result<Option<Met>, BackendFailure> {
  let nonce: [u8; NONCE] = rand::rng().random();
  let (Some(session), Some(our_key), Some(their_key)) = (
    session(&open.id, &nonce),
    bytes::<32>(&me.link_key),
    bytes::<32>(&open.link_key),
  ) else {
    return Ok(None);
  };
  if open.device_id == me.id || our_key == their_key {
    return Ok(None);
  }
  let room = Room {
    account,
    kind: open.kind,
  };
  let channel = channel(room, &me.id, &open.device_id);
  let share = Share::new(&Setup {
    password: code.as_bytes(),
    channel: &channel,
    session: &session,
  });
  let public = share.public;
  let hello = text(&Hello {
    computer_id: me.id.clone(),
    link_key: me.link_key.clone(),
    nonce: b64(&nonce),
    share: b64(&public),
  });
  match cloud.write(&open.id, Step::Hello, hello).await {
    Ok(()) => {}
    // Somebody else was first, or it shows a new one now.
    Err(e) if matches!(e.status, 404 | 409) => return Ok(None),
    Err(e) => return Err(e),
  }
  let end = Instant::now() + pace.within;
  let answer = loop {
    if let Some(answer) = cloud.read(&open.id).await?.answer {
      break answer;
    }
    if Instant::now() > end {
      return Ok(None);
    }
    tokio::time::sleep(pace.look).await;
  };
  let proved = || {
    let answer: Answer = serde_json::from_str(&answer).ok()?;
    let theirs = share_of(&answer.share)?;
    let first = Message {
      share: &public,
      data: &our_key,
    };
    let second = Message {
      share: &theirs,
      data: &their_key,
    };
    let run = Confirm::new(&session, Role::Initiator, share, first, second)?;
    let right = run.proves(Role::Responder, &bytes::<64>(&answer.tag)?);
    right.then_some(run)
  };
  let Some(run) = proved() else {
    say_no(cloud, &open.id).await;
    return Ok(None);
  };
  Ok(Some(Met {
    id: open.id.clone(),
    run,
  }))
}
