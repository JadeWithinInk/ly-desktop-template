use crate::i18n::{Text, text};
use crate::projects::{ProjectIdentity, Projects};
use crate::settings::Preferences;
use crate::tasks::Tasks;
use axum::Router;
use rmcp::{
    ServerHandler,
    handler::server::router::tool::ToolRouter,
    model::{ServerCapabilities, ServerConfig},
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
    },
};
use serde::Serialize;
use std::{net::Ipv4Addr, time::Duration};
use tokio::{net::TcpListener, sync::Mutex, task::JoinHandle};
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub(crate) struct AppTools {
    router: ToolRouter<Self>,
    projects: Projects,
    tasks: Tasks,
}

impl AppTools {
    #[allow(dead_code)]
    pub(crate) fn current_project(&self) -> Option<ProjectIdentity> {
        self.projects.current()
    }

    #[allow(dead_code)]
    pub(crate) fn tasks(&self) -> &Tasks {
        &self.tasks
    }
}

#[rmcp::tool_handler(router = self.router)]
impl ServerHandler for AppTools {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
    }
}

struct Running {
    port: u16,
    cancel: CancellationToken,
    handle: JoinHandle<()>,
}

impl Running {
    fn serve(listener: TcpListener, port: u16, tools: AppTools) -> Self {
        let cancel = CancellationToken::new();
        let config = StreamableHttpServerConfig::default()
            .with_allowed_hosts([format!("127.0.0.1:{port}"), format!("localhost:{port}")])
            .with_allowed_origins([
                format!("http://127.0.0.1:{port}"),
                format!("http://localhost:{port}"),
            ])
            .with_legacy_session_mode(false)
            .with_json_response(true)
            .with_cancellation_token(cancel.child_token());
        let service = StreamableHttpService::<AppTools, LocalSessionManager>::new(
            move || Ok(tools.clone()),
            Default::default(),
            config,
        );
        let app = Router::new().nest_service("/mcp", service);
        let token = cancel.clone();
        let handle = tokio::spawn(async move {
            if let Err(error) = axum::serve(listener, app)
                .with_graceful_shutdown(token.cancelled_owned())
                .await
            {
                tracing::warn!(%error, "本机 MCP 服务已停止");
            }
        });
        Self {
            port,
            cancel,
            handle,
        }
    }

    async fn stop(mut self) {
        self.cancel.cancel();
        if tokio::time::timeout(Duration::from_secs(2), &mut self.handle)
            .await
            .is_err()
        {
            self.handle.abort();
            let _ = (&mut self.handle).await;
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.cancel.cancel();
        self.handle.abort();
    }
}

pub struct Mcp {
    server: Mutex<Option<Running>>,
    router: ToolRouter<AppTools>,
    projects: Projects,
    tasks: Tasks,
}

#[derive(Serialize)]
pub struct Status {
    enabled: bool,
    port: u16,
    url: Option<String>,
}

impl Mcp {
    pub fn new(projects: Projects, tasks: Tasks, router: ToolRouter<AppTools>) -> Self {
        Self {
            server: Mutex::default(),
            router,
            projects,
            tasks,
        }
    }

    fn tools(&self) -> AppTools {
        AppTools {
            router: self.router.clone(),
            projects: self.projects.clone(),
            tasks: self.tasks.clone(),
        }
    }

    pub async fn restore(&self, prefs: &Preferences) -> Result<(), Text> {
        let saved = prefs.get();
        if saved.mcp_enabled {
            self.configure(prefs, true, saved.mcp_port, false).await?;
        }
        Ok(())
    }

    async fn configure(
        &self,
        prefs: &Preferences,
        enabled: bool,
        port: u16,
        persist: bool,
    ) -> Result<Status, Text> {
        if port == 0 {
            return Err(text!("mcp.portRange", min = 1, max = 65535));
        }
        let mut server = self.server.lock().await;
        let live_port = Self::live_port(server.as_ref());
        let requested = enabled.then_some(port);
        let listener = if enabled && live_port != requested {
            Some(
                TcpListener::bind((Ipv4Addr::LOCALHOST, port))
                    .await
                    .map_err(|e| text!("mcp.listenFailed", port = port, error = e))?,
            )
        } else {
            None
        };
        if persist {
            prefs.update(|s| {
                s.mcp_enabled = enabled;
                s.mcp_port = port;
            })?;
        }
        if live_port != requested || !enabled {
            let old = server.take();
            *server = listener.map(|socket| Running::serve(socket, port, self.tools()));
            if let Some(old) = old {
                old.stop().await;
            }
        }
        Ok(Self::status_for(server.as_ref(), port))
    }

    pub async fn status(&self, configured_port: u16) -> Status {
        Self::status_for(self.server.lock().await.as_ref(), configured_port)
    }

    fn live_port(running: Option<&Running>) -> Option<u16> {
        running.filter(|r| !r.handle.is_finished()).map(|r| r.port)
    }

    fn status_for(running: Option<&Running>, configured_port: u16) -> Status {
        let port = Self::live_port(running);
        Status {
            enabled: port.is_some(),
            port: port.unwrap_or(configured_port),
            url: port.map(|p| format!("http://127.0.0.1:{p}/mcp")),
        }
    }
}

#[tauri::command]
pub async fn mcp_status(
    state: tauri::State<'_, Mcp>,
    prefs: tauri::State<'_, Preferences>,
) -> Result<Status, Text> {
    Ok(state.status(prefs.get().mcp_port).await)
}

#[tauri::command]
pub async fn mcp_configure(
    state: tauri::State<'_, Mcp>,
    prefs: tauri::State<'_, Preferences>,
    enabled: bool,
    port: u16,
) -> Result<Status, Text> {
    state.configure(&prefs, enabled, port, true).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::Registry;
    use crate::tasks::{NewTask, TaskStatus};
    use serde_json::{Value, json};

    #[rmcp::tool_router(router = sample_tools)]
    impl AppTools {
        #[rmcp::tool(description = "Example tool")]
        fn example(&self) -> String {
            "sample-reply".into()
        }
    }

    #[rmcp::tool_router(router = project_tools)]
    impl AppTools {
        #[rmcp::tool(description = "Current project")]
        fn current_project_name(&self) -> String {
            self.current_project()
                .map_or("no-project".into(), |project| project.name)
        }
    }

    #[rmcp::tool_router(router = task_tools)]
    impl AppTools {
        #[rmcp::tool(description = "Start a task in the current project")]
        fn start_sample_task(&self) -> String {
            let task = NewTask {
                module: "sample",
                title: "Sample task".into(),
                project_id: self.current_project().map(|project| project.id),
            };
            self.tasks()
                .start(task, |task| async move {
                    task.progress(Some(0.5), "halfway");
                    Ok(task.project()?.name().into())
                })
                .map_or_else(|error| error.to_string(), |id| id.to_string())
        }
    }

    fn workspace() -> (tempfile::TempDir, Projects) {
        let dir = tempfile::tempdir().unwrap();
        let projects = Projects::open(dir.path()).unwrap();
        (dir, projects)
    }

    fn tools(router: ToolRouter<AppTools>, projects: &Projects) -> AppTools {
        AppTools {
            router,
            projects: projects.clone(),
            tasks: Tasks::new(projects.clone()),
        }
    }

    async fn request(url: &str, method: &str, params: Value) -> Value {
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
        reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .post(url)
            .header("accept", "application/json, text/event-stream")
            .header("mcp-protocol-version", "2025-03-26")
            .json(&json!({"jsonrpc":"2.0","id":1,"method":method,"params":params}))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap()
    }

    #[tokio::test]
    async fn empty_template_and_registered_tool_have_distinct_discovery_and_call_results() {
        let (_dir, projects) = workspace();
        for (router, registered) in [(ToolRouter::new(), false), (AppTools::sample_tools(), true)] {
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
            let port = listener.local_addr().unwrap().port();
            let running = Running::serve(listener, port, tools(router, &projects));
            let url = format!("http://127.0.0.1:{port}/mcp");
            let list = request(&url, "tools/list", json!({})).await;
            let tools = list["result"]["tools"]
                .as_array()
                .expect("tools/list must succeed");
            if registered {
                assert_eq!(tools[0]["name"], "example");
                let call =
                    request(&url, "tools/call", json!({"name":"example","arguments":{}})).await;
                assert_eq!(call["result"]["content"][0]["text"], "sample-reply");
            } else {
                assert!(tools.is_empty());
            }
            running.stop().await;
            assert!(TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await.is_ok());
        }
    }

    #[tokio::test]
    async fn registered_tool_reads_current_project_as_it_changes() {
        let (_dir, projects) = workspace();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let running = Running::serve(listener, port, tools(AppTools::project_tools(), &projects));
        let url = format!("http://127.0.0.1:{port}/mcp");
        let current = async || {
            let params = json!({"name":"current_project_name","arguments":{}});
            let call = request(&url, "tools/call", params).await;
            call["result"]["content"][0]["text"].clone()
        };
        assert_eq!(current().await, "no-project");
        projects.create("A".into(), "".into()).unwrap();
        assert_eq!(current().await, "A");
        let listed = serde_json::to_value(projects.create("B".into(), "".into()).unwrap()).unwrap();
        assert_eq!(current().await, "A");
        let second = listed["projects"]
            .as_array()
            .unwrap()
            .iter()
            .find(|project| project["name"] == "B")
            .unwrap();
        projects.switch(second["id"].as_str().unwrap()).unwrap();
        assert_eq!(current().await, "B");
        running.stop().await;
    }

    #[tokio::test]
    async fn registered_tool_starts_task_bound_to_current_project() {
        let (_dir, projects) = workspace();
        let tools = tools(AppTools::task_tools(), &projects);
        let tasks = tools.tasks.clone();
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let running = Running::serve(listener, port, tools);
        let url = format!("http://127.0.0.1:{port}/mcp");
        projects.create("A".into(), "".into()).unwrap();
        let params = json!({"name":"start_sample_task","arguments":{}});
        let call = request(&url, "tools/call", params).await;
        let id: u64 = call["result"]["content"][0]["text"]
            .as_str()
            .unwrap()
            .parse()
            .unwrap();
        let done = tasks.wait(id).await;
        assert_eq!(done.status, TaskStatus::Succeeded);
        let done = serde_json::to_value(done).unwrap();
        assert_eq!(done["projectName"], "A");
        assert_eq!(done["message"], "A");
        assert_eq!(done["module"], "sample");
        running.stop().await;
    }

    #[tokio::test]
    async fn port_conflict_preserves_previous_endpoint_and_restart_preference() {
        let dir = tempfile::tempdir().unwrap();
        let prefs = Registry::default().open(dir.path()).unwrap();
        let projects = Projects::open(dir.path()).unwrap();
        let state = Mcp::new(projects.clone(), Tasks::new(projects), ToolRouter::new());
        let reserved = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = reserved.local_addr().unwrap().port();
        drop(reserved);
        let status = state.configure(&prefs, true, port, true).await.unwrap();
        let occupied = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let unavailable = occupied.local_addr().unwrap().port();
        assert!(
            state
                .configure(&prefs, true, unavailable, true)
                .await
                .is_err()
        );
        assert_eq!(prefs.get().mcp_port, port);
        let listed = request(status.url.as_ref().unwrap(), "tools/list", json!({})).await;
        assert_eq!(listed["result"]["tools"], json!([]));
        state.configure(&prefs, false, port, true).await.unwrap();
        assert!(
            !Registry::default()
                .open(dir.path())
                .unwrap()
                .get()
                .mcp_enabled
        );
        assert!(TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await.is_ok());
    }
}
