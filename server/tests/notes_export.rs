mod common;

use common::family::Family;
use mydrawers::notes::{export, model::Visibility::Private};

#[tokio::test]
async fn a_note_is_exported_with_its_exact_content() {
    let family = Family::new().await;
    let content = "# Título\r\n\n  text \n";
    let id = family.note("a/b: ../c", content, Private).await.info.id;
    let file = export::note(family.db(), &family.owner, &id).await.unwrap();
    assert_eq!(file.file_name, "a-b- .-c.md");
    assert_eq!(file.content_md, content);
}
