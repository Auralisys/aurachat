use super::*;
use tauri::{webview::WebviewBuilder, LogicalPosition, LogicalSize};

const PAGE: &str = r#"document.body.innerHTML = '<div id="radio" role="radio" aria-checked="false" style="position:fixed;left:100px;top:100px;width:80px;height:40px;background:#c00"></div>'
  + '<div id="box" style="position:fixed;left:300px;top:100px;width:200px;height:150px;overflow:auto"><div style="height:3000px"></div></div>';
document.body.style.margin = '0';
radio.addEventListener('click', (event) => { if (event.isTrusted) { radio.setAttribute('aria-checked', 'true'); radio.style.background = '#0c0'; } });
true"#;

async fn fixture(app: &AppHandle, page: &Webview) -> Result<(), String> {
    run_script(page, PAGE.into()).await?;
    page.hide().map_err(|error| error.to_string())?;
    let clicked = pointer(app, page, "t1", "click", &json!({"x": 140, "y": 120})).await?;
    assert_eq!(clicked, json!({"ok": true, "x": 140.0, "y": 120.0}));
    let moved = pointer(app, page, "t1", "move", &json!({"x": 5000, "y": -40})).await?;
    assert_eq!((moved["x"].as_f64(), moved["y"].as_f64()), (Some(599.0), Some(0.0)), "points are clamped to the viewport");
    pointer(app, page, "t1", "scroll", &json!({"x": 400, "y": 170, "direction": "down"})).await?;
    let state = run_script(page, "({checked: radio.getAttribute('aria-checked'), scrolled: box.scrollTop, visibility: document.visibilityState, cursor: getComputedStyle(window.__aurachatCursor.host).pointerEvents})".into()).await?;
    assert_eq!(state["checked"], "true", "a custom control reacts only to trusted input: {state}");
    assert!(state["scrolled"].as_f64().unwrap_or(0.0) > 0.0, "the wheel scrolls the box under the pointer: {state}");
    assert_eq!(state["visibility"], "hidden", "a woken background tab is hidden again: {state}");
    assert_eq!(state["cursor"], "none", "the drawn pointer never takes the input");
    let jpeg = screenshot(app, page, "t1", &json!({"width": 600, "height": 400})).await?;
    let image = image::load_from_memory(&BASE64.decode(jpeg).map_err(|error| error.to_string())?).map_err(|error| error.to_string())?.to_rgb8();
    assert_eq!(image.dimensions(), (600, 400), "screenshot pixels are viewport pixels");
    let [red, green, _] = image.get_pixel(150, 125).0;
    assert!(green > 150 && red < 90, "the background capture shows the clicked radio, got {red},{green}");
    Ok(())
}

#[test]
#[ignore = "opens a hidden, dedicated Windows WebView2 fixture"]
fn live_virtual_pointer_acts_on_a_background_tab() {
    let mut ctx = tauri::generate_context!();
    ctx.config_mut().app.windows.clear();
    ctx.config_mut().identifier = "dev.aurachat.live-pointer-fixture".into();
    let (tx, rx) = std::sync::mpsc::channel();
    let app = tauri::Builder::default().any_thread().manage(Browser::default()).setup(move |app| {
        let window = tauri::window::WindowBuilder::new(app, "fixture").visible(false).inner_size(640.0, 480.0).build()?;
        let handle = app.handle().clone();
        handle.state::<Browser>().pages.lock().unwrap().insert("t1".into(), PageState { tab_id: "t1".into(), ..Default::default() });
        tauri::async_runtime::spawn(async move {
            let test = async {
                let builder = WebviewBuilder::new("browser-t1", WebviewUrl::External("about:blank".parse().unwrap())).incognito(true);
                let page = window.add_child(builder, LogicalPosition::new(0, 0), LogicalSize::new(600, 400)).map_err(|error| error.to_string())?;
                fixture(&handle, &page).await
            };
            let result = tokio::time::timeout(Duration::from_secs(90), test).await.map_err(|error| error.to_string()).and_then(|result| result);
            let _ = tx.send(result);
            handle.exit(0);
        });
        Ok(())
    }).build(ctx).unwrap();
    app.run_return(|_, _| {});
    rx.recv().unwrap().unwrap();
}
