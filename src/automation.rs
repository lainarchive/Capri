use std::time::Duration;

use chrono::{
    DateTime, Datelike, Duration as ChronoDuration, Local, NaiveDateTime, NaiveTime, TimeZone,
    Weekday,
};
use serde::{Deserialize, Serialize};

use crate::{
    api::{AppState, PostMessage},
    store::{Goal, GoalStatus, Mode, RouteEntry, Store, Thread, now_ms},
};

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum AutomationMode {
    #[default]
    Plan,
    Build,
}

impl From<AutomationMode> for Mode {
    fn from(mode: AutomationMode) -> Self {
        match mode {
            AutomationMode::Plan => Self::Plan,
            AutomationMode::Build => Self::Build,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Automation {
    pub id: String,
    pub name: String,
    pub prompt: String,
    pub bot: String,
    pub schedule: String,
    #[serde(default)]
    pub mode: AutomationMode,
    #[serde(default)]
    pub goal_check: Option<String>,
    #[serde(default)]
    pub memory: Option<String>,
    #[serde(default = "enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub last_run: Option<u64>,
    #[serde(default)]
    pub next_run: Option<u64>,
    #[serde(default)]
    pub last_status: Option<String>,
    #[serde(default)]
    pub last_error: Option<String>,
}

fn enabled() -> bool {
    true
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Schedule {
    Daily(NaiveTime),
    Weekdays(NaiveTime),
    Weekly(Vec<Weekday>, NaiveTime),
    EveryMinutes(u64),
    EveryHours(u64),
}

impl Schedule {
    pub fn parse(input: &str) -> Result<Self, String> {
        let parts = input.split_whitespace().collect::<Vec<_>>();
        match parts.as_slice() {
            ["daily", time] => Ok(Self::Daily(parse_time(time)?)),
            ["weekdays", time] => Ok(Self::Weekdays(parse_time(time)?)),
            ["weekly", days, time] => {
                let mut weekdays = Vec::new();
                for day in days.split(',') {
                    let weekday = parse_weekday(day)?;
                    if !weekdays.contains(&weekday) {
                        weekdays.push(weekday);
                    }
                }
                if weekdays.is_empty() {
                    return Err("A weekly schedule needs at least one weekday.".into());
                }
                Ok(Self::Weekly(weekdays, parse_time(time)?))
            }
            ["every", amount, "minutes"] => {
                let minutes = parse_positive(amount, "minutes")?;
                if minutes < 5 {
                    return Err("Schedules must run at least every 5 minutes.".into());
                }
                Ok(Self::EveryMinutes(minutes))
            }
            ["every", amount, "hours"] => {
                Ok(Self::EveryHours(parse_positive(amount, "hours")?))
            }
            _ => Err("Use daily HH:MM, weekdays HH:MM, weekly mon,wed HH:MM, every N minutes, or every N hours.".into()),
        }
    }
}

fn parse_positive(input: &str, unit: &str) -> Result<u64, String> {
    input
        .parse::<u64>()
        .ok()
        .filter(|value| *value > 0)
        .ok_or_else(|| format!("The {unit} interval must be a positive integer."))
}

fn parse_time(input: &str) -> Result<NaiveTime, String> {
    NaiveTime::parse_from_str(input, "%H:%M")
        .map_err(|_| "Schedule time must use 24-hour HH:MM format.".into())
}

fn parse_weekday(input: &str) -> Result<Weekday, String> {
    match input.to_ascii_lowercase().as_str() {
        "mon" => Ok(Weekday::Mon),
        "tue" => Ok(Weekday::Tue),
        "wed" => Ok(Weekday::Wed),
        "thu" => Ok(Weekday::Thu),
        "fri" => Ok(Weekday::Fri),
        "sat" => Ok(Weekday::Sat),
        "sun" => Ok(Weekday::Sun),
        _ => Err(format!("Unknown weekday: {input}.")),
    }
}

pub fn next_run_local(schedule: &Schedule, now: DateTime<Local>) -> Option<DateTime<Local>> {
    next_run(schedule, now)
}

fn next_run<Tz: TimeZone>(schedule: &Schedule, now: DateTime<Tz>) -> Option<DateTime<Tz>> {
    match schedule {
        Schedule::EveryMinutes(minutes) => {
            now.checked_add_signed(ChronoDuration::minutes(i64::try_from(*minutes).ok()?))
        }
        Schedule::EveryHours(hours) => {
            now.checked_add_signed(ChronoDuration::hours(i64::try_from(*hours).ok()?))
        }
        Schedule::Daily(time) | Schedule::Weekdays(time) | Schedule::Weekly(_, time) => {
            for offset in 0..=14 {
                let date = now
                    .date_naive()
                    .checked_add_signed(ChronoDuration::days(offset))?;
                if !schedule_matches_day(schedule, date.weekday()) {
                    continue;
                }
                let naive = NaiveDateTime::new(date, *time);
                let candidate = resolve_local(now.timezone(), naive)?;
                if candidate > now {
                    return Some(candidate);
                }
            }
            None
        }
    }
}

fn schedule_matches_day(schedule: &Schedule, day: Weekday) -> bool {
    match schedule {
        Schedule::Daily(_) => true,
        Schedule::Weekdays(_) => !matches!(day, Weekday::Sat | Weekday::Sun),
        Schedule::Weekly(days, _) => days.contains(&day),
        Schedule::EveryMinutes(_) | Schedule::EveryHours(_) => false,
    }
}

fn resolve_local<Tz: TimeZone>(timezone: Tz, mut local: NaiveDateTime) -> Option<DateTime<Tz>> {
    for _ in 0..=(48 * 60) {
        match timezone.from_local_datetime(&local) {
            chrono::LocalResult::Single(value) => return Some(value),
            chrono::LocalResult::Ambiguous(first, second) => {
                return Some(if first <= second { first } else { second });
            }
            chrono::LocalResult::None => {
                local = local.checked_add_signed(ChronoDuration::minutes(1))?
            }
        }
    }
    None
}

pub fn claim_due(automations: &mut [Automation], now: DateTime<Local>) -> Vec<Automation> {
    let now_ms = u64::try_from(now.timestamp_millis()).unwrap_or_default();
    let mut due = Vec::new();
    for automation in automations.iter_mut() {
        if !automation.enabled || !automation.next_run.is_some_and(|at| at <= now_ms) {
            continue;
        }
        let Ok(schedule) = Schedule::parse(&automation.schedule) else {
            automation.last_status = Some("error".into());
            automation.next_run = None;
            continue;
        };
        automation.last_run = Some(now_ms);
        automation.next_run = next_run_local(&schedule, now)
            .and_then(|next| u64::try_from(next.timestamp_millis()).ok());
        automation.last_status = Some("running".into());
        due.push(automation.clone());
    }
    due
}

pub fn start_scheduler(store: Store) {
    tokio::spawn(async move {
        let mut ticks = tokio::time::interval(Duration::from_secs(30));
        loop {
            ticks.tick().await;
            let due = {
                let mut state = store.state.lock().await;
                let due = claim_due(&mut state.automations, Local::now());
                if !due.is_empty() {
                    let _ = store.save(&state).await;
                }
                due
            };
            for automation in due {
                let store = store.clone();
                tokio::spawn(async move {
                    run_automation(store, automation).await;
                });
            }
        }
    });
}

pub async fn run_now(store: &Store, id: &str) -> std::result::Result<(), String> {
    let automation = {
        let mut state = store.state.lock().await;
        let automation = state
            .automations
            .iter_mut()
            .find(|automation| automation.id == id)
            .ok_or_else(|| "Automation not found.".to_owned())?;
        automation.last_run = Some(now_ms());
        automation.last_status = Some("running".into());
        let result = automation.clone();
        store
            .save(&state)
            .await
            .map_err(|error| error.to_string())?;
        result
    };
    let store = store.clone();
    tokio::spawn(async move {
        run_automation(store, automation).await;
    });
    Ok(())
}

async fn run_automation(store: Store, automation: Automation) {
    let state = match AppState::new(store.clone()) {
        Ok(state) => state,
        Err(error) => {
            finish(&store, &automation, None, "error", error.to_string()).await;
            return;
        }
    };
    let created = {
        let mut stored = store.state.lock().await;
        let Some(agent) = stored
            .agents
            .iter()
            .find(|agent| agent.id == automation.bot)
            .cloned()
        else {
            drop(stored);
            finish(&store, &automation, None, "error", "Bot not found.".into()).await;
            return;
        };
        let main = stored.threads.iter().find(|thread| {
            thread.agent_id.as_deref() == Some(agent.id.as_str()) && thread.title == "Bot Chat"
        });
        let route = main
            .map(|thread| thread.route.clone())
            .filter(|route| !route.is_empty())
            .or_else(|| {
                stored
                    .providers
                    .iter()
                    .find(|provider| provider.enabled)
                    .and_then(|provider| {
                        provider.models.first().map(|model| {
                            vec![RouteEntry {
                                provider_id: provider.id.clone(),
                                model: model.clone(),
                            }]
                        })
                    })
            })
            .unwrap_or_default();
        let project_dir = main.and_then(|thread| thread.project_dir.clone());
        let mut thread = Thread::new(automation.name.clone(), project_dir, route);
        thread.agent_id = Some(agent.id);
        thread.automation_id = Some(automation.id.clone());
        thread.mode = automation.mode.into();
        apply_goal_check(&mut thread, &automation);
        let id = thread.id.clone();
        stored.threads.push(thread.clone());
        if store.save(&stored).await.is_err() {
            None
        } else {
            Some((id, thread))
        }
    };
    let Some((thread_id, _thread)) = created else {
        finish(
            &store,
            &automation,
            None,
            "error",
            "Could not save the automation thread.".into(),
        )
        .await;
        return;
    };
    let receiver = match crate::api::start_bridge_message(
        &state,
        &thread_id,
        PostMessage {
            content: match automation
                .memory
                .as_deref()
                .filter(|memory| !memory.is_empty())
            {
                Some(memory) => format!(
                    "Notes from your previous run:\n{memory}\n\n{}",
                    automation.prompt
                ),
                None => automation.prompt.clone(),
            },
            route: None,
            replace_from: None,
            attachments: Vec::new(),
            images: Vec::new(),
            auto: false,
        },
    )
    .await
    {
        Ok(receiver) => receiver,
        Err(error) => {
            finish(&store, &automation, Some(thread_id), "error", error).await;
            return;
        }
    };
    let mut receiver = receiver;
    let mut needs_you = false;
    let mut paused_for_sign_in = false;
    let mut error = None;
    let mut reply = String::new();
    let mut completed = false;
    while let Some(line) = receiver.recv().await {
        let Ok(event) =
            serde_json::from_str::<serde_json::Value>(line.trim_start_matches("data: ").trim())
        else {
            continue;
        };
        match event.get("type").and_then(serde_json::Value::as_str) {
            Some("approval") => {
                needs_you = true;
                if let Some(call_id) = event.get("id").and_then(serde_json::Value::as_str) {
                    let _ = crate::api::respond_bridge_approval(&state, &thread_id, call_id, false)
                        .await;
                }
            }
            Some("paused") => {
                paused_for_sign_in = is_sign_in_pause(&event);
            }
            Some("error") => {
                error = event
                    .get("error")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_owned);
            }
            Some("done") => {
                completed = true;
                reply = event
                    .get("message")
                    .and_then(|message| message.get("content"))
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
            }
            _ => {}
        }
    }
    let goal_status = if automation.goal_check.is_some() {
        let stored = store.state.lock().await;
        stored
            .threads
            .iter()
            .find(|thread| thread.id == thread_id)
            .and_then(|thread| thread.goal.as_ref().map(|goal| goal.status))
    } else {
        None
    };
    let Some((status, summary)) = completion_result(
        paused_for_sign_in,
        needs_you,
        error,
        completed,
        reply,
        automation.goal_check.is_some(),
        goal_status,
    ) else {
        return;
    };

    finish(&store, &automation, Some(thread_id), status, summary).await;
}

fn is_sign_in_pause(event: &serde_json::Value) -> bool {
    event.get("type").and_then(serde_json::Value::as_str) == Some("paused")
        && event
            .get("reason")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|reason| reason.to_ascii_lowercase().contains("sign in"))
}

fn apply_goal_check(thread: &mut Thread, automation: &Automation) {
    if let Some(check) = automation.goal_check.as_ref() {
        thread.goal = Some(Goal {
            objective: automation.prompt.clone(),
            check: Some(check.clone()),
            max_turns: 20,
            turns: 0,
            status: GoalStatus::Active,
            last_check: None,
        });
    }
}

fn completion_result(
    paused_for_sign_in: bool,
    needs_you: bool,
    error: Option<String>,
    completed: bool,
    reply: String,
    goal_required: bool,
    goal_status: Option<GoalStatus>,
) -> Option<(&'static str, String)> {
    if paused_for_sign_in {
        Some((
            "paused: sign-in needed",
            "Sign in is required to continue this automation.".to_owned(),
        ))
    } else if needs_you {
        Some((
            "needs_you",
            "Needs approval: open this thread to continue.".to_owned(),
        ))
    } else if let Some(error) = error {
        Some(("error", error))
    } else if !completed {
        Some((
            "error",
            "Automation run ended before a final response.".to_owned(),
        ))
    } else if goal_required {
        match goal_status {
            Some(GoalStatus::Met) => Some(("met", reply)),
            Some(GoalStatus::Exhausted) => Some(("exhausted", "Automation goal exhausted.".into())),
            Some(GoalStatus::Stopped) => Some(("stopped", "Automation goal stopped.".into())),
            Some(GoalStatus::Active) | None => None,
        }
    } else {
        Some(("done", reply))
    }
}

async fn finish(
    store: &Store,
    automation: &Automation,
    thread_id: Option<String>,
    status: &str,
    summary: String,
) {
    {
        let mut stored = store.state.lock().await;
        let memory = thread_id
            .as_deref()
            .and_then(|thread_id| stored.threads.iter().find(|thread| thread.id == thread_id))
            .and_then(|thread| {
                thread
                    .messages
                    .iter()
                    .rev()
                    .find(|message| message.role == "assistant")
            })
            .map(|message| message.content.chars().take(2_000).collect::<String>());
        if let Some(current) = stored
            .automations
            .iter_mut()
            .find(|current| current.id == automation.id)
        {
            current.last_status = Some(status.to_owned());
            current.last_error = (status == "error").then(|| summary.clone());
            current.memory = memory;
            let _ = store.save(&stored).await;
        }
    }
    let error = (status == "error").then(|| summary.clone());
    let summary = summary.chars().take(200).collect::<String>();
    store.publish_event(serde_json::json!({
        "event":"routine.ran",
        "bot":automation.bot,
        "routine_id":automation.id,
        "name":automation.name,
        "status":status,
        "ts":now_ms() as f64 / 1000.0,
        "thread":thread_id,
        "summary":summary,
        "error":error
    }));
    store.publish_event(serde_json::json!({
        "event":"automations.update",
        "bot":automation.bot
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{NaiveDate, TimeZone};
    use chrono_tz::America::New_York;
    use uuid::Uuid;

    fn at(tz: chrono_tz::Tz, date: &str, time: &str) -> DateTime<chrono_tz::Tz> {
        tz.from_local_datetime(
            &NaiveDate::parse_from_str(date, "%Y-%m-%d")
                .expect("date")
                .and_time(NaiveTime::parse_from_str(time, "%H:%M").expect("time")),
        )
        .single()
        .expect("unambiguous test time")
    }

    #[test]
    fn parses_each_schedule_form_and_rejects_invalid_inputs() {
        assert!(matches!(
            Schedule::parse("daily 09:00"),
            Ok(Schedule::Daily(_))
        ));
        assert!(matches!(
            Schedule::parse("weekdays 09:00"),
            Ok(Schedule::Weekdays(_))
        ));
        assert!(matches!(
            Schedule::parse("weekly mon,wed 09:00"),
            Ok(Schedule::Weekly(_, _))
        ));
        assert_eq!(
            Schedule::parse("every 5 minutes"),
            Ok(Schedule::EveryMinutes(5))
        );
        assert_eq!(
            Schedule::parse("every 2 hours"),
            Ok(Schedule::EveryHours(2))
        );
        for invalid in [
            "daily 25:00",
            "weekly mon,nope 09:00",
            "every 4 minutes",
            "every 0 hours",
            "hourly",
        ] {
            assert!(Schedule::parse(invalid).is_err(), "{invalid}");
        }
    }

    #[test]
    fn next_run_covers_calendar_and_interval_schedules() {
        let now = at(New_York, "2024-03-08", "10:00");
        assert_eq!(
            next_run(&Schedule::Daily(parse_time("09:00").expect("time")), now)
                .expect("next")
                .date_naive(),
            NaiveDate::from_ymd_opt(2024, 3, 9).expect("date")
        );
        assert_eq!(
            next_run(&Schedule::Weekdays(parse_time("09:00").expect("time")), now)
                .expect("next")
                .date_naive(),
            NaiveDate::from_ymd_opt(2024, 3, 11).expect("date")
        );
        assert_eq!(
            next_run(
                &Schedule::Weekly(
                    vec![Weekday::Mon, Weekday::Wed],
                    parse_time("09:00").expect("time")
                ),
                now
            )
            .expect("next")
            .date_naive(),
            NaiveDate::from_ymd_opt(2024, 3, 11).expect("date")
        );
        assert_eq!(
            next_run(&Schedule::EveryMinutes(5), now).expect("next"),
            now + ChronoDuration::minutes(5)
        );
        assert_eq!(
            next_run(&Schedule::EveryHours(2), now).expect("next"),
            now + ChronoDuration::hours(2)
        );
    }

    #[test]
    fn daylight_saving_gap_moves_forward_and_ambiguity_uses_earlier_time() {
        let before_spring = at(New_York, "2024-03-10", "01:00");
        let spring = next_run(
            &Schedule::Daily(parse_time("02:30").expect("time")),
            before_spring,
        )
        .expect("spring result");
        assert_eq!(spring.format("%H:%M %:z").to_string(), "03:00 -04:00");

        let before_fall = at(New_York, "2024-11-03", "00:30");
        let fall = next_run(
            &Schedule::Daily(parse_time("01:30").expect("time")),
            before_fall,
        )
        .expect("fall result");
        assert_eq!(fall.format("%H:%M %:z").to_string(), "01:30 -04:00");
    }

    fn automation(schedule: &str, enabled: bool, next_run: u64) -> Automation {
        Automation {
            id: Uuid::new_v4().to_string(),
            name: "test".into(),
            prompt: "test".into(),
            bot: "bot".into(),
            schedule: schedule.into(),
            mode: AutomationMode::Plan,
            enabled,
            goal_check: None,
            memory: None,
            last_run: None,
            next_run: Some(next_run),
            last_status: None,
            last_error: None,
        }
    }

    #[test]
    fn due_jobs_are_claimed_once_and_missed_runs_reschedule_without_catch_up() {
        let now = Local::now();
        let now_ms = u64::try_from(now.timestamp_millis()).expect("timestamp");
        let mut jobs = vec![automation(
            "every 5 minutes",
            true,
            now_ms.saturating_sub(86_400_000),
        )];
        let claimed = claim_due(&mut jobs, now);
        assert_eq!(claimed.len(), 1);
        assert!(jobs[0].next_run.is_some_and(|next| next > now_ms));
        assert!(claim_due(&mut jobs, now).is_empty());
    }

    #[test]
    fn paused_jobs_are_not_claimed() {
        let now = Local::now();
        let now_ms = u64::try_from(now.timestamp_millis()).expect("timestamp");
        let mut jobs = vec![automation(
            "every 5 minutes",
            false,
            now_ms.saturating_sub(1),
        )];
        assert!(claim_due(&mut jobs, now).is_empty());
    }

    #[test]
    fn unattended_approval_is_needs_you() {
        assert_eq!(
            completion_result(false, true, None, false, String::new(), false, None),
            Some((
                "needs_you",
                "Needs approval: open this thread to continue.".into()
            ))
        );
    }

    #[tokio::test]
    async fn sign_in_pause_finishes_automation_and_emits_notification() {
        let directory = tempfile::tempdir().expect("data directory");
        let store = Store::open(directory.path()).await.expect("store");
        let mut job = automation("every 5 minutes", true, 0);
        job.last_status = Some("running".into());
        store.state.lock().await.automations.push(job.clone());
        let mut events = store.subscribe_events();
        let paused = serde_json::json!({
            "type": "paused",
            "reason": "Provider needs you to sign in again"
        });
        assert!(is_sign_in_pause(&paused));
        let (status, summary) = completion_result(
            is_sign_in_pause(&paused),
            false,
            None,
            false,
            String::new(),
            false,
            None,
        )
        .expect("sign-in pause is terminal");
        assert_eq!(status, "paused: sign-in needed");
        finish(&store, &job, None, status, summary).await;

        let notification = events.recv().await.expect("automation notification");
        assert_eq!(notification["event"], "routine.ran");
        assert_eq!(notification["status"], "paused: sign-in needed");
        let update = events.recv().await.expect("automation update");
        assert_eq!(update["event"], "automations.update");
        let stored = store.state.lock().await;
        assert_eq!(
            stored.automations[0].last_status.as_deref(),
            Some("paused: sign-in needed")
        );
        assert_eq!(stored.automations[0].last_error, None);
    }

    #[test]
    fn goal_checks_keep_low_autonomy_and_wait_for_terminal_goal_status() {
        let mut thread = Thread::new("automation".into(), None, Vec::new());
        let mut job = automation("every 5 minutes", true, 0);
        job.goal_check = Some("cargo test".into());
        apply_goal_check(&mut thread, &job);
        assert_eq!(thread.autonomy, crate::store::Autonomy::Low);
        assert_eq!(
            thread.goal.as_ref().and_then(|goal| goal.check.as_deref()),
            Some("cargo test")
        );

        assert_eq!(
            completion_result(
                false,
                false,
                None,
                true,
                "done".into(),
                true,
                Some(GoalStatus::Active),
            ),
            None
        );
        assert_eq!(
            completion_result(
                false,
                false,
                None,
                true,
                "done".into(),
                true,
                Some(GoalStatus::Met),
            ),
            Some(("met", "done".into()))
        );
        assert_eq!(
            completion_result(
                false,
                false,
                None,
                true,
                "unfinished".into(),
                true,
                Some(GoalStatus::Exhausted),
            ),
            Some(("exhausted", "Automation goal exhausted.".into()))
        );
    }

    #[tokio::test]
    async fn finished_runs_persist_status_and_emit_a_truncated_needs_event() {
        let directory = tempfile::tempdir().expect("data directory");
        let store = Store::open(directory.path()).await.expect("store");
        let job = automation("every 5 minutes", true, 0);
        store.state.lock().await.automations.push(job.clone());
        let mut events = store.subscribe_events();
        finish(
            &store,
            &job,
            Some("thread-1".into()),
            "needs_you",
            "x".repeat(250),
        )
        .await;

        let event = events.recv().await.expect("Needs event");
        assert_eq!(event["event"], "routine.ran");
        assert_eq!(event["routine_id"], job.id);
        assert_eq!(event["status"], "needs_you");
        assert_eq!(event["thread"], "thread-1");
        assert_eq!(
            event["summary"].as_str().expect("summary").chars().count(),
            200
        );
        assert_eq!(
            store.state.lock().await.automations[0]
                .last_status
                .as_deref(),
            Some("needs_you")
        );
    }

    #[tokio::test]
    async fn automation_errors_are_persisted_and_emitted_in_full() {
        let directory = tempfile::tempdir().expect("data directory");
        let store = Store::open(directory.path()).await.expect("store");
        let job = automation("every 5 minutes", true, 0);
        store.state.lock().await.automations.push(job.clone());
        let mut events = store.subscribe_events();
        let error = "provider failed with a detailed diagnostic".repeat(20);
        finish(
            &store,
            &job,
            Some("thread-1".into()),
            "error",
            error.clone(),
        )
        .await;
        let event = events.recv().await.expect("Needs event");
        assert_eq!(
            event["summary"].as_str().expect("summary").chars().count(),
            200
        );
        assert_eq!(event["error"], error);
        assert_eq!(
            store.state.lock().await.automations[0]
                .last_error
                .as_deref(),
            Some(error.as_str())
        );
    }
}
