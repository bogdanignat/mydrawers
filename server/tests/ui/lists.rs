use std::sync::Arc;

use axum::http::StatusCode;
use mydrawers::{
    config::Module,
    tasks::{
        lists,
        model::{
            Actor, Every, List,
            ListKind::{self, Checklist, Todo},
            Repeat, TaskUpdate,
            Visibility::{self, Private, Shared},
        },
        people, service,
        status::{self, Change},
    },
};

use crate::{
    common::text,
    lists_mark::states,
    site::{Site, note_pages},
};

pub const UNKNOWN: &str = "/lists/0193f5a0-7c1e-7b52-8a4e-3f2d1c0b9a87";

/// A to-do list of the owner.
pub async fn new_list(site: &Site, name: &str, visibility: Visibility) -> List {
    list_of(site, Todo, name, visibility).await
}

/// A list of the owner, of this kind.
async fn list_of(site: &Site, kind: ListKind, name: &str, visibility: Visibility) -> List {
    let family = &site.family;
    let list = lists::create(
        family.db(),
        &family.owner,
        name,
        visibility,
        kind,
        Vec::new(),
    );
    list.await.unwrap()
}

pub fn titled(title: &str) -> TaskUpdate {
    TaskUpdate {
        title: Some(title.to_owned()),
        ..TaskUpdate::default()
    }
}

/// Adds the tasks as the owner and returns their ids.
pub async fn add(site: &Site, list: &List, new: Vec<TaskUpdate>) -> Vec<String> {
    let family = &site.family;
    let created = service::create(family.db(), &family.owner, &list.id, new).await;
    let created = created.unwrap().into_iter();
    created.map(|one| one.task.id).collect()
}

pub fn assigned(title: &str, to: &Actor) -> TaskUpdate {
    TaskUpdate {
        assigned_to: Some(to.user.id.clone()),
        ..titled(title)
    }
}

pub fn daily(title: &str) -> TaskUpdate {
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
pub async fn add_both(site: &Site, list: &List) -> [String; 2] {
    let ids = add(site, list, vec![titled("Buy milk"), titled("Pay rent")]).await;
    let family = &site.family;
    let done = status::change(family.db(), &family.owner, &ids[1..], Change::Complete).await;
    done.unwrap();
    [complete(&ids[0]), reopen(&ids[1])]
}

pub fn complete(id: &str) -> String {
    format!("/tasks/{id}/complete")
}

pub fn reopen(id: &str) -> String {
    format!("/tasks/{id}/reopen")
}

/// The part of the page inside `<main>`, without the menus around it.
pub fn content(page: &str) -> &str {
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
    assert!(site.page("/todos", &site.owner).await.contains("Gifts"));

    for cookie in [&site.member, &site.admin] {
        let refused = site.get(&path, cookie).await;
        assert_eq!(refused.status(), StatusCode::NOT_FOUND);
        let unknown = site.get(UNKNOWN, cookie).await;
        assert_eq!(unknown.status(), StatusCode::NOT_FOUND);
        assert_eq!(text(refused).await, text(unknown).await);

        let page = site.page("/todos", cookie).await;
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

    let all = site.page("/todos", &site.member).await;
    let path = format!("/lists/{}", list.id);
    for expected in ["Home", "Shared by Ana", "1 open task<", &path] {
        assert!(content(&all).contains(expected), "{expected}");
    }
    assert!(
        site.page("/todos", &site.owner)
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
        "Assigned to you",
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
    add(&site, &list, vec![daily("Water the plants")]).await;
    let path = format!("/lists/{}", list.id);
    let is_still = |path: &str, page: &str| {
        for control in ["<form", "<button", "<input", "hx-"] {
            assert!(!content(page).contains(control), "{path}: {control}");
        }
    };

    let index = site.page("/todos", &site.owner).await;
    is_still("/todos", &index);
    let page = site.page(&path, &site.owner).await;
    for (path, page) in [("/todos", &index), (&path, &page)] {
        assert!(page.contains("href=\"/todos\""), "{path}");
        let refused = site.post(path, &site.owner, &[("name", "x")]).await;
        assert_eq!(refused.status(), StatusCode::METHOD_NOT_ALLOWED, "{path}");
    }

    // The task that repeats has no form.
    let actions = content(&page).split(" action=\"").skip(1);
    let mut actions: Vec<_> = actions
        .map(|rest| rest.split('"').next().unwrap())
        .collect();
    actions.sort();
    assert_eq!(actions, forms);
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
async fn checklists_have_their_own_page_with_the_done_ones_apart() {
    let site = Site::new().await;
    new_list(&site, "Chores", Shared).await;
    let list = list_of(&site, Checklist, "Groceries", Shared).await;
    let id = add(&site, &list, vec![titled("Milk")]).await.remove(0);
    let todos = site.page("/todos", &site.owner).await;
    assert!(todos.contains("Chores") && !todos.contains("Groceries"));

    for (action, is_done) in [(complete(&id), true), (reopen(&id), false)] {
        site.submit(&action, &site.member, &[]).await;
        let page = site.page("/lists", &site.owner).await;
        let shown = content(&page);
        assert!(!shown.contains("Chores"));
        let (active, done) = shown.split_once("id=\"done\"").unwrap_or((shown, ""));
        assert_eq!(active.contains("Groceries"), !is_done, "{action}");
        assert_eq!(done.contains("Groceries"), is_done, "{action}");
    }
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
async fn pages_have_only_the_modules_that_are_on() {
    for (modules, notes, tasks) in [
        (vec![Module::Notes, Module::Tasks], true, true),
        (vec![Module::Notes], true, false),
        (vec![Module::Tasks], false, true),
    ] {
        let mut site = Site::new().await;
        let config = &mut site.family.app.state.config;
        Arc::get_mut(config).unwrap().modules = modules;
        let dashboard = site.page("/", &site.owner).await;
        for (link, is_on) in [("/notes", notes), ("/todos", tasks), ("/lists", tasks)] {
            let link = format!("href=\"{link}\"");
            assert_eq!(content(&dashboard).contains(&link), is_on, "{link}");
        }
        let mut paths = vec!["/".to_owned(), "/connect".to_owned()];
        if tasks {
            paths.extend(["/todos", "/lists"].map(str::to_owned));
        }
        if notes {
            let list = site.page("/notes", &site.owner).await;
            assert!(list.contains("href=\"/trash\"") && list.contains("href=\"/folders\""));
            let pages = ["/notes", "/search?q=x", "/notes/new", "/folders", "/trash"];
            paths.extend(pages.map(str::to_owned));
            let (family, id) = (&site.family, site.private().await.info.id);
            // Only a changed note has an earlier version to show.
            let changed = family.write(&family.owner, &id, "New").await;
            changed.unwrap();
            paths.extend(note_pages(&id));
            paths.retain(|path| !path.ends_with("/download"));
        }
        for path in paths {
            let page = site.page(&path, &site.owner).await;
            assert_eq!(page.contains("action=\"/search\""), notes, "{path}");
            assert!(page.contains("href=\"/\""), "{path}");
            assert!(!page.contains("sidebar"), "{path}");
        }
        let status = match tasks {
            true => StatusCode::OK,
            false => StatusCode::NOT_FOUND,
        };
        for path in ["/todos", "/lists"] {
            let response = site.get(path, &site.owner).await;
            assert_eq!(response.status(), status, "{path}");
        }
        if !tasks {
            assert_eq!(site.get(UNKNOWN, &site.owner).await.status(), status);
            // Both forms would change their task if the routes existed.
            let list = new_list(&site, "Home", Shared).await;
            let forms = add_both(&site, &list).await;
            let before = states(&site).await;
            for path in forms {
                let refused = site.post(&path, &site.owner, &[]).await;
                assert_eq!(refused.status(), status, "{path}");
            }
            assert_eq!(states(&site).await, before);
        }
    }
}
