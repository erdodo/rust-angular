use axum::{
    Router,
    body::Body,
    extract::{Request, State, WebSocketUpgrade, ws::Message},
    http::{HeaderValue, Method, StatusCode, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use notify::{Event, EventKind, RecursiveMode, Watcher};
use std::{
    error::Error,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tempfile::{TempDir, tempdir};
use tokio::{process::Command, sync::watch};
use tower::ServiceExt;
use tower_http::services::ServeDir;

type CompileError = Box<dyn Error + Send + Sync>;

struct Build {
    _directory: Option<TempDir>,
    index: String,
    static_root: PathBuf,
    generation: u64,
}

type Published = watch::Receiver<Option<Arc<Build>>>;

struct AngularTarget {
    project: String,
    configuration: Option<String>,
    seed: Option<PathBuf>,
}

impl Build {
    fn from_dist(
        root: PathBuf,
        directory: Option<TempDir>,
        generation: u64,
    ) -> Result<Self, CompileError> {
        let static_root = if root.join("browser/index.html").is_file() {
            root.join("browser")
        } else {
            root
        };
        let index = std::fs::read_to_string(static_root.join("index.html"))?;
        Ok(Self {
            _directory: directory,
            index,
            static_root,
            generation,
        })
    }
}

async fn compile(
    repo: &Path,
    target: &AngularTarget,
    generation: u64,
) -> Result<Build, CompileError> {
    if generation == 1
        && let Some(seed) = &target.seed
    {
        return Build::from_dist(seed.clone(), None, generation);
    }
    let directory = tempdir()?;
    let mut command = Command::new("node");
    command
        .arg(repo.join("node_modules/@angular/cli/bin/ng.js"))
        .args(["build", &target.project]);
    if let Some(configuration) = &target.configuration {
        command.args(["--configuration", configuration]);
    }
    let status = command
        .arg("--output-path")
        .arg(directory.path())
        .current_dir(repo)
        .env("CI", "true")
        .env("NG_CLI_ANALYTICS", "false")
        .env("NG_BUILD_MAX_WORKERS", "1")
        .kill_on_drop(true)
        .status()
        .await?;
    if !status.success() {
        return Err(format!("Angular build exited with {status}").into());
    }
    Build::from_dist(directory.path().to_path_buf(), Some(directory), generation)
}

async fn build_loop(
    repo: PathBuf,
    target: AngularTarget,
    mut changes: watch::Receiver<()>,
    published: watch::Sender<Option<Arc<Build>>>,
) {
    let mut generation = 0;
    loop {
        let started = std::time::Instant::now();
        let result = compile(&repo, &target, generation + 1).await;
        match result {
            Ok(build) => {
                generation = build.generation;
                published.send_replace(Some(Arc::new(build)));
                eprintln!("Published build {generation} in {:?}", started.elapsed());
            }
            Err(error) => eprintln!("Build failed: {error}"),
        }
        if changes.changed().await.is_err() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
        changes.borrow_and_update();
    }
}

async fn updates(State(mut published): State<Published>, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(move |mut socket| async move {
        loop {
            let generation = published
                .borrow_and_update()
                .as_ref()
                .map_or(0, |build| build.generation);
            if socket
                .send(Message::Text(generation.to_string().into()))
                .await
                .is_err()
            {
                break;
            }
            loop {
                tokio::select! {
                    changed = published.changed() => {
                        if changed.is_err() {
                            return;
                        }
                        break;
                    }
                    incoming = socket.recv() => {
                        match incoming {
                            None | Some(Ok(Message::Close(_)) | Err(_)) => return,
                            _ => {}
                        }
                    }
                }
            }
        }
    })
}

fn no_store(mut response: Response) -> Response {
    response
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

fn index(build: &Build) -> Response {
    let script = format!(
        r#"<script>(() => {{
        const build = "{}";
        function connect() {{
          const endpoint = new URL("/__rust_dev/updates", location.href);
          endpoint.protocol = endpoint.protocol === "https:" ? "wss:" : "ws:";
          const socket = new WebSocket(endpoint);
          socket.addEventListener("message", (event) => {{
            if (event.data !== "0" && event.data !== build) location.reload();
          }});
          socket.addEventListener("close", () => setTimeout(connect, 1000));
        }}
        connect();
        }})();</script>"#,
        build.generation
    );
    no_store(
        Html(
            build
                .index
                .replacen("</body>", &format!("{script}</body>"), 1),
        )
        .into_response(),
    )
}

async fn serve(State(published): State<Published>, request: Request) -> Response {
    let Some(build) = published.borrow().clone() else {
        return no_store(
            (
                StatusCode::SERVICE_UNAVAILABLE,
                "Waiting for the first successful build",
            )
                .into_response(),
        );
    };
    if *request.method() == Method::GET && matches!(request.uri().path(), "/" | "/index.html") {
        return index(&build);
    }
    let navigation = *request.method() == Method::GET
        && request
            .headers()
            .get(header::ACCEPT)
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.contains("text/html"));
    let response = ServeDir::new(&build.static_root)
        .oneshot(request)
        .await
        .expect("ServeDir is infallible");
    if response.status() == StatusCode::NOT_FOUND && navigation {
        return index(&build);
    }
    let (parts, body) = response.into_parts();
    let stream = futures_guard::hold(Body::new(body).into_data_stream(), build);
    no_store(Response::from_parts(parts, Body::from_stream(stream)))
}

mod futures_guard {
    use crate::Build;
    use axum::body::{BodyDataStream, Bytes};
    use std::sync::Arc;

    pub fn hold(
        mut body: BodyDataStream,
        build: Arc<Build>,
    ) -> impl futures_util::Stream<Item = Result<Bytes, axum::Error>> {
        async_stream::stream! {
            use futures_util::StreamExt;
            let _build = build;
            while let Some(chunk) = body.next().await {
                yield chunk;
            }
        }
    }
}

#[tokio::main]
async fn main() -> Result<(), CompileError> {
    let usage = "Usage: rust-angular <angular-folder> [--project NAME] [--configuration NAME] [--initial-dist DIST] [--port PORT]";
    let mut args = std::env::args_os().skip(1);
    let first = args.next().ok_or(usage)?;
    if first == "--help" || first == "-h" {
        println!("{usage}");
        return Ok(());
    }
    let repo = PathBuf::from(first).canonicalize()?;
    let workspace: serde_json::Value =
        serde_json::from_slice(&std::fs::read(repo.join("angular.json"))?)?;
    let projects = workspace["projects"]
        .as_object()
        .ok_or("Expected projects in angular.json")?;
    let mut project = None;
    let mut configuration = None;
    let mut seed = None;
    let mut port = 4200u16;
    while let Some(flag) = args.next() {
        let value = args.next().ok_or(usage)?;
        match flag.to_str() {
            Some("--project") => project = Some(value.into_string().map_err(|_| usage)?),
            Some("--configuration") => {
                configuration = Some(value.into_string().map_err(|_| usage)?)
            }
            Some("--port") => port = value.to_str().ok_or(usage)?.parse()?,
            Some("--initial-dist") => seed = Some(PathBuf::from(value).canonicalize()?),
            _ => return Err(usage.into()),
        }
    }
    let mut applications = projects
        .iter()
        .filter(|(_, entry)| entry["projectType"] == "application");
    let project = match project {
        Some(name) => name,
        None => {
            let (name, _) = applications.next().ok_or("No Angular application found")?;
            if applications.next().is_some() {
                return Err("Multiple Angular applications found. Use --project NAME.".into());
            }
            name.clone()
        }
    };
    let entry = projects
        .get(&project)
        .ok_or("Project not found in angular.json")?;
    let build = &entry["architect"]["build"];
    if entry["projectType"] != "application" || build.is_null() {
        return Err("Expected an Angular application with an architect.build target".into());
    }
    if configuration.is_none() && build["configurations"].get("development").is_some() {
        configuration = Some("development".into());
    }
    if !repo.join("node_modules/@angular/cli/bin/ng.js").is_file() {
        return Err(
            "Install the Angular workspace dependencies first; local Angular CLI was not found."
                .into(),
        );
    }

    let (changes, changed) = watch::channel(());
    let mut watcher =
        notify::recommended_watcher(move |event: notify::Result<Event>| match event {
            Ok(event) if !matches!(event.kind, EventKind::Access(_)) => {
                changes.send_replace(());
            }
            Err(error) => eprintln!("Watcher error: {error}"),
            _ => {}
        })?;
    let mut roots: Vec<_> = projects
        .values()
        .filter_map(|project| {
            let root = project["sourceRoot"]
                .as_str()
                .filter(|root| !root.is_empty())
                .or_else(|| project["root"].as_str().filter(|root| !root.is_empty()))?;
            let path = repo.join(root).canonicalize().ok()?;
            (path.is_dir() && path.starts_with(&repo) && path != repo).then_some(path)
        })
        .collect();
    roots.sort();
    let mut watched = Vec::<PathBuf>::new();
    for root in roots {
        if !watched.iter().any(|parent| root.starts_with(parent)) {
            watcher.watch(&root, RecursiveMode::Recursive)?;
            watched.push(root);
        }
    }
    if watched.is_empty() {
        return Err("No project source directories found in angular.json".into());
    }
    let target = AngularTarget {
        project,
        configuration,
        seed,
    };
    let listener = tokio::net::TcpListener::bind(("localhost", port)).await?;
    let (published, builds) = watch::channel(None);
    let worker = tokio::spawn(build_loop(repo, target, changed, published));
    let app = Router::new()
        .route("/__rust_dev/updates", get(updates))
        .fallback(serve)
        .with_state(builds);
    eprintln!(
        "Listening at http://localhost:{}",
        listener.local_addr()?.port()
    );
    let stop_worker = worker.abort_handle();
    let result = axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            let _ = tokio::signal::ctrl_c().await;
            stop_worker.abort();
        })
        .await;
    worker.abort();
    let _ = worker.await;
    result?;
    Ok(())
}
