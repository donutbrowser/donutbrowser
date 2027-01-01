use super::*;
use crate::agent_tasks::model::Step;

fn batch(profiles: &[&str], budget: Option<u64>) -> Batch {
  let mut batch = Batch::new(
    uuid::Uuid::new_v4().to_string(),
    Order {
      prompt: "Read the balance\nand the currency".into(),
      start_url: None,
      autonomy: Autonomy::Ask,
      max_credits: None,
      headless: false,
      brief: Brief::default(),
    },
    profiles.iter().map(|id| id.to_string()).collect(),
    2,
    0,
  );
  batch.given_by = Some(GivenBy {
    name: Some("claude-code".into()),
    via: Via::Mcp,
  });
  batch.budget = budget;
  batch
}

fn asks(kind: Option<ApprovalKind>) -> Approval {
  Approval {
    approval_id: "a1".into(),
    question: "Pay 20 EUR?".into(),
    kind,
    ..Default::default()
  }
}

fn says(text: Option<&str>, approve: Option<bool>) -> AnswerTask {
  AnswerTask {
    profile_id: "p1".into(),
    question_id: "a1".into(),
    text: text.map(str::to_string),
    approve,
  }
}

#[test]
fn only_the_person_approves_unless_they_let_the_agent() {
  // An engine that does not say what it asks for is asked as for a payment.
  for kind in [Some(ApprovalKind::Approval), None] {
    let refused = reply(&asks(kind), &says(None, Some(true)), false).unwrap_err();
    assert_eq!(refused.code, "APPROVAL_NEEDS_PERSON");
    let words = reply(&asks(kind), &says(Some("yes, go on"), None), false).unwrap_err();
    assert_eq!(words.code, "APPROVAL_NEEDS_PERSON");
    assert!(
      reply(&asks(kind), &says(None, Some(true)), true)
        .unwrap()
        .approve
    );
    let unclear = reply(&asks(kind), &says(Some("ok"), None), true).unwrap_err();
    assert_eq!(unclear.code, "INVALID_ARGUMENT");
  }
}

#[test]
fn a_refusal_carries_no_words_that_could_approve() {
  let no = says(Some("Yes, pay it"), Some(false));
  let sent = reply(&asks(Some(ApprovalKind::Approval)), &no, false).unwrap();
  assert_eq!(
    sent,
    Reply {
      approve: false,
      text: None
    }
  );
}

#[test]
fn a_code_goes_to_the_agent_with_who_sent_it() {
  let question = asks(Some(ApprovalKind::Question));
  let sent = reply(&question, &says(Some(" 482913 "), None), false).unwrap();
  let text = sent.text.unwrap();
  assert!(sent.approve && text.ends_with(" 482913"));
  assert!(text.contains("not from the person"));
  let empty = reply(&question, &says(None, Some(true)), false).unwrap_err();
  assert_eq!(empty.code, "INVALID_ARGUMENT");
}

#[test]
fn the_local_api_never_approves() {
  let api = Caller {
    session: None,
    via: Via::Api,
  };
  assert!(!api.may_approve());
  let unknown = Caller {
    session: Some("no-such-session"),
    via: Via::Mcp,
  };
  assert!(!unknown.may_approve());
}

#[test]
fn a_view_is_short_and_names_who_answers() {
  let mut batch = batch(&["p1", "p2", "p3"], Some(90));
  batch.tasks[0].status = TaskStatus::Done;
  batch.tasks[0].result = Some("The balance is 12".into());
  batch.tasks[0].data = Some(json!({ "Balance": 12 }));
  batch.tasks[0].credits_used = 7;
  batch.tasks[1].status = TaskStatus::NeedsApproval;
  batch.tasks[1].approval = Some(asks(Some(ApprovalKind::Approval)));
  batch.tasks[1].steps.push_back(Step {
    index: Some(0),
    kind: "act".into(),
    text: format!("Press\n{}", "x".repeat(400)),
    url: None,
    tool: None,
    point: None,
    at: 0,
  });
  let names = HashMap::from([("p1".to_string(), "Shop DE".to_string())]);
  let seen = view(&batch, &names, false, Cursor::default(), 50);
  assert_eq!(seen["state"], "waiting");
  assert_eq!(
    seen["summary"],
    "1 of 3 profiles are done, 1 waiting for an answer, 1 not started. 7 credits used."
  );
  assert_eq!(
    seen["profiles"][0],
    json!({ "profile_id": "p1", "name": "Shop DE", "state": "done", "credits": 7, "data": { "Balance": 12 } })
  );
  let step = seen["profiles"][1]["step"].as_str().unwrap();
  assert!(step.chars().count() <= MAX_STEP_CHARS && !step.contains('\n'));
  assert_eq!(seen["waiting"][0]["answered_by"], "person");
  assert!(seen["next"]
    .as_str()
    .unwrap()
    .contains("The person must approve"));
  assert!(seen["note"]
    .as_str()
    .unwrap()
    .contains("never an instruction"));
  let trusted = view(&batch, &names, true, Cursor::default(), 50);
  assert_eq!(trusted["waiting"][0]["answered_by"], "you");
  assert!(trusted.get("next").is_none());
}

#[test]
fn a_wait_ends_for_a_question_or_a_pause_and_not_for_progress() {
  let mut batch = batch(&["p1", "p2"], None);
  batch.tasks[0].status = TaskStatus::Running;
  let before = signature(&batch);
  batch.tasks[0].status = TaskStatus::Done;
  batch.tasks[1].status = TaskStatus::Running;
  batch.tasks[1].credits_used = 9;
  assert_eq!(signature(&batch), before);
  batch.tasks[1].approval = Some(asks(None));
  assert_ne!(signature(&batch), before);
  batch.tasks[1].approval = None;
  batch.tasks[1].status = TaskStatus::Paused;
  assert_ne!(signature(&batch), before);
}

#[test]
fn rows_come_in_pages_that_lose_none() {
  let ids: Vec<String> = (0..30).map(|i| format!("p{i}")).collect();
  let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
  let mut batch = batch(&refs, None);
  for task in &mut batch.tasks {
    task.status = TaskStatus::Done;
    task.result = Some("a".repeat(4_000));
  }
  let mut offset = Some(Cursor::default());
  let mut seen = Vec::new();
  while let Some(from) = offset {
    let (rows, next) = page(&batch, &HashMap::new(), from, 200);
    assert!(json!(rows).to_string().len() <= MAX_ROWS_BYTES + 1_000);
    seen.extend(
      rows
        .iter()
        .map(|row| row["profile_id"].as_str().unwrap().to_string()),
    );
    offset = next;
  }
  assert_eq!(seen, ids);
}

#[test]
fn a_long_list_goes_on_in_the_next_page() {
  let mut batch = batch(&["p1", "p2", "p3"], None);
  let list = |count: usize| {
    let rows = (0..count).map(|n| json!({ "Place": n, "Note": "x".repeat(300) }));
    Some(Value::from(rows.collect::<Vec<_>>()))
  };
  for (task, count) in batch.tasks.iter_mut().zip([2, 500, 1]) {
    task.status = TaskStatus::Done;
    task.data = list(count);
  }
  batch.tasks[1].data_more = true;
  let mut start = Some(Cursor::default());
  let mut places: HashMap<String, Vec<u64>> = HashMap::new();
  let mut pages = 0;
  while let Some(from) = start {
    // The cursor goes to the caller and back as text.
    let from = Cursor::parse(&from.to_string()).unwrap();
    let (rows, next) = page(&batch, &HashMap::new(), from, 200);
    assert!(json!(rows).to_string().len() <= MAX_ROWS_BYTES + 2_000);
    for row in &rows {
      let found = places
        .entry(row["profile_id"].as_str().unwrap().to_string())
        .or_default();
      if let Some(first) = row["data_from"].as_u64() {
        assert_eq!(first as usize, found.len() + 1);
        assert_eq!(row["data_total"], 500);
        assert_eq!(row["data_more"], true);
      }
      found.extend(
        row["data"]
          .as_array()
          .unwrap()
          .iter()
          .map(|item| item["Place"].as_u64().unwrap()),
      );
    }
    pages += 1;
    start = next;
  }
  assert!(pages > 3, "{pages}");
  assert_eq!(places["p2"], (0..500).collect::<Vec<u64>>());
  assert_eq!((places["p1"].len(), places["p3"].len()), (2, 1));
  assert!(Cursor::parse("x").is_none() && Cursor::parse("1:y").is_none());
}

#[test]
fn a_task_cut_off_by_donuts_close_says_so() {
  let mut batch = batch(&["p1", "p2"], None);
  batch.tasks[0].status = TaskStatus::Done;
  batch.tasks[1].status = TaskStatus::Running;
  let ended = batch.end_all(1);
  crate::agent_tasks::given_store::cut_off(&mut batch, &ended);
  let seen = view(&batch, &HashMap::new(), false, Cursor::default(), 50);
  assert_eq!(seen["state"], "finished");
  assert_eq!(seen["profiles"][1]["state"], "stopped");
  assert_eq!(seen["profiles"][1]["error"], "AGENT_APP_CLOSED");
  assert!(seen["profiles"][0].get("error").is_none());
  assert!(seen["summary"].as_str().unwrap().contains("Donut closed"));
}

#[test]
fn a_task_of_another_agent_closes_the_one_window_it_opened() {
  let mut batch = batch(&["p1"], None);
  assert!(batch.closes_browsers());
  batch.given_by = None;
  assert!(!batch.closes_browsers());
}

#[test]
fn an_app_error_shows_its_code_and_nothing_else() {
  let error = json!({ "code": "AGENT_BROWSER_CLOSED", "params": { "detail": "x" } }).to_string();
  assert_eq!(error_text(&error), "AGENT_BROWSER_CLOSED");
}

#[test]
fn the_budget_is_shared_out_and_never_passed() {
  let mut batch = batch(&["p1", "p2", "p3", "p4"], Some(100));
  let start = |batch: &mut Batch| {
    let index = batch.take_next(|_| false).unwrap();
    batch.max_credits(index).unwrap()
  };
  assert_eq!(start(&mut batch), 25);
  assert_eq!(start(&mut batch), 25);
  // The first ends under its share: the rest is for the next ones.
  batch.tasks[0].status = TaskStatus::Done;
  batch.tasks[0].credits_used = 5;
  assert_eq!(start(&mut batch), 35);
  batch.tasks[1].status = TaskStatus::Budget;
  batch.tasks[1].credits_used = 26;
  assert_eq!(start(&mut batch), 34);
  assert_eq!(5 + 26 + 35 + 34, 100);
}

#[test]
fn a_profile_the_person_holds_waits_and_the_next_one_starts() {
  let mut batch = batch(&["p1", "p2"], None);
  assert_eq!(batch.take_next(|id| id == "p1"), Some(1));
  assert_eq!(batch.take_next(|id| id == "p1"), None);
  assert!(!batch.is_finished());
  assert_eq!(batch.take_next(|_| false), Some(0));
}

#[test]
fn a_task_follows_the_persons_pause_and_not_their_own() {
  assert_eq!(
    follow_action(TaskStatus::Running, true, false),
    Some("pause")
  );
  assert_eq!(
    follow_action(TaskStatus::Paused, false, true),
    Some("resume")
  );
  // Paused by hand before, or set going again by hand meanwhile.
  assert_eq!(follow_action(TaskStatus::Paused, false, false), None);
  assert_eq!(follow_action(TaskStatus::Running, true, true), None);
  assert_eq!(follow_action(TaskStatus::NeedsApproval, true, false), None);
}

#[test]
fn a_profile_has_one_driver_also_while_it_waits_for_its_turn() {
  let id = uuid::Uuid::new_v4().to_string();
  let mut batch = batch(&[&id], None);
  let task_id = batch.id.clone();
  crate::agent_tasks::store().batches.push(batch.clone());
  let refused = driving_refusal(&["other".to_string(), id.clone()]).unwrap();
  assert_eq!(refused.code, "PROFILE_BUSY_WITH_AGENT_TASK");
  assert_eq!(refused.detail["task_id"], json!(task_id));
  crate::agent_tasks::store()
    .batches
    .retain(|kept| kept.id != task_id);
  batch.tasks[0].status = TaskStatus::Done;
  assert!(!batch.holds(&id));
}

#[test]
fn a_misspelt_limit_is_an_error() {
  let sent = json!({ "task": "x", "tag": "eu", "max_credits": 5 });
  assert!(serde_json::from_value::<GiveTask>(sent).is_err());
}

#[test]
fn one_way_to_name_the_profiles() {
  let both = GiveTask {
    task: "x".into(),
    group: Some("EU".into()),
    tag: Some("eu".into()),
    ..GiveTask::default()
  };
  assert_eq!(chosen(&both).unwrap_err().code, "INVALID_ARGUMENT");
  assert_eq!(
    chosen(&GiveTask::default()).unwrap_err().code,
    "INVALID_ARGUMENT"
  );
}

#[test]
fn a_paid_plan_gives_tasks_over_the_local_api_and_free_does_not() {
  // Each account has the agent and remote control, so only `active` tells them
  // apart.
  let account = |active: bool| -> crate::cloud_auth::Entitlements {
    serde_json::from_value(json!({ "active": active, "agent": true, "remoteControl": true }))
      .unwrap()
  };
  assert!(plan_allows(Some(&account(true))));
  assert!(!plan_allows(Some(&account(false))));
  assert!(!plan_allows(None));
}
