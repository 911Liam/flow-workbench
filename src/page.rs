use std::borrow::Cow;
use wry::http::{Request, Response};
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

const ENTRY: &str = "workbench://localhost/index.html";
const WINDOWS_ENTRY: &str = "http://workbench.localhost/index.html";

fn asset(request: &Request<Vec<u8>>) -> Response<Cow<'static, [u8]>> {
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

pub fn builder(context: &mut WebContext) -> WebViewBuilder<'_> {
    WebViewBuilder::new_with_web_context(context)
        .with_custom_protocol("workbench".into(), |_, request| asset(&request))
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
            let response = asset(&request);
            assert_eq!(response.status().as_u16(), expected);
            assert!(std::str::from_utf8(response.body())
                .unwrap()
                .contains(marker));
        }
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
            let view = builder(&mut context)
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
            drop(view);
            drop(context);
            DestroyWindow(window).unwrap();
            CoUninitialize();
        }
    }
}
