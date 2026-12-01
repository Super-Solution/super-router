#[allow(dead_code)]
mod common;

use std::sync::Arc;

use common::open;
use super_router_campaign::*;

const T0: i64 = 1_800_000_000_000;

/// 200 guesses fired at once by one customer. The lockout is a limit on guesses: a burst of parallel requests must not get
/// more than the limit past it (counting before writing down let all 200 through a limit of 8).
#[tokio::test]
async fn parallel_guesses_cannot_get_past_the_limit() {
    let Some(f) = open().await else { return };
    let limit = f.c.settings().await.unwrap().code_fail_limit as usize;
    let c = Arc::new(f.c);
    let mut set = tokio::task::JoinSet::new();
    for i in 0..200 {
        let c = c.clone();
        set.spawn(async move {
            let code = format!("GUESSX{i:04}");
            c.redeem(Redeem { customer: "mallory", code: &code, network: Some("203.0.113.9"), now_ms: T0 }).await.unwrap()
        });
    }
    let (mut unknown, mut locked) = (0, 0);
    while let Some(r) = set.join_next().await {
        match r.unwrap() {
            Err(RedeemError::Unknown) => unknown += 1,
            Err(RedeemError::Locked { .. }) => locked += 1,
            other => panic!("{other:?}"),
        }
    }
    eprintln!("limit {limit}: {unknown} guesses answered, {locked} locked out");
    assert!(unknown <= limit, "{unknown} guesses got through a limit of {limit}");
}
