mod common;

use common::{open, DAY};
use super_router_campaign::*;

const T0: i64 = 1_800_000_000_000;
const MONTH: i64 = 30 * DAY;

fn grants(f: &common::Fixture) -> Vec<Grant> {
    let mut v: Vec<Grant> = f.sink.grants.lock().unwrap().values().cloned().collect();
    v.sort_by_key(|g| g.key.clone());
    v
}

#[tokio::test]
async fn a_plan_grants_its_quota_now_and_it_expires_with_the_period() {
    let Some(f) = open().await else { return };
    let a = f.c.start_allowance("u1", "pro", 5000, MONTH, None, T0).await.unwrap();
    assert_eq!((a.epoch, a.state.as_str()), (0, "active"));
    let g = grants(&f);
    assert_eq!(g.len(), 1);
    assert_eq!((g[0].amount, g[0].expires_ms, g[0].cause), (5000, Some(T0 + MONTH), Cause::AllowancePeriod));
    // Starting the same plan again changes nothing.
    let again = f.c.start_allowance("u1", "pro", 9999, MONTH, None, T0 + DAY).await.unwrap();
    assert_eq!(again.amount, 5000);
    assert_eq!(f.sink.count(), 1);
}

#[tokio::test]
async fn the_tick_grants_each_period_once_and_skips_ones_missed_in_an_outage() {
    let Some(f) = open().await else { return };
    f.c.start_allowance("u1", "pro", 5000, MONTH, None, T0).await.unwrap();
    // Nothing is due inside the first period, however often it ticks.
    for _ in 0..3 {
        assert_eq!(f.c.allowance_tick(T0 + 10 * DAY, 100).await.unwrap(), AllowanceTicked::default());
    }
    // Period 1 begins: granted once, however many instances tick.
    let (a, b) = tokio::join!(f.c.allowance_tick(T0 + MONTH + 1, 100), f.c.allowance_tick(T0 + MONTH + 1, 100));
    assert_eq!(a.unwrap().granted + b.unwrap().granted, 1);
    assert_eq!(f.sink.count(), 2);
    // Down for three periods: only the current one is granted, expiring with it.
    f.c.allowance_tick(T0 + 5 * MONTH + 2 * DAY, 100).await.unwrap();
    let g = grants(&f);
    assert_eq!(g.len(), 3);
    assert!(g.iter().any(|g| g.expires_ms == Some(T0 + 6 * MONTH)));
}

#[tokio::test]
async fn a_failed_grant_is_tried_again_and_grants_once() {
    let Some(f) = open().await else { return };
    f.c.start_allowance("u1", "pro", 5000, MONTH, None, T0).await.unwrap();
    f.sink.set_failing(true);
    let t = f.c.allowance_tick(T0 + MONTH, 100).await.unwrap();
    assert_eq!((t.granted, t.failed), (0, 1));
    f.sink.set_failing(false);
    let t = f.c.allowance_tick(T0 + MONTH, 100).await.unwrap();
    assert_eq!((t.granted, t.failed), (1, 0));
    assert_eq!(f.sink.count(), 2);
}

#[tokio::test]
async fn refilling_the_quota_does_not_move_time() {
    let Some(f) = open().await else { return };
    f.c.start_allowance("u1", "pro", 5000, MONTH, None, T0).await.unwrap();
    let at = T0 + 12 * DAY;
    f.c.reset("u1", "pro", Reset::Quota { amount: Some(1200), scope: None, request: Some("r1".into()) }, at).await.unwrap();
    // A retry of the same request grants once.
    f.c.reset("u1", "pro", Reset::Quota { amount: Some(1200), scope: None, request: Some("r1".into()) }, at).await.unwrap();
    let g = grants(&f);
    let refill: Vec<_> = g.iter().filter(|g| g.cause == Cause::AllowanceReset).collect();
    assert_eq!(refill.len(), 1);
    assert_eq!((refill[0].amount, refill[0].expires_ms), (1200, Some(T0 + MONTH)), "it ends when the period does");
    assert_eq!(f.sink.total_for("u1"), 6200, "a refill is on top of what is left, never instead of it");
    // The period itself is untouched: the next one still begins at the old time.
    let a = f.c.allowances("u1").await.unwrap().remove(0);
    assert_eq!((a.anchor_ms, a.epoch), (T0, 0));
}

#[tokio::test]
async fn refilling_only_some_models_scopes_the_grant() {
    let Some(f) = open().await else { return };
    f.c.start_allowance("u1", "pro", 5000, MONTH, Some(vec!["gpt-a".into(), "gpt-b".into()]), T0).await.unwrap();
    assert_eq!(grants(&f)[0].scope, Some(vec!["gpt-a".to_string(), "gpt-b".to_string()]));
    f.c.reset("u1", "pro", Reset::Quota { amount: None, scope: Some(vec!["gpt-b".into()]), request: None }, T0 + DAY).await.unwrap();
    let g = grants(&f);
    let refill = g.iter().find(|g| g.cause == Cause::AllowanceReset).unwrap();
    assert_eq!((refill.amount, refill.scope.clone()), (5000, Some(vec!["gpt-b".to_string()])));
    assert!(f.c.reset("u1", "pro", Reset::Quota { amount: None, scope: Some(vec![]), request: None }, T0).await.is_err());
}

#[tokio::test]
async fn restarting_quota_and_time_begins_a_new_period_now() {
    let Some(f) = open().await else { return };
    f.c.start_allowance("u1", "pro", 5000, MONTH, None, T0).await.unwrap();
    let at = T0 + 20 * DAY;
    let a = f.c.reset("u1", "pro", Reset::Both, at).await.unwrap();
    assert_eq!((a.anchor_ms, a.epoch), (at, 1));
    let g = grants(&f);
    assert_eq!(g.len(), 2);
    assert!(g.iter().any(|g| g.expires_ms == Some(at + MONTH)));
    // The next period is counted from the new start, not the old one.
    assert_eq!(f.c.allowance_tick(T0 + MONTH + DAY, 100).await.unwrap(), AllowanceTicked::default());
    assert_eq!(f.c.allowance_tick(at + MONTH, 100).await.unwrap().granted, 1);
}

#[tokio::test]
async fn resetting_only_time_is_refused_with_the_reason() {
    let Some(f) = open().await else { return };
    f.c.start_allowance("u1", "pro", 5000, MONTH, None, T0).await.unwrap();
    let e = f.c.reset("u1", "pro", Reset::Time, T0 + DAY).await.unwrap_err();
    assert!(e.to_string().contains("primitive in the router's core"), "{e}");
    assert_eq!(f.sink.count(), 1, "nothing was granted");
}

#[tokio::test]
async fn stopping_ends_the_periods_and_starting_again_is_a_new_epoch() {
    let Some(f) = open().await else { return };
    f.c.start_allowance("u1", "pro", 5000, MONTH, None, T0).await.unwrap();
    assert!(f.c.stop_allowance("u1", "pro", T0 + DAY).await.unwrap());
    assert!(!f.c.stop_allowance("u1", "pro", T0 + DAY).await.unwrap());
    assert_eq!(f.c.allowance_tick(T0 + 2 * MONTH, 100).await.unwrap(), AllowanceTicked::default());
    assert!(f.c.reset("u1", "pro", Reset::Both, T0 + 2 * MONTH).await.is_err(), "a stopped plan cannot be reset");
    let a = f.c.start_allowance("u1", "pro", 7000, MONTH, None, T0 + 3 * MONTH).await.unwrap();
    assert_eq!((a.epoch, a.amount, a.state.as_str()), (1, 7000, "active"));
    assert_eq!(f.sink.count(), 2);
}

#[tokio::test]
async fn bad_input_is_refused() {
    let Some(f) = open().await else { return };
    assert!(f.c.start_allowance("u1", "pro", 0, MONTH, None, T0).await.is_err());
    assert!(f.c.start_allowance("u1", "pro", 10, 1000, None, T0).await.is_err(), "a period is at least an hour");
    assert!(f.c.start_allowance("u1", " ", 10, MONTH, None, T0).await.is_err());
    assert!(f.c.start_allowance("u1", "pro", 10, MONTH, Some(vec![" ".into()]), T0).await.is_err());
    assert_eq!(f.sink.count(), 0);
}
