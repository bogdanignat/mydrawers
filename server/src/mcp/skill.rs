//! The skill that teaches an app to use the memory: one static file, without any data of the group.

use std::sync::LazyLock;

use rmcp::{
    ErrorData,
    model::{
        CacheScope, GetSkillResult, ListSkillsResult, ResourceContents, Skill, SkillFrontmatter,
        SkillResource, SkillResources,
    },
};
use sha2::{Digest, Sha256};

use super::{caller::Caller, tools::ToolAccess};

pub const URI: &str = "skill://memory/SKILL.md";
const TEXT: &str = include_str!("../../skills/memory/SKILL.md");

static SKILL: LazyLock<Skill> = LazyLock::new(|| {
    let hash = Sha256::digest(TEXT);
    let hash: String = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    let file = SkillResource::new(URI, format!("sha256:{hash}"), TEXT.len() as u64);
    let frontmatter = frontmatter().expect("checked by a test");
    Skill::new(URI, frontmatter, SkillResources::Files(vec![file]))
});

/// The file has only these two fields, each on one line and without quotes.
fn frontmatter() -> Option<SkillFrontmatter> {
    let fields = TEXT.strip_prefix("---\nname: ")?;
    let (name, rest) = fields.split_once("\ndescription: ")?;
    let (description, _) = rest.split_once("\n---\n")?;
    Some(SkillFrontmatter::new(name, description))
}

fn check(caller: &Caller) -> Result<(), ErrorData> {
    if caller.may_use_memory() {
        return Ok(());
    }
    let refusal = ToolAccess::AnyMember.refusal(caller);
    Err(ErrorData::invalid_request(refusal, None))
}

pub fn list(caller: &Caller) -> Result<ListSkillsResult, ErrorData> {
    check(caller)?;
    let list = ListSkillsResult::with_all_items(vec![SKILL.clone()]);
    // The answer depends on the token.
    Ok(list.with_cache_scope(CacheScope::Private))
}

pub fn get(caller: &Caller, uri: &str) -> Result<GetSkillResult, ErrorData> {
    check(caller)?;
    if uri != URI {
        return Err(ErrorData::invalid_params("There is no such skill.", None));
    }
    Ok(GetSkillResult::new(SKILL.clone()).with_cache_scope(CacheScope::Private))
}

/// The bytes that the digest is about.
pub fn read(caller: &Caller) -> Result<ResourceContents, ErrorData> {
    check(caller)?;
    Ok(ResourceContents::text(TEXT, URI).with_mime_type("text/markdown"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frontmatter_is_plain_yaml_with_only_a_name_and_a_description() {
        let SkillFrontmatter {
            name, description, ..
        } = SKILL.frontmatter.clone();
        assert_eq!(name, "memory");
        // Otherwise a YAML parser would read another value, and the clients refuse the skill.
        for special in ["\n", ": ", " #", "---"] {
            assert!(!description.contains(special), "{special:?}");
        }
        assert!(description.starts_with(char::is_alphabetic));
        assert!(!description.ends_with([':', ' ']));
        assert!(TEXT.lines().count() < 60);
    }
}
