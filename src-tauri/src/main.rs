// CV Studio: native shell around the app's core and its Python worker.
//
// Rendering a CV means running RenderCV, which is Python, so the app cannot be
// pure Rust without reimplementing its Typst templating. Rather than making the
// user install a Python toolchain, the Python side is frozen with PyInstaller
// and shipped as a bundled resource. This shell starts it as a worker on a pipe
// (crates/core) and serves the page and every request through its own `cvs`
// scheme, so nothing listens on a network port for the app: no other program
// on the machine can reach the user's documents through it.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use cvstudio_core::{api, csp, prefs, Request, Router, Worker, WorkerSpec};
use tauri::http;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const SERVER_EXE: &str = if cfg!(windows) {
    "cv-studio-server.exe"
} else {
    "cv-studio-server"
};
const STARTUP_TIMEOUT: Duration = Duration::from_secs(300);
const SLOW_NOTICE_AFTER: Duration = Duration::from_secs(45);

/// The scheme the app's page and requests go through.
const SCHEME: &str = "cvs";

/// Where the page lives. WebView2 on Windows reaches a custom scheme as
/// `http://<scheme>.localhost`; the other webviews as `<scheme>://localhost`.
fn app_url() -> tauri::Url {
    let url = if cfg!(windows) {
        format!("http://{SCHEME}.localhost/")
    } else {
        format!("{SCHEME}://localhost/")
    };
    url.parse().expect("a valid URL")
}

/// The router once the worker is up, and the worker, to stop it on exit.
#[derive(Default)]
struct Core {
    router: Mutex<Option<Arc<Router>>>,
    worker: Mutex<Option<Arc<Worker>>>,
}

impl Core {
    fn router(&self) -> Option<Arc<Router>> {
        self.router
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    fn stop(&self) {
        self.router.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(w) = self.worker.lock().unwrap_or_else(|e| e.into_inner()).take() {
            w.stop();
        }
    }
}

/// Find the frozen server: bundled resource first, then dev build output.
fn locate_server(app: &tauri::AppHandle) -> Option<PathBuf> {
    let mut candidates = Vec::with_capacity(4);
    if let Ok(dir) = app.path().resource_dir() {
        candidates.push(dir.join("server-dist").join(SERVER_EXE));
        candidates.push(dir.join(SERVER_EXE));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(d) = exe.parent() {
            candidates.push(d.join("server-dist").join(SERVER_EXE));
            candidates.push(
                d.join("../../../server/dist/cv-studio-server")
                    .join(SERVER_EXE),
            );
        }
    }
    candidates.into_iter().find(|p| p.is_file())
}

/// How to start the worker: the bundled frozen one, or, in a debug build with
/// `CVSTUDIO_PYTHON` set, the source checkout's with that interpreter:
///     CVSTUDIO_PYTHON=server/.venv/bin/python cargo run
fn worker_spec(app: &tauri::AppHandle) -> Option<WorkerSpec> {
    #[cfg(debug_assertions)]
    if let Some(python) = std::env::var_os("CVSTUDIO_PYTHON") {
        let server = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../server");
        let mut spec = WorkerSpec::new(python).arg(server.join("server_main.py"));
        spec.cwd = Some(server);
        return Some(with_worker_args(spec));
    }
    let exe = locate_server(app)?;
    let mut spec = WorkerSpec::new(&exe);
    spec.cwd = exe.parent().map(PathBuf::from);
    Some(with_worker_args(spec))
}

fn with_worker_args(spec: WorkerSpec) -> WorkerSpec {
    let mut spec = spec
        .arg("--worker")
        .arg("--parent-pid")
        .arg(std::process::id().to_string())
        .arg("--app-version")
        .arg(env!("CARGO_PKG_VERSION"));
    if let Ok(t) = SystemTime::now().duration_since(UNIX_EPOCH) {
        spec = spec.arg("--spawned-at").arg(t.as_millis().to_string());
    }
    if let Some(ws) = std::env::var_os("CVSTUDIO_WORKSPACE") {
        spec = spec.arg("--workspace").arg(ws);
    }
    spec.ready_timeout = STARTUP_TIMEOUT;
    spec
}

/// Answer one request to the `cvs` scheme, through the core.
fn serve(core: Option<Arc<Router>>, req: http::Request<Vec<u8>>) -> http::Response<Vec<u8>> {
    let Some(router) = core else {
        return http::Response::builder()
            .status(503)
            .header("Content-Type", "text/plain; charset=utf-8")
            .body(b"CV Studio is starting.".to_vec())
            .expect("a valid response");
    };
    let target = req
        .uri()
        .path_and_query()
        .map(|p| p.as_str().to_string())
        .unwrap_or_else(|| "/".into());
    let head = req.method() == http::Method::HEAD;
    let method = req.method().as_str().to_string();
    let request = Request::new(&method, &target, req.into_body());
    let mut reply = router.dispatch(&request);
    let policy = csp::harden(&mut reply);
    let mut out = http::Response::builder()
        .status(reply.status)
        .header("Content-Type", &reply.ctype)
        .header("Cache-Control", "no-store")
        .header("X-Content-Type-Options", "nosniff");
    if let Some(p) = policy {
        out = out.header("Content-Security-Policy", p);
    }
    if let Some(d) = reply.disposition() {
        out = out.header("Content-Disposition", d);
    }
    let body = if head { Vec::new() } else { reply.body };
    out.body(body).unwrap_or_else(|_| {
        http::Response::builder()
            .status(500)
            .body(Vec::new())
            .expect("a valid response")
    })
}

/// Whether closing the window should hide to tray (only when notifications are on).
fn keep_running() -> bool {
    let Some(v) = prefs::path().and_then(|p| prefs::load(&p)) else {
        return false;
    };
    let flag = |k: &str, default: bool| v.get(k).and_then(|x| x.as_bool()).unwrap_or(default);
    flag("notify", false) && flag("keep_running", true)
}

fn show_main(app: &tauri::AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn stop_server(app: &tauri::AppHandle) {
    if let Some(core) = app.try_state::<Core>() {
        core.stop();
    }
}

fn js_quote(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".to_string())
}

#[cfg(debug_assertions)]
fn navigate_to(window: &WebviewWindow, url: &str) {
    let _ = window.eval(format!("location.replace({})", js_quote(url)));
}

fn show_error(window: &WebviewWindow, msg: &str) {
    let _ = window.eval(format!(
        "window.studioError && window.studioError({})",
        js_quote(msg)
    ));
}

fn setup_tray(app: &tauri::App) -> tauri::Result<()> {
    let open_i = MenuItem::with_id(app, "open", "Open CV Studio", true, None::<&str>)?;
    let quit_i = MenuItem::with_id(app, "quit", "Quit CV Studio", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open_i, &quit_i])?;
    let mut tray = TrayIconBuilder::with_id("main")
        .tooltip("CV Studio")
        .menu(&menu)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_main(app),
            "quit" => {
                stop_server(app);
                app.exit(0);
            }
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        tray = tray.icon(icon.clone());
    }
    let _ = tray.build(app);
    Ok(())
}

/// Start the worker, then show the app. The first start of a frozen app can
/// take a while (it unpacks itself), so the loading page is told if it is slow.
fn launch(handle: tauri::AppHandle, window: WebviewWindow) {
    let spec = worker_spec(&handle);
    std::thread::spawn(move || {
        let Some(spec) = spec else {
            show_error(
                &window,
                "The renderer is missing from this installation. Reinstall CV Studio.",
            );
            return;
        };
        let worker = Arc::new(Worker::new(spec));
        if let Some(core) = handle.try_state::<Core>() {
            *core.worker.lock().unwrap_or_else(|e| e.into_inner()) = Some(worker.clone());
        }

        let slow = {
            let window = window.clone();
            let started = Instant::now();
            let done = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let flag = done.clone();
            std::thread::spawn(move || {
                while started.elapsed() < SLOW_NOTICE_AFTER {
                    if flag.load(std::sync::atomic::Ordering::SeqCst) {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(250));
                }
                if !flag.load(std::sync::atomic::Ordering::SeqCst) {
                    let _ = window.eval("window.studioSlow && window.studioSlow()");
                }
            });
            done
        };
        let started = worker.start();
        slow.store(true, std::sync::atomic::Ordering::SeqCst);
        if let Err(e) = started {
            show_error(&window, &format!("The renderer could not start: it {e}."));
            return;
        }

        let router = Arc::new(api::router(worker));
        if let Some(core) = handle.try_state::<Core>() {
            *core.router.lock().unwrap_or_else(|e| e.into_inner()) = Some(router);
        }
        let _ = window.navigate(app_url());
    });
}

fn main() {
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app)
        }))
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            None,
        ))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_notification::init())
        .manage(Core::default())
        // The page and every request it makes. Each is answered on its own
        // thread: a render must not hold up the webview or other requests.
        .register_asynchronous_uri_scheme_protocol(SCHEME, |ctx, request, responder| {
            let core = ctx
                .app_handle()
                .try_state::<Core>()
                .and_then(|c| c.router());
            std::thread::spawn(move || responder.respond(serve(core, request)));
        })
        .setup(|app| {
            setup_tray(app)?;

            let window =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                    .title("CV Studio")
                    .inner_size(1480.0, 960.0)
                    .min_inner_size(940.0, 620.0)
                    .decorations(false)
                    .focused(false)
                    .build()?;

            // Development escape hatch, debug builds only: attach to a dev
            // server already running, and let that page use the window.
            //     python server/dev.py --no-open
            //     CVSTUDIO_DEV_URL=http://127.0.0.1:8722 cargo run
            #[cfg(debug_assertions)]
            if let Ok(dev_url) = std::env::var("CVSTUDIO_DEV_URL") {
                let url = format!("{}/", dev_url.trim_end_matches('/'));
                app.add_capability(
                    tauri::ipc::CapabilityBuilder::new("dev-server")
                        .remote(format!("{url}*"))
                        .window("main")
                        .permission("core:default")
                        .permission("core:window:allow-minimize")
                        .permission("core:window:allow-toggle-maximize")
                        .permission("core:window:allow-is-maximized")
                        .permission("core:window:allow-close")
                        .permission("core:window:allow-start-dragging")
                        .permission("core:window:allow-set-title"),
                )?;
                let w = window.clone();
                std::thread::spawn(move || navigate_to(&w, &url));
                return Ok(());
            }

            launch(app.handle().clone(), window);
            Ok(())
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } if keep_running() => {
                api.prevent_close();
                let _ = window.hide();
            }
            tauri::WindowEvent::Destroyed => stop_server(window.app_handle()),
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("error while building CV Studio");

    app.run(|app, event| match event {
        #[cfg(target_os = "macos")]
        tauri::RunEvent::Reopen { .. } => show_main(app),
        tauri::RunEvent::Exit => stop_server(app),
        _ => {}
    });
}
