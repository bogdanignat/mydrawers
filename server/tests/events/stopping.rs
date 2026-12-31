//! Whatever ends the reason to tell the app also stops what was still waiting to be sent again.

use mydrawers::{
    auth::{
        extract::AdminUser,
        member::{Change, change},
    },
    db::now,
    events::{Error, subscriptions, target::Target},
    oauth::grants,
    tasks::{
        inbox::{self, Kind},
        lists,
        model::Visibility,
    },
};
use rmcp::serde_json::{Map, json};

use crate::helpers::{Setup, URL, kinds, status};

#[derive(Debug, Clone, Copy)]
enum End {
    Nothing,
    Disconnect,
    LoseTokens,
    LoseScope,
    DisableUser,
    DisableUserOnly,
    Unshare,
    Hide,
    Acknowledge,
    Expire,
    Unsubscribe,
}

async fn end(setup: &Setup, how: End, list_id: &str) {
    let (family, db) = (&setup.family, setup.family.db());
    let member = &family.member;
    match how {
        End::Nothing => {}
        End::Disconnect => {
            let grant = &setup.ion.grant_id;
            let revoked = grants::revoke_grant(db, &member.user.id, grant).await;
            assert!(revoked.unwrap());
        }
        End::LoseTokens => {
            let expire = "UPDATE oauth_tokens SET expires_at = 1 WHERE kind = 'refresh'";
            family.app.execute(expire).await;
        }
        End::LoseScope => {
            let narrow = "UPDATE oauth_grants SET scopes = 'notes:write'";
            family.app.execute(narrow).await;
        }
        End::DisableUser => {
            let admin = AdminUser(family.admin.user.clone());
            let disabled = change(db, &admin, &member.user.id, Change::Disable).await;
            assert_eq!(disabled.unwrap(), Ok(()));
        }
        End::DisableUserOnly => {
            let disable = "UPDATE users SET disabled_at = 1 WHERE name = 'Ion'";
            family.app.execute(disable).await;
        }
        End::Unshare => {
            let private = Visibility::Private;
            let changed = lists::set_visibility(db, &family.owner, list_id, 1, private).await;
            changed.unwrap();
        }
        // Behind the back of the services, so the item is still there.
        End::Hide => {
            let hide = "UPDATE task_lists SET visibility = 'private'";
            family.app.execute(hide).await;
        }
        End::Acknowledge => {
            let items = inbox::read(db, member, None, &Kind::ALL, now())
                .await
                .unwrap()
                .items;
            let ids: Vec<_> = items.into_iter().map(|item| item.id).collect();
            let done = inbox::acknowledge(db, member, &ids, &Kind::ALL)
                .await
                .unwrap();
            assert_eq!(done.len(), 1);
        }
        End::Expire => {
            let expire = "UPDATE event_subscriptions SET expires_at = unixepoch() + 5";
            family.app.execute(expire).await;
        }
        End::Unsubscribe => {
            let target = json!({ "name": "inbox.item_created", "delivery": { "url": URL } });
            let ended = setup.client(&setup.ion);
            let ended = ended.request("events/unsubscribe", target).await;
            assert_eq!(ended["result"], json!({}), "{ended}");
        }
    }
}

#[tokio::test]
async fn nothing_is_sent_after_the_right_or_the_reason_is_gone() {
    for (how, sent, kept) in [
        (End::Nothing, 1, 1),
        (End::Disconnect, 0, 0),
        (End::LoseTokens, 0, 0),
        (End::LoseScope, 0, 1),
        (End::DisableUser, 0, 0),
        (End::DisableUserOnly, 0, 1),
        (End::Unshare, 0, 1),
        (End::Hide, 0, 1),
        (End::Acknowledge, 0, 1),
        (End::Expire, 0, 0),
        (End::Unsubscribe, 0, 0),
    ] {
        // Waiting to be sent again.
        let setup = Setup::new().await;
        setup.subscribe().await;
        let list = setup.share("Shopping").await;
        setup.receiver.answer_events(status(503));
        assert_eq!(setup.rounds(now()).await.len(), 1, "{how:?}");
        setup.receiver.answer_events(status(200));
        end(&setup, how, &list.id).await;
        assert_eq!(setup.rounds(now() + 60).await.len(), sent, "{how:?}");
        assert_eq!(setup.subscriptions().await, kept, "{how:?}");

        // Never sent before.
        let setup = Setup::new().await;
        setup.subscribe().await;
        let list = setup.share("Shopping").await;
        end(&setup, how, &list.id).await;
        assert_eq!(setup.rounds(now() + 60).await.len(), sent, "{how:?}");
    }
}

#[tokio::test]
async fn an_app_without_access_ends_no_subscription() {
    for how in [End::Disconnect, End::LoseScope, End::DisableUserOnly] {
        let setup = Setup::new().await;
        setup.subscribe().await;
        end(&setup, how, "").await;
        let target = Target {
            event: "inbox.item_created",
            arguments: &Map::new(),
            url: URL,
        };
        let (db, app) = (setup.family.db(), setup.member_app());
        let refused = subscriptions::unsubscribe(db, &app, &target, now).await;
        assert!(matches!(refused, Err(Error::Forbidden)), "{how:?}");
        assert_eq!(setup.subscriptions().await, 1, "{how:?}");
    }
}

/// The app reads tasks and drawers, and has not yet received what is new in either.
#[tokio::test]
async fn dates_in_drawers_are_not_sent_after_the_right_is_gone() {
    let hide = "UPDATE drawers SET visibility = 'private'";
    let trash = "UPDATE drawer_items SET trashed_at = 1";
    let narrow = "UPDATE oauth_grants SET scopes = 'tasks:read'";
    let other = "UPDATE oauth_grants SET scopes = 'drawers:read'";
    let all = "notes,tasks,drawers";
    for (change, modules, left) in [
        (None, all, &["drawer_due", "list_shared"][..]),
        (Some(hide), all, &["list_shared"]),
        (Some(trash), all, &["list_shared"]),
        (Some(narrow), all, &["list_shared"]),
        (Some(other), all, &["drawer_due"]),
        (None, "notes,tasks", &["list_shared"]),
        (None, "notes,drawers", &["drawer_due"]),
    ] {
        // Before the first attempt, and while it waits to be sent again.
        for attempted in [false, true] {
            let case = format!("{change:?} {modules} {attempted}");
            let mut setup = Setup::with("tasks:read drawers:read", all).await;
            setup.subscribe().await;
            setup.share("Shopping").await;
            setup.remind_of_item().await;
            if attempted {
                setup.receiver.answer_events(status(503));
                assert_eq!(setup.rounds(now()).await.len(), 2, "{case}");
                setup.receiver.answer_events(status(200));
            }
            if let Some(change) = change {
                setup.family.app.execute(change).await;
            }
            setup.set_modules(modules);
            assert_eq!(kinds(&setup.rounds(now() + 60).await), left, "{case}");
        }
    }
}
