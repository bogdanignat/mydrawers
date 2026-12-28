use axum::{http::StatusCode, response::Response};
use mydrawers::tasks::{
    model::Visibility::{Private, Shared},
    status::{self, Change},
};

use crate::{
    common::{form_as, location, text},
    lists::{UNKNOWN, add, add_both, assigned, complete, content, daily, new_list, reopen, titled},
    site::Site,
};

const MINE: &str = "name=\"mine\" value=\"1\"";

/// Everything that marking a task changes, for all tasks.
pub async fn states(site: &Site) -> Vec<(String, i64, Option<i64>)> {
    let tasks = sqlx::query_as("SELECT id, version, completed_at FROM tasks ORDER BY id");
    tasks.fetch_all(site.family.db()).await.unwrap()
}

async fn open_tasks(site: &Site) -> i64 {
    let count = "SELECT COUNT(*) FROM tasks WHERE completed_at IS NULL";
    site.family.app.number(count).await
}

/// Sends a form of the member with one header changed.
async fn post_with(
    site: &Site,
    path: &str,
    fields: &[(&str, &str)],
    (name, value): (&'static str, &str),
) -> Response {
    let mut request = form_as(&site.member, path, fields);
    request.headers_mut().insert(name, value.parse().unwrap());
    site.family.app.send(request).await
}

#[tokio::test]
async fn forms_mark_tasks_and_lead_back_to_the_list() {
    let site = Site::new().await;
    let list = new_list(&site, "Home", Shared).await;
    let id = add(&site, &list, vec![titled("Buy milk")]).await.remove(0);
    let path = format!("/lists/{}", list.id);
    let cursor = format!("1700000000_{}", UNKNOWN.trim_start_matches("/lists/"));
    // The member did not make the list. An address in the form is ignored.
    for (fields, expected) in [
        (vec![], path.clone()),
        (vec![("list_id", "//example.com")], path.clone()),
        (
            vec![("cursor", cursor.as_str())],
            format!("{path}?cursor={cursor}"),
        ),
        (vec![("mine", "1")], format!("{path}?mine=1")),
        (
            vec![("cursor", cursor.as_str()), ("mine", "1")],
            format!("{path}?cursor={cursor}&mine=1"),
        ),
    ] {
        for (action, open) in [(complete(&id), 0), (reopen(&id), 1)] {
            let target = site.submit(&action, &site.member, &fields).await;
            assert_eq!(target, expected, "{action}");
            assert_eq!(open_tasks(&site).await, open, "{action}");
            assert_eq!(site.get(&target, &site.member).await.status(), 200);
        }
    }

    let before = states(&site).await;
    let fields = [("cursor", "//example.com")];
    let invalid = site.post(&complete(&id), &site.member, &fields).await;
    assert_eq!(invalid.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(states(&site).await, before);
}

#[tokio::test]
async fn htmx_gets_the_list_as_it_is_now() {
    let site = Site::new().await;
    let list = new_list(&site, "Home", Shared).await;
    let id = add(&site, &list, vec![titled("Buy milk")]).await.remove(0);
    // Nothing is older, so this page has no open tasks.
    let cursor = format!("1_{id}");
    let hidden = format!("name=\"cursor\" value=\"{cursor}\"");
    for fields in [vec![], vec![("cursor", cursor.as_str())]] {
        for (action, open) in [(complete(&id), 0), (reopen(&id), 1)] {
            let response = post_with(&site, &action, &fields, ("hx-request", "true")).await;
            assert_eq!(response.status(), StatusCode::OK, "{action}");
            assert!(!response.headers().contains_key("hx-redirect"), "{action}");
            assert_eq!(open_tasks(&site).await, open, "{action}");
            let page = text(response).await;
            let shown = content(&page);
            assert!(shown.contains("id=\"list\""), "{action}");
            if open == 0 {
                let (before, done) = shown.split_once("id=\"done\"").unwrap();
                assert!(before.contains("No open tasks") && !before.contains("Buy milk"));
                assert!(done.contains(&reopen(&id)) && done.contains("line-through"));
                assert_eq!(done.contains(&hidden), !fields.is_empty());
            } else {
                assert!(shown.contains(">1 open task<") && !shown.contains("id=\"done\""));
                assert_eq!(shown.contains(&complete(&id)), fields.is_empty());
            }
        }
    }
}

#[tokio::test]
async fn private_tasks_of_others_are_not_marked() {
    let site = Site::new().await;
    let list = new_list(&site, "Gifts", Private).await;
    let forms = add_both(&site, &list).await;
    let before = states(&site).await;
    let unknown = UNKNOWN.trim_start_matches("/lists/");
    for cookie in [&site.member, &site.admin] {
        for (path, unknown) in forms.iter().zip([complete(unknown), reopen(unknown)]) {
            let refused = site.post(path, cookie, &[]).await;
            assert_eq!(refused.status(), StatusCode::NOT_FOUND, "{path}");
            let unknown = site.post(&unknown, cookie, &[]).await;
            assert_eq!(unknown.status(), StatusCode::NOT_FOUND, "{path}");
            assert_eq!(text(refused).await, text(unknown).await, "{path}");
        }
    }
    assert_eq!(states(&site).await, before);
}

#[tokio::test]
async fn refused_marks_change_nothing() {
    let site = Site::new().await;
    let app = &site.family.app;
    let list = new_list(&site, "Home", Shared).await;
    let forms = add_both(&site, &list).await;
    let repeating = add(&site, &list, vec![daily("Water the plants")]).await;
    let before = states(&site).await;

    for path in [complete(&repeating[0]), reopen(&repeating[0])] {
        let refused = site.post(&path, &site.member, &[]).await;
        assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY, "{path}");
        let page = text(refused).await;
        assert!(page.contains("This task repeats") && !page.contains("ids["));
    }
    for path in &forms {
        let refused = post_with(&site, path, &[], ("sec-fetch-site", "cross-site")).await;
        assert_eq!(refused.status(), StatusCode::FORBIDDEN, "{path}");
    }

    app.execute("UPDATE task_lists SET archived_at = 1").await;
    for path in &forms {
        let refused = site.post(path, &site.member, &[]).await;
        assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY, "{path}");
        assert!(text(refused).await.contains("The list is archived."));
    }
    app.execute("UPDATE task_lists SET archived_at = NULL")
        .await;

    let disable = "UPDATE users SET disabled_at = 1 WHERE name = 'Ion'";
    for path in &forms {
        let refused = app.post_overtaken(&site.member, path, &[], disable).await;
        // On a slow machine, he may already be signed out.
        let is_refused =
            refused.status() == StatusCode::FORBIDDEN || location(&refused).starts_with("/login");
        assert!(is_refused, "{path}: {}", refused.status());
        app.execute("UPDATE users SET disabled_at = NULL").await;
    }
    assert_eq!(states(&site).await, before);
}

#[tokio::test]
async fn a_shared_list_can_show_only_my_tasks() {
    let site = Site::new().await;
    let (db, owner, member) = (site.family.db(), &site.family.owner, &site.family.member);
    let list = new_list(&site, "Home", Shared).await;
    let new = vec![
        assigned("Mop", member),
        assigned("Sweep", member),
        assigned("Cook", owner),
        assigned("Iron", owner),
        titled("Shop"),
    ];
    let ids = add(&site, &list, new).await;
    let done = [ids[1].clone(), ids[3].clone()];
    let changed = status::change(db, owner, &done, Change::Complete).await;
    changed.unwrap();

    let path = format!("/lists/{}", list.id);
    let filtered = format!("{path}?mine=1");
    let link = |href: &str, label: &str, is_current: bool| {
        let current = if is_current {
            " aria-current=\"page\""
        } else {
            ""
        };
        format!("href=\"{href}\"{current}>{label}</a>")
    };
    let all = site.page(&path, &site.member).await;
    let only_mine = site.page(&filtered, &site.member).await;
    for (page, is_mine) in [(&all, false), (&only_mine, true)] {
        let shown = content(page);
        assert!(shown.contains(&link(&path, "All", !is_mine)));
        assert!(shown.contains(&link(&filtered, "Mine", is_mine)));
        assert!(shown.contains(">Mop<") && shown.contains(">Sweep<"));
        assert_eq!(shown.matches("Assigned to you").count(), 2);
        for other in [">Cook<", ">Iron<", ">Shop<", "Assigned to Ana"] {
            assert_eq!(shown.contains(other), !is_mine, "{other}");
        }
        assert_eq!(shown.matches(MINE).count(), if is_mine { 2 } else { 0 });
    }
    // Any other value shows everything.
    let other = site.page(&format!("{path}?mine=0"), &site.member).await;
    assert!(content(&other).contains(">Shop<"));
    let nothing = site.page(&filtered, &site.admin).await;
    assert!(content(&nothing).contains("No tasks here are assigned to you."));
}

#[tokio::test]
async fn marking_keeps_the_filter() {
    let site = Site::new().await;
    let list = new_list(&site, "Home", Shared).await;
    let new = vec![assigned("Mop", &site.family.member), titled("Shop")];
    let id = add(&site, &list, new).await.remove(0);
    for (value, is_mine) in [("1", true), ("0", false)] {
        let fields = [("mine", value)];
        for action in [complete(&id), reopen(&id)] {
            let response = post_with(&site, &action, &fields, ("hx-request", "true")).await;
            assert_eq!(response.status(), StatusCode::OK, "{action}");
            let page = text(response).await;
            let shown = content(&page);
            assert!(shown.contains(">Mop<"), "{action}");
            assert_eq!(shown.contains(">Shop<"), !is_mine, "{action}");
            assert_eq!(shown.contains(MINE), is_mine, "{action}");
            // `#list` stays in the page for the answer to a second quick click.
            assert!(shown.contains("hx-select=\"#list > *\" hx-swap=\"innerHTML\""));
        }
        let target = site.submit(&complete(&id), &site.member, &fields).await;
        assert_eq!(target.ends_with("?mine=1"), is_mine, "{target}");
        site.submit(&reopen(&id), &site.member, &fields).await;
    }
}

#[tokio::test]
async fn private_lists_have_no_filter() {
    let site = Site::new().await;
    let list = new_list(&site, "Gifts", Private).await;
    let id = add(&site, &list, vec![titled("Ring")]).await.remove(0);
    let path = format!("/lists/{}?mine=1", list.id);
    let page = site.page(&path, &site.owner).await;
    assert!(content(&page).contains(">Ring<"));
    assert!(!content(&page).contains("mine") && !content(&page).contains(">Mine<"));
    let fields = [("mine", "1")];
    let target = site.submit(&complete(&id), &site.owner, &fields).await;
    assert_eq!(target, format!("/lists/{}", list.id));
    let page = site.page(&target, &site.owner).await;
    assert!(content(&page).contains(">Ring<") && !content(&page).contains(">Mine<"));
}

#[tokio::test]
async fn pages_keep_the_filter() {
    let site = Site::new().await;
    let member = &site.family.member;
    let list = new_list(&site, "Moving", Shared).await;
    let boxes = (1..=50).map(|number| assigned(&format!("Box {number}."), member));
    add(
        &site,
        &list,
        vec![assigned("Box 0.", member), titled("Shop")],
    )
    .await;
    add(&site, &list, boxes.collect()).await;

    let filtered = format!("/lists/{}?mine=1", list.id);
    let first = site.page(&filtered, &site.member).await;
    assert_eq!(first.matches(">Box ").count(), 50);
    let older = first
        .split("href=\"")
        .find(|rest| rest.contains(">Older tasks<"));
    let older = older.unwrap().split('"').next().unwrap();
    let older = older.replace("&#38;", "&");
    assert!(
        older.contains("?cursor=") && older.ends_with("&mine=1"),
        "{older}"
    );

    let last = site.page(&older, &site.member).await;
    assert_eq!(last.matches(">Box ").count(), 1);
    assert!(!last.contains(">Shop<"));
    assert!(last.contains(&format!("href=\"{filtered}\">Newest tasks<")));
}
