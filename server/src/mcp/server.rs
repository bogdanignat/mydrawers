use std::sync::{Arc, LazyLock};

use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    handler::server::{
        common::reject_cursor,
        tool::{ToolCallContext, ToolRouter},
    },
    model::{
        CacheScope, CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock,
        CustomRequest, CustomResult, ErrorCode, GetSkillRequestParams, GetSkillResult,
        Implementation, ListResourceTemplatesResult, ListResourcesResult, ListSkillsResult,
        ListToolsResult, PaginatedRequestParams, ReadResourceRequestParams, ReadResourceResponse,
        ServerCapabilities, ServerConfig,
    },
    service::RequestContext,
};
use serde_json::json;
use sqlx::SqlitePool;
use tokio::sync::Semaphore;

use super::{
    caller::{Caller, CallerSource},
    events, instructions, note_view, resources, skill,
    tools::{self, ToolAccess},
};
use crate::{
    config::Module,
    outbound::{download::Download, webhook::Post},
    storage::Storage,
    tasks::inbox,
};

static TOOLS: LazyLock<[(ToolAccess, ToolRouter<Server>); 6]> = LazyLock::new(tools::by_module);

/// The files attached in a chat.
#[derive(Clone)]
pub struct Downloads {
    pub download: Download,
    /// Shared with `PUT /uploads`.
    pub slots: Arc<Semaphore>,
}

#[derive(Clone)]
pub struct Server {
    pub(super) db: SqlitePool,
    /// Without a slash at the end, for links to the web app.
    pub(super) public_url: Arc<str>,
    modules: Arc<[Module]>,
    callers: CallerSource,
    /// The content of files, only if a storage is configured.
    pub(super) storage: Option<Storage>,
    pub(super) downloads: Downloads,
    /// Sends the events. They are not supported without it.
    post: Option<Post>,
}

impl Server {
    /// Clients can subscribe to events only with `post`.
    pub fn new(
        db: SqlitePool,
        public_url: &str,
        modules: &[Module],
        callers: CallerSource,
        storage: Option<Storage>,
        downloads: Downloads,
        post: Option<Post>,
    ) -> Self {
        Self {
            db,
            public_url: public_url.into(),
            modules: modules.into(),
            callers,
            storage,
            downloads,
            // All events are about the inbox.
            post: post.filter(|_| inbox::is_used_by(modules)),
        }
    }

    async fn caller(&self, context: &RequestContext<RoleServer>) -> Result<Caller, ErrorData> {
        self.callers.caller(&self.db, &self.modules, context).await
    }

    /// The tools of the enabled modules and those that belong to no module.
    fn tools(&self) -> impl Iterator<Item = &'static (ToolAccess, ToolRouter<Self>)> {
        TOOLS.iter().filter(|(access, _)| match access {
            ToolAccess::Module(module) => self.modules.contains(module),
            ToolAccess::Inbox => inbox::is_used_by(&self.modules),
            ToolAccess::AnyMember | ToolAccess::ServerAdmin => true,
        })
    }
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        // The resources are also for the skill.
        let capabilities = ServerCapabilities::builder()
            .enable_tools()
            .enable_resources();
        // Both have a page that shows them in the chat.
        let has_pages = [Module::Notes, Module::Drawers]
            .iter()
            .any(|module| self.modules.contains(module));
        let mut capabilities = match has_pages {
            true => capabilities
                .enable_extensions_with(note_view::extension())
                .enable_skills()
                .build(),
            false => capabilities.enable_skills().build(),
        };
        if self.post.is_some() {
            capabilities.extra.insert("events".to_owned(), json!({}));
        }
        ServerConfig::new(capabilities)
            .with_server_info(Implementation::new("mydrawers", env!("CARGO_PKG_VERSION")))
            .with_instructions(instructions::for_modules(&self.modules))
    }

    async fn list_tools(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        reject_cursor(request.as_ref())?;
        let caller = self.caller(&context).await?;
        let mut tools = Vec::new();
        for (access, router) in self.tools() {
            let all = router.list_all().into_iter();
            tools.extend(all.filter(|tool| caller.may_use(*access, tool)));
        }
        // The list depends on the token.
        Ok(ListToolsResult::with_all_items(tools).with_cache_scope(CacheScope::Private))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        mut context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let caller = self.caller(&context).await?;
        let found = self
            .tools()
            .find_map(|(access, router)| Some((*access, router, router.get(&request.name)?)));
        let Some((access, router, tool)) = found else {
            return Err(ErrorData::invalid_params("There is no such tool.", None));
        };
        if !caller.may_use(access, tool) {
            let message = access.refusal(&caller);
            return Ok(CallToolResult::error(vec![ContentBlock::text(message)]).into());
        }
        context.extensions.insert(caller);
        router
            .call(ToolCallContext::new(self, request, context))
            .await
    }

    async fn list_resources(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourcesResult, ErrorData> {
        reject_cursor(request.as_ref())?;
        let caller = self.caller(&context).await?;
        resources::list(&self.db, &caller).await
    }

    async fn list_resource_templates(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListResourceTemplatesResult, ErrorData> {
        reject_cursor(request.as_ref())?;
        let caller = self.caller(&context).await?;
        Ok(resources::templates(&caller))
    }

    async fn read_resource(
        &self,
        request: ReadResourceRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<ReadResourceResponse, ErrorData> {
        let caller = self.caller(&context).await?;
        resources::read(&self.db, &caller, request.uri).await
    }

    async fn list_skills(
        &self,
        request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListSkillsResult, ErrorData> {
        reject_cursor(request.as_ref())?;
        let caller = self.caller(&context).await?;
        skill::list(&caller)
    }

    async fn get_skill(
        &self,
        request: GetSkillRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<GetSkillResult, ErrorData> {
        let caller = self.caller(&context).await?;
        skill::get(&caller, &request.uri)
    }

    async fn on_custom_request(
        &self,
        request: CustomRequest,
        context: RequestContext<RoleServer>,
    ) -> Result<CustomResult, ErrorData> {
        let method = events::Method::parse(&request.method);
        let Some((post, method)) = self.post.as_ref().zip(method) else {
            let unknown = ErrorCode::METHOD_NOT_FOUND;
            return Err(ErrorData::new(unknown, request.method, None));
        };
        let caller = self.caller(&context).await?;
        let (modules, params) = (&self.modules, request.params);
        let answer = events::answer(&self.db, post, modules, &caller, method, params).await?;
        Ok(CustomResult::new(answer))
    }
}
