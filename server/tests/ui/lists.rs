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
    for path in ["/todos", &path] {
        let page = site.page(path, &site.owner).await;
        assert!(content(&page).contains("Shared by you"), "{path}");
        assert!(!content(&page).contains(">Private<"), "{path}");
    }

    let page = site.page(&path, &site.member).await;
    let (open, done) = content(&page).split_once("id=\"done\"").unwrap();
    for expected in [
        "&#60;b&#62;Water&#60;/b&#62; the plants",
        "Line 1\n&#60;i&#62;Line 2&#60;/i&#62;",
        "From 4 Jan 2027, 18:00 (Europe/Bucharest)",
        "Repeats every day",
        "Assigned to you",
        "Shared by Ana",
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

    let index = site.page("/todos", &site.owner).await;
    is_still("/todos", &index);
    let page = site.page(&path, &site.owner).await;
    for (path, page) in [("/todos", &index), (&path, &page)] {
        let current = "href=\"/todos\" aria-current=\"page\"";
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
async fn each_kind_of_list_has_its_own_page() {
    let site = Site::new().await;
    for (path, nothing) in [
        ("/todos", "There are no to-do lists here."),
        ("/lists", "There are no checklists here."),
    ] {
        let empty = site.page(path, &site.owner).await;
        assert!(content(&empty).contains(nothing), "{path}");
    }

    let todo = list_of(&site, Todo, "Chores", Private).await;
    let checklist = list_of(&site, Checklist, "Groceries", Private).await;
    for (index, title, list, other) in [
        ("/todos", "To-dos", &todo, &checklist),
        ("/lists", "Lists", &checklist, &todo),
    ] {
        let page = site.page(index, &site.owner).await;
        assert!(page.contains(&format!("<title>{title} · mydrawers</title>")));
        let shown = content(&page);
        assert!(shown.contains(&list.name) && !shown.contains(&other.name));
        assert!(!shown.contains("There are no"), "{index}");

        let detail = site.page(&format!("/lists/{}", list.id), &site.owner).await;
        for page in [&page, &detail] {
            let current = format!("href=\"{index}\" aria-current=\"page\"");
            assert!(page.contains(&current), "{index}");
            assert_eq!(page.matches("aria-current=\"page\"").count(), 1);
            assert!(content(page).contains(">Private<"), "{index}");
            assert!(!content(page).contains("Shared by"), "{index}");
        }
    }
}

#[tokio::test]
async fn a_checklist_with_everything_checked_off_is_done() {
    let site = Site::new().await;
    let list = list_of(&site, Checklist, "Groceries", Shared).await;
    list_of(&site, Checklist, "Empty", Shared).await;
    let id = add(&site, &list, vec![titled("Milk")]).await.remove(0);
    // A to-do list is never done.
    let chores = new_list(&site, "Chores", Shared).await;
    let chore = add(&site, &chores, vec![titled("Sweep")]).await.remove(0);
    site.submit(&complete(&chore), &site.owner, &[]).await;
    let todos = site.page("/todos", &site.owner).await;
    assert!(content(&todos).contains("Chores") && !content(&todos).contains(">Done<"));

    let path = format!("/lists/{}", list.id);
    for (action, is_done) in [(complete(&id), true), (reopen(&id), false)] {
        site.submit(&action, &site.member, &[]).await;
        let page = site.page("/lists", &site.owner).await;
        let shown = content(&page);
        for control in ["<form", "<button", "hx-"] {
            assert!(!shown.contains(control), "{control}");
        }
        let (active, done) = shown.split_once("id=\"done\"").unwrap_or((shown, ""));
        assert!(active.contains("Empty") && !done.contains("Empty"));
        assert_eq!(active.contains("Groceries"), !is_done);
        assert_eq!(done.contains("Groceries"), is_done);
        assert_eq!(done.contains(&format!("href=\"{path}\"")), is_done);
        assert_eq!(done.contains("<span>Done</span>"), is_done);
        assert_eq!(done.contains("line-through"), is_done);

        let detail = site.page(&path, &site.owner).await;
        let (header, _) = content(&detail).split_once("</header>").unwrap();
        assert_eq!(header.contains("<span>Done</span>"), is_done);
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
            for link in ["href=\"/todos\"", "href=\"/lists\""] {
                assert_eq!(page.contains(link), tasks, "{path}: {link}");
            }
            for link in ["href=\"/trash\"", "href=\"/folders\"", "action=\"/search\""] {
                assert_eq!(page.contains(link), notes, "{path}: {link}");
            }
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
