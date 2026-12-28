use std::sync::Arc;

use axum::{http::StatusCode, response::Response};
use mydrawers::{
    config::Module,
    tasks::{
        lists,
        model::{
            Every, List, Repeat, TaskUpdate,
            Visibility::{self, Private, Shared},
        },
        people, service,
        status::{self, Change},
    },
};

use crate::{
    common::{form_as, location, text},
    site::{Site, note_pages},
};

const UNKNOWN: &str = "/lists/0193f5a0-7c1e-7b52-8a4e-3f2d1c0b9a87";

/// A list of the owner.
async fn new_list(site: &Site, name: &str, visibility: Visibility) -> List {
    let family = &site.family;
    let list = lists::create(
        family.db(),
        &family.owner,
        name,
        visibility,
        Default::default(),
        Vec::new(),
    );
    list.await.unwrap()
}

fn titled(title: &str) -> TaskUpdate {
    TaskUpdate {
        title: Some(title.to_owned()),
        ..TaskUpdate::default()
    }
}

/// Adds the tasks as the owner and returns their ids.
async fn add(site: &Site, list: &List, new: Vec<TaskUpdate>) -> Vec<String> {
    let family = &site.family;
    let created = service::create(family.db(), &family.owner, &list.id, new).await;
    let created = created.unwrap().into_iter();
    created.map(|one| one.task.id).collect()
}

fn daily(title: &str) -> TaskUpdate {
    TaskUpdate {
        due_on: Some("2027-01-04".to_owned()),
        repeat: Some(Repeat {
            every: Every::Daily,
            weekdays: None,
            until: None,
        }),
        ..titled(title)
    }
}

/// Adds an open task and a done one, and returns the paths that would change them.
async fn add_both(site: &Site, list: &List) -> [String; 2] {
    let ids = add(site, list, vec![titled("Buy milk"), titled("Pay rent")]).await;
    let family = &site.family;
    let done = status::change(family.db(), &family.owner, &ids[1..], Change::Complete).await;
    done.unwrap();
    [complete(&ids[0]), reopen(&ids[1])]
}

fn complete(id: &str) -> String {
    format!("/tasks/{id}/complete")
}

fn reopen(id: &str) -> String {
    format!("/tasks/{id}/reopen")
}

/// Everything that marking a task changes, for all tasks.
async fn states(site: &Site) -> Vec<(String, i64, Option<i64>)> {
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

/// The part of the page inside `<main>`, without the menus around it.
fn content(page: &str) -> &str {
    let (_, main) = page.split_once("<main").unwrap();
    main.split_once("</main>").unwrap().0
}

#[tokio::test]
async fn private_lists_of_others_do_not_exist() {
    let site = Site::new().await;
    let list = new_list(&site, "Gifts", Private).await;
    add(&site, &list, vec![titled("Ring")]).await;
    let path = format!("/lists/{}", list.id);
    assert!(site.page(&path, &site.owner).await.contains("Ring"));
    assert!(site.page("/lists", &site.owner).await.contains("Gifts"));

    for cookie in [&site.member, &site.admin] {
        let refused = site.get(&path, cookie).await;
        assert_eq!(refused.status(), StatusCode::NOT_FOUND);
        let unknown = site.get(UNKNOWN, cookie).await;
        assert_eq!(unknown.status(), StatusCode::NOT_FOUND);
        assert_eq!(text(refused).await, text(unknown).await);

        let page = site.page("/lists", cookie).await;
        assert!(!page.contains("Gifts") && !page.contains(&list.id));
        assert!(content(&page).contains("href=\"/connect\""));
    }
}

#[tokio::test]
async fn a_shared_list_shows_its_tasks() {
    let site = Site::new().await;
    let (db, owner, member) = (site.family.db(), &site.family.owner, &site.family.member);
    let zone = people::set_timezone(db, owner, "Europe/Bucharest").await;
    zone.unwrap();
    let list = new_list(&site, "Home", Shared).await;
    let new = vec![
        TaskUpdate {
            details: Some("Line 1\n<i>Line 2</i>".to_owned()),
            due_on: Some("2027-01-04".to_owned()),
            due_time: Some("18:00".to_owned()),
            repeat: Some(Repeat {
                every: Every::Daily,
                weekdays: None,
                until: None,
            }),
            assigned_to: Some(member.user.id.clone()),
            ..titled("<b>Water</b> the plants")
        },
        titled("Buy milk"),
    ];
    let ids = add(&site, &list, new).await;
    let done = status::change(db, member, &ids[1..], Change::Complete).await;
    done.unwrap();

    let all = site.page("/lists", &site.member).await;
    let path = format!("/lists/{}", list.id);
    for expected in ["Home", "Shared by Ana", "1 open task<", &path] {
        assert!(content(&all).contains(expected), "{expected}");
    }
    assert!(
        site.page("/lists", &site.owner)
            .await
            .contains("Shared by you")
    );

    let page = site.page(&path, &site.member).await;
    let (open, done) = content(&page).split_once("id=\"done\"").unwrap();
    for expected in [
        "&#60;b&#62;Water&#60;/b&#62; the plants",
        "Line 1\n&#60;i&#62;Line 2&#60;/i&#62;",
        "From 4 Jan 2027, 18:00 (Europe/Bucharest)",
        "Repeats every day",
        "Assigned to Ion",
    ] {
        assert!(open.contains(expected), "{expected}");
    }
    assert!(!open.contains("Buy milk") && !page.contains("<b>"));
    assert!(done.contains("Buy milk") && done.contains("Done by Ion, <time"));
    for absent in ["Due", "Repeats", "Assigned", "Water"] {
        assert!(!done.contains(absent), "{absent}");
    }
}

#[tokio::test]
async fn the_pages_only_show_and_mark() {
    let site = Site::new().await;
    let list = new_list(&site, "Home", Shared).await;
    let mut forms = add_both(&site, &list).await;
    forms.sort();
    let repeating = add(&site, &list, vec![daily("Water the plants")]).await;
    let path = format!("/lists/{}", list.id);
    let is_still = |path: &str, page: &str| {
        for control in ["<form", "<button", "<input", "hx-"] {
            assert!(!content(page).contains(control), "{path}: {control}");
        }
    };

    let index = site.page("/lists", &site.owner).await;
    is_still("/lists", &index);
    let page = site.page(&path, &site.owner).await;
    for (path, page) in [("/lists", &index), (&path, &page)] {
        let current = "href=\"/lists\" aria-current=\"page\"";
        assert!(page.contains(current), "{path}");
        let refused = site.post(path, &site.owner, &[("name", "x")]).await;
        assert_eq!(refused.status(), StatusCode::METHOD_NOT_ALLOWED, "{path}");
    }

    let shown = content(&page);
    let actions = shown.split(" action=\"").skip(1);
    let mut actions: Vec<_> = actions
        .map(|rest| rest.split('"').next().unwrap())
        .collect();
    actions.sort();
    assert_eq!(actions, forms);
    assert_eq!(shown.matches("<form").count(), 2);
    assert_eq!(shown.matches("<button").count(), 2);
    assert!(!shown.contains("<input") && !shown.contains(&repeating[0]));
    for expected in [
        "aria-label=\"Mark Buy milk as done\"",
        "aria-label=\"Mark Pay rent as not done\"",
        "Repeats every day · mark a day from your AI app",
    ] {
        assert!(shown.contains(expected), "{expected}");
    }
    for path in &forms {
        let refused = site.get(path, &site.owner).await;
        assert_eq!(refused.status(), StatusCode::METHOD_NOT_ALLOWED, "{path}");
    }

    let app = &site.family.app;
    app.execute("UPDATE task_lists SET archived_at = 1").await;
    let archived = site.page(&path, &site.owner).await;
    assert!(archived.contains("Buy milk") && archived.contains("Pay rent"));
    is_still(&path, &archived);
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
async fn long_lists_have_pages() {
    let site = Site::new().await;
    let list = new_list(&site, "Moving", Private).await;
    let numbered = |name: &str, count| {
        let numbers = 1..=count;
        numbers
            .map(|number| titled(&format!("{name} {number}.")))
            .collect()
    };
    let ids = add(&site, &list, numbered("Finished", 21)).await;
    let family = &site.family;
    let done = status::change(family.db(), &family.owner, &ids, Change::Complete).await;
    done.unwrap();
    add(&site, &list, numbered("Box", 50)).await;
    add(&site, &list, vec![titled("Box 51.")]).await;

    let path = format!("/lists/{}", list.id);
    let first = site.page(&path, &site.owner).await;
    assert_eq!(first.matches(">Box ").count(), 50);
    assert!(!first.contains("Finished") && !first.contains("Newest tasks"));

    let older = first
        .split(&format!("href=\"{path}?cursor="))
        .nth(1)
        .unwrap();
    let older = older.split('"').next().unwrap();
    let last = site
        .page(&format!("{path}?cursor={older}"), &site.owner)
        .await;
    assert_eq!(last.matches(">Box ").count(), 1);
    assert_eq!(last.matches(">Finished ").count(), 20);
    assert!(last.contains("Only the 20 most recently changed are shown."));
    assert!(last.contains("Newest tasks") && !last.contains("Older tasks"));

    let invalid = site.get(&format!("{path}?cursor=x"), &site.owner).await;
    assert_eq!(invalid.status(), StatusCode::UNPROCESSABLE_ENTITY);
}

#[tokio::test]
async fn the_menu_has_only_the_modules_that_are_on() {
    for (modules, notes, tasks) in [
        (vec![Module::Notes, Module::Tasks], true, true),
        (vec![Module::Notes], true, false),
        (vec![Module::Tasks], false, true),
    ] {
        let mut site = Site::new().await;
        let config = &mut site.family.app.state.config;
        Arc::get_mut(config).unwrap().modules = modules;
        // The first page exists whichever module it belongs to.
        let mut paths = vec!["/".to_owned(), "/connect".to_owned()];
        if notes {
            paths.extend(["/search?q=x", "/notes/new", "/folders", "/trash"].map(str::to_owned));
            let (family, id) = (&site.family, site.private().await.info.id);
            // Only a changed note has an earlier version to show.
            let changed = family.write(&family.owner, &id, "New").await;
            changed.unwrap();
            paths.extend(note_pages(&id));
            paths.retain(|path| !path.ends_with("/download"));
        }
        for path in paths {
            let page = site.page(&path, &site.owner).await;
            assert_eq!(page.contains("href=\"/lists\""), tasks, "{path}");
            for link in ["href=\"/trash\"", "href=\"/folders\"", "action=\"/search\""] {
                assert_eq!(page.contains(link), notes, "{path}: {link}");
            }
        }
        let status = match tasks {
            true => StatusCode::OK,
            false => StatusCode::NOT_FOUND,
        };
        assert_eq!(site.get("/lists", &site.owner).await.status(), status);
        if !tasks {
            assert_eq!(site.get(UNKNOWN, &site.owner).await.status(), status);
        }
    }
}
