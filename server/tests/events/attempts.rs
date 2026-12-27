//! What happens when a message is not received.

use std::{
    collections::HashSet,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use mydrawers::{
    db::{self, now},
    events::{round, worker},
    outbound::Failure,
};
use tokio::{
    sync::{Barrier, watch},
    time::{sleep, timeout},
};

use crate::{
    common::log::Log,
    helpers::{Setup, assert_signed, header, status},
};

#[tokio::test]
async fn it_is_sent_again_with_longer_pauses_and_not_forever() {
    let setup = Setup::new().await;
    let log = Log::start();
    setup.subscribe().await;
    setup.share("Secret plans").await;
    setup.receiver.answer_events(status(503));
    let start = now();
    let mut at = start;
    let mut ids = HashSet::new();
    let mut signatures = HashSet::new();
    for attempt in 0..8 {
        let sent = setup.rounds(at).await;
        assert_eq!(sent.len(), 1, "{attempt}");
        assert_signed(&sent[0], &[1]);
        assert_eq!(header(&sent[0], "webhook-timestamp"), at.to_string());
        ids.insert(header(&sent[0], "webhook-id").to_owned());
        signatures.insert(header(&sent[0], "webhook-signature").to_owned());
        at += 30 << attempt;
        assert!(setup.rounds(at - 1).await.is_empty(), "{attempt}");
    }
    assert_eq!((ids.len(), signatures.len()), (1, 8));
    assert!(setup.rounds(at + 86400).await.is_empty());

    let log = log.text();
    assert!(log.contains("receiver.example") && log.contains("http_5xx"));
    for private in ["private-path", "whsec_", "Secret plans"] {
        assert!(!log.contains(private), "{log}");
    }
}

#[tokio::test]
async fn the_answer_decides_whether_it_is_sent_again() {
    for (answer, again, kept) in [
        (status(200), 0, 1),
        (status(204), 0, 1),
        (status(302), 0, 1),
        (status(400), 0, 1),
        (status(408), 1, 1),
        (status(410), 0, 1),
        (status(413), 0, 1),
        (status(425), 1, 1),
        (status(429), 1, 1),
        (status(500), 1, 1),
        (Err(Failure::Timeout), 1, 1),
        (Err(Failure::Unreachable), 1, 1),
        (Err(Failure::NotPublic), 0, 1),
    ] {
        let case = format!("{:?}", answer.as_ref().map(|answer| answer.status));
        let setup = Setup::new().await;
        setup.subscribe().await;
        setup.share("Shopping").await;
        setup.receiver.answer_events(answer);
        assert_eq!(setup.rounds(now()).await.len(), 1, "{case}");
        assert_eq!(setup.rounds(now() + 60).await.len(), again, "{case}");
        assert_eq!(setup.subscriptions().await, kept, "{case}");
        // The user can still read it.
        let items = "SELECT COUNT(*) FROM inbox_items WHERE acknowledged_at IS NULL";
        assert_eq!(setup.family.app.number(items).await, 2, "{case}");
    }
}

/// The time passes between the choice of what is due and the attempt.
#[tokio::test]
async fn each_attempt_has_its_own_time() {
    for (lifetime, sent) in [(6, 1), (5, 0)] {
        let setup = Setup::new().await;
        setup.subscribe().await;
        setup.share("Shopping").await;
        setup.receiver.answer_events(status(503));
        let start = now() + 60;
        let expire = "UPDATE event_subscriptions SET expires_at = ?";
        let expire = sqlx::query(expire).bind(start + lifetime);
        expire.execute(setup.family.db()).await.unwrap();
        let chosen = Arc::new(AtomicBool::new(false));
        let clock = move || match chosen.swap(true, Ordering::Relaxed) {
            false => start,
            true => start + 5,
        };
        let state = &setup.family.app.state;
        let was_due = round::run(&state.db, &state.post_webhook, clock).await;
        assert!(was_due.unwrap(), "{lifetime}");
        let events = setup.receiver.events();
        assert_eq!(events.len(), sent, "{lifetime}");
        for event in events {
            let signed_at = (start + 5).to_string();
            assert_eq!(header(&event, "webhook-timestamp"), signed_at);
            let next = "SELECT next_attempt_at FROM event_deliveries";
            assert_eq!(setup.family.app.number(next).await, start + 35);
        }
    }
}

#[tokio::test]
async fn a_new_start_continues_where_the_last_one_stopped() {
    let setup = Setup::new().await;
    // Later than everything that is shared here.
    let start = now() + 60;
    setup.subscribe().await;
    setup.share("Received").await;
    assert_eq!(setup.rounds(start).await.len(), 1);
    setup.share("Not received").await;
    setup.receiver.answer_events(Err(Failure::Timeout));
    let first = setup.rounds(start).await;
    assert_eq!(first.len(), 1);

    let options = setup.family.db().connect_options();
    let reopened = db::open(options.get_filename()).await.unwrap();
    setup.family.db().close().await;
    setup.receiver.answer_events(status(200));
    let post = &setup.family.app.state.post_webhook;
    for at in [start + 30, start + 3600] {
        while round::run(&reopened, post, move || at).await.unwrap() {}
    }
    let second = setup.receiver.events();
    assert_eq!(second.len(), 1);
    let id = |message| header(message, "webhook-id");
    assert_eq!(id(&first[0]), id(&second[0]));
}

#[tokio::test]
async fn receivers_do_not_wait_for_each_other() {
    let mut setup = Setup::new().await;
    setup.subscribe().await;
    // The same subscription for four more addresses.
    for copy in [
        "INSERT INTO event_subscriptions
         SELECT 'a' || id, user_id, grant_id, url || 'a', arguments, secret, NULL, NULL,
                verified_at, after_item, expires_at, created_at FROM event_subscriptions",
        "INSERT INTO event_subscriptions
         SELECT 'b' || id, user_id, grant_id, url || 'b', arguments, secret, NULL, NULL,
                verified_at, after_item, expires_at, created_at FROM event_subscriptions",
    ] {
        setup.family.app.execute(copy).await;
    }
    setup.share("Shopping").await;
    // Nobody answers before all four were asked.
    let barrier = Arc::new(Barrier::new(4));
    let answering = setup.family.app.state.post_webhook.clone();
    setup.family.app.state.post_webhook = Arc::new(move |message| {
        let (barrier, answer) = (barrier.clone(), answering(message));
        Box::pin(async move {
            barrier.wait().await;
            answer.await
        })
    });
    let sent = timeout(Duration::from_secs(10), setup.rounds(now())).await;
    assert_eq!(sent.unwrap().len(), 4);
}

#[tokio::test]
async fn the_loop_sends_by_itself_and_stops_when_asked() {
    let setup = Setup::new().await;
    setup.subscribe().await;
    setup.share("Shopping").await;
    let state = &setup.family.app.state;
    let (stop, stopping) = watch::channel(false);
    let running = worker::run(state.db.clone(), state.post_webhook.clone(), stopping);
    let running = tokio::spawn(running);
    let received = async {
        while setup.receiver.events().is_empty() {
            sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(Duration::from_secs(10), received).await.unwrap();
    stop.send(true).unwrap();
    timeout(Duration::from_secs(5), running)
        .await
        .unwrap()
        .unwrap();
}
