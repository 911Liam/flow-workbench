use crate::icons::{icon_file_path, is_valid_icon_key};
use std::borrow::Cow;
use std::path::{Path, PathBuf};
use wry::http::{Request, Response};
use wry::{NewWindowResponse, WebContext, WebViewBuilder, WebViewBuilderExtWindows};

const ENTRY: &str = "workbench://localhost/index.html";
const WINDOWS_ENTRY: &str = "http://workbench.localhost/index.html";
const DEFAULT_BROWSER_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection";
const NO_GPU_BROWSER_ARGS: &str =
    "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --disable-gpu --disable-gpu-compositing";

#[derive(Default)]
struct IconCache {
    entries: std::collections::HashMap<String, (String, Vec<u8>)>,
    order: std::collections::VecDeque<String>,
}

impl IconCache {
    fn read(&mut self, dir: &Path, key: &str, url: &str) -> Option<Vec<u8>> {
        let limit = crate::runtime::OPTIONS.icon_cache;
        if let Some((version, bytes)) = self.entries.get(key) {
            if version == url {
                return Some(bytes.clone());
            }
        }
        let bytes = std::fs::read(icon_file_path(dir, key)).ok()?;
        if limit > 0 && bytes.len() <= 64 * 1024 {
            if !self.entries.contains_key(key) {
                if self.order.len() >= limit {
                    if let Some(oldest) = self.order.pop_front() {
                        self.entries.remove(&oldest);
                    }
                }
                self.order.push_back(key.to_owned());
            }
            self.entries
                .insert(key.to_owned(), (url.to_owned(), bytes.clone()));
        }
        Some(bytes)
    }
}

#[cfg(test)]
fn asset(request: &Request<Vec<u8>>, icons_dir: Option<&Path>) -> Response<Cow<'static, [u8]>> {
    serve(request, icons_dir, &mut IconCache::default())
}

fn serve(
    request: &Request<Vec<u8>>,
    icons_dir: Option<&Path>,
    cache: &mut IconCache,
) -> Response<Cow<'static, [u8]>> {
    if request.uri().host() == Some("localhost") {
        if let Some(key) = request.uri().path().strip_prefix("/icon/") {
            if is_valid_icon_key(key) {
                if let Some(bytes) =
                    icons_dir.and_then(|dir| cache.read(dir, key, &request.uri().to_string()))
                {
                    return Response::builder()
                        .status(200)
                        .header("Content-Type", "image/png")
                        .header("X-Content-Type-Options", "nosniff")
                        .header(
                            "Cache-Control",
                            if crate::runtime::OPTIONS.icon_version
                                && request.uri().query().is_some_and(|q| q.starts_with("v="))
                            {
                                "private, max-age=31536000, immutable"
                            } else {
                                "no-store"
                            },
                        )
                        .body(Cow::Owned(bytes))
                        .expect("icon response headers");
                }
            }
            return Response::builder()
                .status(404)
                .header("Content-Type", "text/plain")
                .header("X-Content-Type-Options", "nosniff")
                .body(Cow::Borrowed(b"Not found" as &[u8]))
                .expect("static response headers");
        }
    }
    let (status, mime, bytes): (_, _, &[u8]) = match (request.uri().host(), request.uri().path()) {
        (Some("localhost"), "/index.html") => (
            200,
            "text/html; charset=utf-8",
            include_bytes!("../ui/index.html"),
        ),
        (Some("localhost"), "/workbench.css") => (
            200,
            "text/css; charset=utf-8",
            include_bytes!("../ui/workbench.css"),
        ),
        (Some("localhost"), "/workbench.js") => (
            200,
            "text/javascript; charset=utf-8",
            include_bytes!("../ui/workbench.js"),
        ),
        _ => (404, "text/plain", b"Not found"),
    };
    Response::builder()
        .status(status)
        .header("Content-Type", mime)
        .header("X-Content-Type-Options", "nosniff")
        .body(Cow::Borrowed(bytes))
        .expect("static response headers")
}

pub fn builder(
    context: &mut WebContext,
    icons_dir: PathBuf,
    disable_gpu: bool,
) -> WebViewBuilder<'_> {
    let cache = std::sync::Mutex::new(IconCache::default());
    WebViewBuilder::new_with_web_context(context)
        .with_additional_browser_args(if disable_gpu {
            NO_GPU_BROWSER_ARGS
        } else {
            DEFAULT_BROWSER_ARGS
        })
        .with_custom_protocol("workbench".into(), move |_, request| {
            let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
            serve(&request, Some(&icons_dir), &mut cache)
        })
        .with_url(ENTRY)
        .with_navigation_handler(|url| url == WINDOWS_ENTRY)
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
}

#[cfg(test)]
mod tests {
    use super::*;
    use raw_window_handle::{RawWindowHandle, Win32WindowHandle, WindowHandle};
    use std::{
        num::NonZeroIsize,
        sync::mpsc,
        time::{Duration, Instant},
    };
    use windows::core::w;
    use windows::Win32::{
        Foundation::HINSTANCE,
        System::{Com::*, LibraryLoader::GetModuleHandleW},
        UI::WindowsAndMessaging::*,
    };

    #[test]
    fn serves_only_the_bundled_page_and_assets() {
        for (path, expected, marker) in [
            ("index.html", 200, "/workbench.js"),
            ("workbench.css", 200, "#searchInput"),
            ("workbench.js", 200, "send(\"ready\")"),
            ("other.html", 404, "Not found"),
        ] {
            let request = Request::builder()
                .uri(format!("workbench://localhost/{path}"))
                .body(vec![])
                .unwrap();
            let response = asset(&request, None);
            assert_eq!(response.status().as_u16(), expected);
            assert!(std::str::from_utf8(response.body())
                .unwrap()
                .contains(marker));
        }

        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "flow-page-icons-{}-{timestamp}",
            std::process::id()
        ));
        let key = crate::icons::icon_key("sample");
        crate::icons::write_icon(&dir, &key, b"png-bytes", 1).unwrap();

        let valid = Request::builder()
            .uri(format!("workbench://localhost/icon/{key}?v=1"))
            .body(vec![])
            .unwrap();
        let ok = asset(&valid, Some(&dir));
        assert_eq!(ok.status().as_u16(), 200);
        assert_eq!(ok.headers()["Content-Type"], "image/png");
        assert_eq!(
            ok.headers()["Cache-Control"],
            if crate::runtime::OPTIONS.icon_version {
                "private, max-age=31536000, immutable"
            } else {
                "no-store"
            }
        );
        assert_eq!(ok.body().as_ref(), b"png-bytes");

        for bad in ["../secret", "INVALID", "short"] {
            let request = Request::builder()
                .uri(format!("workbench://localhost/icon/{bad}"))
                .body(vec![])
                .unwrap();
            assert_eq!(asset(&request, Some(&dir)).status().as_u16(), 404);
        }

        std::fs::remove_file(icon_file_path(&dir, &key)).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    #[ignore = "requires an installed WebView2 runtime and a Windows desktop session"]
    fn embedded_webview_renders_the_real_workbench_and_accepts_catalog_data() {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
            let instance = HINSTANCE(GetModuleHandleW(None).unwrap().0);
            let window = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!("Workbench rendering test"),
                WS_POPUP,
                0,
                0,
                1024,
                730,
                None,
                None,
                Some(instance),
                None,
            )
            .unwrap();
            let handle = WindowHandle::borrow_raw(RawWindowHandle::Win32(Win32WindowHandle::new(
                NonZeroIsize::new(window.0 as isize).unwrap(),
            )));
            let mut context = WebContext::new(Some(
                std::env::temp_dir()
                    .join(format!("FlowWorkbench-render-test-{}", std::process::id())),
            ));
            let (tx, rx) = mpsc::channel();
            let view = builder(&mut context, std::env::temp_dir(), false)
                .with_ipc_handler(move |request| {
                    let _ = tx.send(request.body().to_owned());
                })
                .build_as_child(&handle)
                .unwrap();
            view.set_bounds(wry::Rect {
                position: wry::dpi::PhysicalPosition::new(0, 0).into(),
                size: wry::dpi::PhysicalSize::new(1024u32, 730u32).into(),
            })
            .unwrap();
            let receive = || {
                let deadline = Instant::now() + Duration::from_secs(15);
                loop {
                    if let Ok(msg) = rx.try_recv() {
                        break msg;
                    }
                    let mut msg = MSG::default();
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                    assert!(
                        Instant::now() < deadline,
                        "WebView2 did not acknowledge the workbench page"
                    );
                    std::thread::sleep(Duration::from_millis(5));
                }
            };
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&receive()).unwrap()["action"],
                "ready"
            );
            view.evaluate_script(r#"(()=>{window.workbenchEvent('catalog',[{id:'sample',name:'应用测试',system:false,path:'',icon:null,canLocate:false}]); const input=document.getElementById('searchInput'); const card=document.querySelector('#userInstalledGrid .card'); window.ipc.postMessage(JSON.stringify({origin:location.origin,height:input.getBoundingClientRect().height,width:input.getBoundingClientRect().width,name:card?.querySelector(".name")?.textContent}));})()"#).unwrap();
            let result: serde_json::Value = serde_json::from_str(&receive()).unwrap();
            assert_eq!(result["origin"], "http://workbench.localhost");
            assert_eq!(result["height"].as_f64(), Some(40.));
            assert!(result["width"].as_f64().unwrap() > 100.);
            assert_eq!(result["name"], "应用测试");
            view.evaluate_script(include_str!("../tests/search-ui.js"))
                .unwrap();
            let receive_json = || serde_json::from_str::<serde_json::Value>(&receive()).unwrap();
            for query in ["t", "te", "t"] {
                let message = receive_json();
                assert_eq!(message["action"], "search");
                assert_eq!(message["query"], query);
            }
            for id in ["system", "user", "system"] {
                assert_eq!(
                    receive_json(),
                    serde_json::json!({"action":"launch", "id":id})
                );
            }
            assert_eq!(
                receive_json(),
                serde_json::json!({"order":["system","user"], "sameCard":true, "sameTab":true})
            );
            for query in ["app", "pending"] {
                let message = receive_json();
                assert_eq!(message["action"], "search");
                assert_eq!(message["query"], query);
            }
            assert_eq!(receive_json(), serde_json::json!({"action":"hide"}));
            assert_eq!(
                receive_json(),
                serde_json::json!({
                    "path":["a0","a3","a4","a4","a1","a0","a0","a1","a2","a4"],
                    "clearedFromGrid":true, "cleared":true
                })
            );
            for _ in 0..2 {
                assert_eq!(receive_json(), serde_json::json!({"action":"openSettings"}));
            }
            assert_eq!(receive_json(), serde_json::json!({"shortcutsChecked":true}));
            let last = receive_json();
            assert_eq!(last["action"], "search");
            assert_eq!(last["query"], "Item");
            assert_eq!(
                receive_json(),
                serde_json::json!({"action":"launch", "id":"v2"})
            );
            assert_eq!(
                receive_json(),
                serde_json::json!({"retained":true,"moved":true,"bounded":true})
            );
            drop(view);
            drop(context);
            DestroyWindow(window).unwrap();
            CoUninitialize();
        }
    }
}
